use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::sync::Notify;

use super::catalog::KookGameEntry;
use super::ops::{
    ActivityHost, custom_games, delete_custom_game, ensure_kook_catalog_if_needed,
    save_custom_game, set_custom_game_hidden,
};
use super::store::{ActivityStoreData, CustomActivityRule};
use super::sync::test_support::{MockKookClient, kook_games_json};
use super::sync::{ActivityRuntime, KookClient};
use crate::error::{AppError, AppResult};

pub(super) struct TestHost {
    pub(super) rt: ActivityRuntime,
    token: Mutex<Option<String>>,
    clients: Mutex<HashMap<String, Arc<MockKookClient>>>,
    expired: Mutex<Vec<(String, String, bool)>>,
    running: Mutex<HashSet<String>>,
    now: Mutex<Instant>,
    epoch: AtomicI64,
}

impl TestHost {
    pub(super) fn new(token: Option<&str>, rules: Vec<CustomActivityRule>) -> Self {
        let data = ActivityStoreData {
            custom_games: rules,
            ..ActivityStoreData::default()
        };
        let (rt, _stop_rx) = ActivityRuntime::new(data);
        Self {
            rt,
            token: Mutex::new(token.map(str::to_owned)),
            clients: Mutex::new(HashMap::new()),
            expired: Mutex::new(Vec::new()),
            running: Mutex::new(HashSet::new()),
            now: Mutex::new(Instant::now()),
            epoch: AtomicI64::new(1_700_000_000),
        }
    }

    pub(super) fn set_client(&self, token: &str, client: Arc<MockKookClient>) {
        self.clients.lock().unwrap().insert(token.into(), client);
    }

    pub(super) fn set_token(&self, token: Option<&str>) {
        *self.token.lock().unwrap() = token.map(str::to_owned);
    }

    fn advance(&self, d: Duration) {
        let mut now = self.now.lock().unwrap();
        *now += d;
    }

    fn local_rules(&self) -> Vec<CustomActivityRule> {
        self.rt.store.lock().unwrap().custom_games.clone()
    }

    pub(super) fn expired_calls(&self) -> Vec<(String, String, bool)> {
        self.expired.lock().unwrap().clone()
    }
}

impl ActivityHost for TestHost {
    fn runtime(&self) -> &ActivityRuntime {
        &self.rt
    }

    fn kook_token(&self) -> Option<String> {
        self.token.lock().unwrap().clone()
    }

    fn make_kook_client(&self, token: &str) -> AppResult<Arc<dyn KookClient>> {
        self.clients
            .lock()
            .unwrap()
            .get(token)
            .cloned()
            .map(|c| c as Arc<dyn KookClient>)
            .ok_or_else(|| AppError::Other("missing mock client".into()))
    }

    fn expire_kook(&self, token: &str, msg: &str, emit_event: bool) {
        let mut tok = self.token.lock().unwrap();
        if tok.as_deref() == Some(token) {
            *tok = None;
            if let Ok(mut st) = self.rt.status.lock() {
                st.kook_published = None;
            }
            if let Ok(mut active) = self.rt.active_game_processes.lock() {
                active.kook = None;
            }
            self.rt.wake.notify_one();
            self.expired
                .lock()
                .unwrap()
                .push((token.to_owned(), msg.to_owned(), emit_event));
        }
    }

    fn mutate_store<F>(&self, f: F) -> impl std::future::Future<Output = AppResult<()>> + Send
    where
        F: FnOnce(&mut ActivityStoreData) -> bool + Send + 'static,
    {
        let mut guard = self.rt.store.lock().unwrap();
        let mut candidate = guard.clone();
        if f(&mut candidate) {
            *guard = candidate;
        }
        std::future::ready(Ok(()))
    }

    fn collect_visible_stems(
        &self,
    ) -> impl std::future::Future<Output = AppResult<HashSet<String>>> + Send {
        std::future::ready(Ok(self.running.lock().unwrap().clone()))
    }

    fn now_instant(&self) -> Instant {
        *self.now.lock().unwrap()
    }

    fn now_epoch(&self) -> i64 {
        self.epoch.fetch_add(1, Ordering::SeqCst)
    }
}

fn local_rule(proc_name: &str, name: &str, hidden: bool) -> CustomActivityRule {
    CustomActivityRule {
        process_name: proc_name.into(),
        display_name: name.into(),
        hidden,
        updated_at: 100,
    }
}

#[tokio::test]
async fn kook_401_read_emits_and_falls_back_while_blocked_token_does_not_block_local_writes() {
    let host = TestHost::new(Some("tok1"), vec![local_rule("myapp", "本地条目", false)]);
    let client = MockKookClient::with_games(kook_games_json());
    client
        .next_games_err
        .lock()
        .unwrap()
        .push_back(AppError::Unauthorized("token invalid".into()));
    host.set_client("tok1", client.clone());

    let items = custom_games(&host).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].process_name, "myapp");
    assert!(items[0].local);
    assert_eq!(host.kook_token(), None);
    assert_eq!(
        host.expired_calls(),
        vec![("tok1".into(), "token invalid".into(), true)]
    );

    let host2 = TestHost::new(Some("tok2"), vec![local_rule("myapp", "旧名", false)]);
    let client2 = MockKookClient::with_games(kook_games_json());
    host2.set_client("tok2", client2.clone());
    host2
        .rt
        .kook
        .lock()
        .await
        .trip_unauthorized("tok2", "bg 401");

    let saved = save_custom_game(&host2, "myapp".into(), "离线OOPZ改名".into(), false)
        .await
        .unwrap();
    assert_eq!(saved[0].display_name, "离线OOPZ改名");
    assert_eq!(client2.calls(), Vec::<String>::new());
    assert_eq!(host2.kook_token(), None);
    assert_eq!(
        host2.expired_calls(),
        vec![("tok2".into(), "登录已失效".into(), true)]
    );
}

#[tokio::test]
async fn catalog_cooldown_on_read_and_fail_fast_on_write() {
    let host = TestHost::new(Some("tok1"), vec![local_rule("myapp", "测试", false)]);
    let client = MockKookClient::with_games(kook_games_json());
    client
        .next_games_err
        .lock()
        .unwrap()
        .push_back(AppError::Other("net down".into()));
    client
        .next_games_err
        .lock()
        .unwrap()
        .push_back(AppError::Other("still down".into()));
    host.set_client("tok1", client.clone());

    let items1 = custom_games(&host).await.unwrap();
    assert_eq!(items1.len(), 1);
    assert_eq!(client.calls(), vec!["games"]);

    host.advance(Duration::from_secs(30));
    let _ = custom_games(&host).await.unwrap();
    assert_eq!(client.calls(), vec!["games"]);

    let err = set_custom_game_hidden(&host, "myapp".into(), true)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("still down"));
    assert_eq!(client.calls(), vec!["games", "games"]);
    assert!(!host.local_rules()[0].hidden);

    client
        .next_games_err
        .lock()
        .unwrap()
        .push_back(AppError::Unauthorized("expired".into()));
    let err401 = delete_custom_game(&host, "myapp".into()).await.unwrap_err();
    assert!(matches!(err401, AppError::Unauthorized(_)));
    assert_eq!(host.local_rules().len(), 1);
    assert_eq!(host.kook_token(), None);
    assert_eq!(
        host.expired_calls(),
        vec![("tok1".into(), "expired".into(), false)]
    );
}

#[tokio::test]
async fn catalog_load_race_does_not_overwrite_concurrent_mutation() {
    let host = Arc::new(TestHost::new(Some("tok1"), Vec::new()));
    let client = MockKookClient::with_games(json!([{
        "id": 500,
        "name": "旧云端名",
        "type": 1,
        "activity_shown": true,
        "hidden": false,
        "process_name": ["demo"],
        "created_at": 10
    }]));
    let entered = Arc::new(Notify::new());
    let gate = Arc::new(Notify::new());
    *client.games_entered.lock().unwrap() = Some(entered.clone());
    *client.games_gate.lock().unwrap() = Some(gate.clone());
    client.upsert_ids.lock().unwrap().insert("demo".into(), 500);
    host.set_client("tok1", client.clone());

    let h_read = Arc::clone(&host);
    let read_task = tokio::spawn(async move {
        let _ = ensure_kook_catalog_if_needed(h_read.as_ref(), "tok1", true).await;
    });

    entered.notified().await;
    let _ = save_custom_game(host.as_ref(), "demo".into(), "并发新名".into(), false)
        .await
        .unwrap();
    gate.notify_one();
    read_task.await.unwrap();

    let sink = host.rt.kook.lock().await;
    let cat = sink.catalog_for_token(Some("tok1")).unwrap();
    assert!(!cat.is_loaded());
    assert_eq!(cat.find_custom_by_process("demo")[0].name, "并发新名");
}

#[tokio::test]
async fn multi_id_partial_failure_commits_applied_ids_to_catalog() {
    let host = TestHost::new(Some("tok1"), vec![local_rule("dup", "重复项", false)]);
    let client = MockKookClient::with_games(json!([
        {
            "id": 701,
            "name": "重复项A",
            "type": 1,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["dup"],
            "created_at": 200
        },
        {
            "id": 702,
            "name": "重复项B",
            "type": 1,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["dup"],
            "created_at": 100
        }
    ]));
    host.set_client("tok1", client.clone());

    {
        let mut q = client.next_hide_err.lock().unwrap();
        q.push_back(None);
        q.push_back(Some(AppError::Other("second hide failed".into())));
    }
    let err = set_custom_game_hidden(&host, "dup".into(), true)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("second hide failed"));
    {
        let sink = host.rt.kook.lock().await;
        let cat = sink.catalog_for_token(Some("tok1")).unwrap();
        let by_id: HashMap<i64, bool> = cat
            .find_custom_by_process("dup")
            .into_iter()
            .map(|e| (e.id, e.hidden))
            .collect();
        assert_eq!(by_id.get(&701), Some(&true));
        assert_eq!(by_id.get(&702), Some(&false));
    }

    {
        let mut q = client.next_delete_err.lock().unwrap();
        q.push_back(None);
        q.push_back(Some(AppError::Other("second delete failed".into())));
    }
    let err = delete_custom_game(&host, "dup".into()).await.unwrap_err();
    assert!(err.to_string().contains("second delete failed"));
    {
        let sink = host.rt.kook.lock().await;
        let ids = sink.find_custom_ids_for_token("tok1", "dup");
        assert_eq!(ids, vec![701]);
    }
}

#[tokio::test]
async fn inline_rename_preserves_hidden_for_local_and_cloud_entries_while_modal_unhides() {
    let host = TestHost::new(Some("tok1"), vec![local_rule("locapp", "旧本地", true)]);
    let client = MockKookClient::with_games(json!([
        {
            "id": 801,
            "name": "旧云端隐藏",
            "type": 1,
            "activity_shown": true,
            "hidden": true,
            "process_name": ["cloudapp"],
            "created_at": 100
        }
    ]));
    client
        .upsert_ids
        .lock()
        .unwrap()
        .insert("locapp".into(), 800);
    client
        .upsert_ids
        .lock()
        .unwrap()
        .insert("cloudapp".into(), 801);
    host.set_client("tok1", client.clone());

    let after_loc = save_custom_game(&host, "locapp".into(), "新本地名".into(), true)
        .await
        .unwrap();
    let loc_item = after_loc
        .iter()
        .find(|i| i.process_name == "locapp")
        .unwrap();
    assert!(loc_item.hidden);
    assert_eq!(loc_item.display_name, "新本地名");
    assert!(client.calls().contains(&"hide:800:true".to_owned()));

    let after_cloud = save_custom_game(&host, "cloudapp".into(), "新云端名".into(), true)
        .await
        .unwrap();
    let cloud_item = after_cloud
        .iter()
        .find(|i| i.process_name == "cloudapp")
        .unwrap();
    assert!(cloud_item.hidden);
    assert!(cloud_item.local);
    assert_eq!(cloud_item.display_name, "新云端名");
    assert!(client.calls().contains(&"hide:801:true".to_owned()));

    client.next_upsert_hidden.lock().unwrap().push_back(true);
    let after_modal = save_custom_game(&host, "locapp".into(), "弹窗恢复".into(), false)
        .await
        .unwrap();
    let modal_item = after_modal
        .iter()
        .find(|i| i.process_name == "locapp")
        .unwrap();
    assert!(!modal_item.hidden);
    assert!(client.calls().contains(&"hide:800:false".to_owned()));
}

#[tokio::test]
async fn account_switch_resets_sink_and_prevents_cross_token_cache_pollution() {
    let host = TestHost::new(Some("tokA"), Vec::new());
    let client_a = MockKookClient::with_games(json!([{
        "id": 1001,
        "name": "账号A条目",
        "type": 1,
        "activity_shown": true,
        "hidden": false,
        "process_name": ["appa"],
        "created_at": 100
    }]));
    let client_b = MockKookClient::with_games(json!([]));
    client_b
        .upsert_ids
        .lock()
        .unwrap()
        .insert("appb".into(), 2001);
    host.set_client("tokA", client_a);
    host.set_client("tokB", client_b);

    let _ = custom_games(&host).await.unwrap();
    assert!(host.rt.kook.lock().await.has_loaded_catalog_for("tokA"));

    host.set_token(Some("tokB"));
    let items_b = save_custom_game(&host, "appb".into(), "账号B条目".into(), false)
        .await
        .unwrap();
    assert_eq!(items_b.len(), 1);
    assert_eq!(items_b[0].process_name, "appb");

    let sink = host.rt.kook.lock().await;
    assert!(sink.catalog_for_token(Some("tokA")).is_none());
    let cat_b = sink.catalog_for_token(Some("tokB")).unwrap();
    assert!(cat_b.find_custom_by_process("appa").is_empty());
    assert_eq!(cat_b.find_custom_by_process("appb")[0].id, 2001);
    drop(sink);

    let mut sink2 = super::sync::KookSink::default();
    let entry_a = KookGameEntry::from_value(&json!({
        "id": 1,
        "name": "A",
        "type": 1,
        "process_name": ["a"],
        "activity_shown": true,
        "hidden": false,
        "created_at": 1
    }))
    .unwrap();
    let entry_b = KookGameEntry::from_value(&json!({
        "id": 2,
        "name": "B",
        "type": 1,
        "process_name": ["b"],
        "activity_shown": true,
        "hidden": false,
        "created_at": 2
    }))
    .unwrap();
    sink2.upsert_catalog_entry("tokA", "a", entry_a);
    sink2.upsert_catalog_entry("tokB", "b", entry_b);
    assert_eq!(
        sink2.find_custom_ids_for_token("tokA", "a"),
        Vec::<i64>::new()
    );
    assert_eq!(sink2.find_custom_ids_for_token("tokB", "b"), vec![2]);
}
