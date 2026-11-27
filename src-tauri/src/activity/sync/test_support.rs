use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::cipher::{AES_256, EncryptionContext, PaddedBlockEncryptingKey, UnboundCipherKey};
use aws_lc_rs::iv::FixedLength;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE};
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::kook::{KookAuthState, KookClient};
use super::oopz::{OopzClient, OopzCreds};
use crate::activity::collector::{RunningProcess, WindowInfo};
use crate::activity::music::{DetectedMusic, MusicPlayer};
use crate::error::{AppError, AppResult};

pub(crate) struct MockKookClient {
    pub(crate) calls: Mutex<Vec<String>>,
    pub(crate) games_resp: Mutex<Value>,
    pub(crate) next_games_err: Mutex<VecDeque<AppError>>,
    pub(crate) next_game_err: Mutex<VecDeque<AppError>>,
    pub(crate) next_activate_err: Mutex<VecDeque<AppError>>,
    pub(crate) next_music_err: Mutex<VecDeque<AppError>>,
    pub(crate) next_upsert_err: Mutex<VecDeque<AppError>>,
    pub(crate) next_upsert_hidden: Mutex<VecDeque<bool>>,
    pub(crate) next_hide_err: Mutex<VecDeque<Option<AppError>>>,
    pub(crate) next_delete_err: Mutex<VecDeque<Option<AppError>>>,
    pub(crate) upsert_ids: Mutex<HashMap<String, i64>>,
    pub(crate) next_id: AtomicI64,
    pub(crate) delay: Mutex<Option<Duration>>,
    pub(crate) games_entered: Mutex<Option<Arc<Notify>>>,
    pub(crate) games_gate: Mutex<Option<Arc<Notify>>>,
}

impl Default for MockKookClient {
    fn default() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            games_resp: Mutex::new(Value::Null),
            next_games_err: Mutex::new(VecDeque::new()),
            next_game_err: Mutex::new(VecDeque::new()),
            next_activate_err: Mutex::new(VecDeque::new()),
            next_music_err: Mutex::new(VecDeque::new()),
            next_upsert_err: Mutex::new(VecDeque::new()),
            next_upsert_hidden: Mutex::new(VecDeque::new()),
            next_hide_err: Mutex::new(VecDeque::new()),
            next_delete_err: Mutex::new(VecDeque::new()),
            upsert_ids: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(9000),
            delay: Mutex::new(None),
            games_entered: Mutex::new(None),
            games_gate: Mutex::new(None),
        }
    }
}

impl MockKookClient {
    pub(crate) fn with_games(games: Value) -> Arc<Self> {
        Arc::new(Self {
            games_resp: Mutex::new(games),
            ..Self::default()
        })
    }

    pub(crate) fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl KookClient for MockKookClient {
    async fn games(&self) -> AppResult<Value> {
        self.calls.lock().unwrap().push("games".into());
        let entered = self.games_entered.lock().unwrap().clone();
        if let Some(n) = entered {
            n.notify_one();
        }
        let gate = self.games_gate.lock().unwrap().clone();
        if let Some(g) = gate {
            g.notified().await;
        }
        if let Some(err) = self.next_games_err.lock().unwrap().pop_front() {
            return Err(err);
        }
        Ok(self.games_resp.lock().unwrap().clone())
    }

    async fn upsert_custom_game(
        &self,
        name: &str,
        process_name: &str,
        start_time: i64,
    ) -> AppResult<Value> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("upsert:{process_name}:{name}"));
        if let Some(err) = self.next_upsert_err.lock().unwrap().pop_front() {
            return Err(err);
        }
        let id = *self
            .upsert_ids
            .lock()
            .unwrap()
            .entry(process_name.to_owned())
            .or_insert_with(|| self.next_id.fetch_add(1, Ordering::SeqCst));
        let hidden = self
            .next_upsert_hidden
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(false);
        Ok(json!({
            "id": id,
            "name": name,
            "type": 1,
            "game_type": 0,
            "process_name": [process_name],
            "activity_shown": true,
            "hidden": hidden,
            "created_at": start_time,
        }))
    }

    async fn set_custom_game_hidden(&self, game_id: i64, hidden: bool) -> AppResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("hide:{game_id}:{hidden}"));
        if let Some(Some(err)) = self.next_hide_err.lock().unwrap().pop_front() {
            return Err(err);
        }
        Ok(())
    }

    async fn delete_custom_game(&self, game_id: i64) -> AppResult<()> {
        self.calls.lock().unwrap().push(format!("delete:{game_id}"));
        if let Some(Some(err)) = self.next_delete_err.lock().unwrap().pop_front() {
            return Err(err);
        }
        Ok(())
    }

    async fn set_game_activity(&self, game_id: i64, session: &str) -> AppResult<()> {
        let delay = *self.delay.lock().unwrap();
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        self.calls
            .lock()
            .unwrap()
            .push(format!("game:{game_id}:{session}"));
        if let Some(err) = self.next_game_err.lock().unwrap().pop_front() {
            return Err(err);
        }
        if game_id != 0
            && let Some(err) = self.next_activate_err.lock().unwrap().pop_front()
        {
            return Err(err);
        }
        Ok(())
    }

    async fn set_music_activity(
        &self,
        software: &str,
        singer: &str,
        music_name: &str,
        session: &str,
    ) -> AppResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("music:{software}:{singer}:{music_name}:{session}"));
        if let Some(err) = self.next_music_err.lock().unwrap().pop_front() {
            return Err(err);
        }
        Ok(())
    }

    async fn clear_music_activity(&self, session: &str) -> AppResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("clear_music:{session}"));
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct MockOopzClient {
    pub(super) calls: Mutex<Vec<String>>,
    pub(super) catalog_raw: Mutex<Value>,
    pub(super) next_settings_err: Mutex<VecDeque<AppError>>,
    pub(super) next_save_err: Mutex<VecDeque<AppError>>,
    pub(super) delay: Mutex<Option<Duration>>,
}

impl MockOopzClient {
    pub(super) fn with_catalog(raw: Value) -> Arc<Self> {
        Arc::new(Self {
            catalog_raw: Mutex::new(raw),
            ..Self::default()
        })
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

fn encrypt_settings_json(plain: &Value) -> String {
    let key_bytes = STANDARD
        .decode("blkzbXhVeHMxSkNYN3NQNFlyZDVZRGF5WEc2NVRQSHI=")
        .unwrap();
    let iv: [u8; 16] = STANDARD
        .decode("8ypRJNyK5KY4IDb3ZMTekQ==")
        .unwrap()
        .try_into()
        .unwrap();
    let unbound = UnboundCipherKey::new(&AES_256, &key_bytes).unwrap();
    let enc = PaddedBlockEncryptingKey::cbc_pkcs7(unbound).unwrap();
    let mut buf = serde_json::to_vec(plain).unwrap();
    let _ = enc
        .less_safe_encrypt(&mut buf, EncryptionContext::Iv128(FixedLength::from(iv)))
        .unwrap();
    URL_SAFE.encode(&buf)
}

#[async_trait::async_trait]
impl OopzClient for MockOopzClient {
    async fn general_settings(&self) -> AppResult<Value> {
        self.calls.lock().unwrap().push("settings".into());
        if let Some(err) = self.next_settings_err.lock().unwrap().pop_front() {
            return Err(err);
        }
        let ct = encrypt_settings_json(&json!({"gameJson": "https://cdn.oopz.cn/game.json"}));
        Ok(json!({"systemSettings": ct}))
    }

    async fn public_cdn_json(&self, _raw_url: &str) -> AppResult<Value> {
        self.calls.lock().unwrap().push("cdn".into());
        Ok(self.catalog_raw.lock().unwrap().clone())
    }

    async fn save_playing_state(
        &self,
        playing_state: &str,
        game_id: Option<i64>,
        music_state: &str,
        song_state: &str,
        display: &str,
    ) -> AppResult<()> {
        let delay = *self.delay.lock().unwrap();
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        self.calls.lock().unwrap().push(format!(
            "save:{display}:{playing_state}:{}:{music_state}:{song_state}",
            game_id.map_or_else(|| "none".into(), |i| i.to_string())
        ));
        if let Some(err) = self.next_save_err.lock().unwrap().pop_front() {
            return Err(err);
        }
        Ok(())
    }
}

pub(super) fn mk_proc(stem: &str, title: &str) -> RunningProcess {
    RunningProcess {
        pid: 100,
        exe_name: format!("{stem}.exe"),
        exe_lower: format!("{stem}.exe"),
        stem_lower: stem.into(),
        windows: vec![WindowInfo {
            title: title.into(),
            class_name: "MainWnd".into(),
            visible: true,
        }],
        has_visible_window: true,
        first_seen_ms: 1,
    }
}

pub(super) fn lol_proc() -> RunningProcess {
    RunningProcess {
        pid: 100,
        exe_name: "LeagueClientUx.exe".into(),
        exe_lower: "leagueclientux.exe".into(),
        stem_lower: "leagueclientux".into(),
        windows: vec![WindowInfo {
            title: "League of Legends".into(),
            class_name: "RCLIENT".into(),
            visible: true,
        }],
        has_visible_window: true,
        first_seen_ms: 1,
    }
}

pub(super) fn song(title: &str, artist: &str) -> DetectedMusic {
    DetectedMusic {
        player: MusicPlayer::CloudMusic,
        title: title.into(),
        artist: artist.into(),
    }
}

pub(crate) fn kook_games_json() -> Value {
    json!([{
        "id": 3,
        "name": "英雄联盟",
        "type": 0,
        "game_type": 0,
        "activity_shown": true,
        "process_name": ["LeagueClientUx"],
        "window_name": "",
        "window_class_name": ""
    }])
}

pub(super) fn oopz_games_json() -> Value {
    json!([{
        "id": 35582,
        "name": "League of Legends",
        "cnName": "英雄联盟",
        "exesLow": ["leagueclientux.exe"],
        "windows": ["league of legends"],
        "isAutoMatch": true
    }])
}

pub(super) fn kook_ready(tok: &str, sid: &str) -> KookAuthState {
    KookAuthState::Ready {
        token: tok.into(),
        session_id: sid.into(),
    }
}

pub(super) fn oopz_creds(uid: &str, sig: &str) -> OopzCreds {
    OopzCreds {
        api_host: "gateway.oopz.cn".into(),
        uid: uid.into(),
        signature: sig.into(),
        device_id: "dev-1".into(),
    }
}
