use serde_json::{Value, json};

use super::super::cache::OopzCache;
use super::dispatch::handle_frame;
use super::protocol::Frame;
use crate::platform::types::GatewayEvent;

fn first_event(event: i64, body: Value, cache: &OopzCache) -> Value {
    let evs = handle_frame(&Frame { event, body }, "me", cache);
    assert_eq!(evs.len(), 1, "event={event}");
    let GatewayEvent::Event(v) = &evs[0] else {
        panic!("expected GatewayEvent::Event");
    };
    assert_eq!(v["platform"], "oopz");
    assert_eq!(v["type"], "SYS_MSG");
    v.clone()
}

#[test]
fn normalizes_group_lifecycle_and_drag_events() {
    let cache = OopzCache::default();

    let v59 = first_event(
        59,
        json!({"area": "a1", "groupId": "g1", "name": "分类一", "sort": 1}),
        &cache,
    );
    assert_eq!(v59["target_id"], "a1");
    assert_eq!(v59["content"]["type"], "oopz_group_create");
    assert_eq!(v59["content"]["body"]["groupId"], "g1");
    assert_eq!(v59["content"]["body"]["sort"], 1);

    let v60 = first_event(
        60,
        json!({"area": "a1", "groupId": "g1", "name": "分类改名"}),
        &cache,
    );
    assert_eq!(v60["content"]["type"], "oopz_group_change");
    assert_eq!(v60["content"]["body"]["name"], "分类改名");

    let v61 = first_event(61, json!({"area": "a1", "groupId": "g1"}), &cache);
    assert_eq!(v61["content"]["type"], "oopz_group_delete");
    assert_eq!(v61["content"]["body"]["groupId"], "g1");

    let v62 = first_event(
        62,
        json!({
            "area": "a1",
            "groups": [
                {"id": "g-custom-wf", "name": "无分类", "sort": 0, "system": false, "channels": []},
                {"id": "g-sys", "name": "无分类", "sort": 1, "system": true, "channels": []},
                {"id": "g2", "name": "二", "sort": 2, "system": false, "channels": []}
            ]
        }),
        &cache,
    );
    assert_eq!(v62["content"]["type"], "oopz_group_drag");
    assert_eq!(
        v62["content"]["body"]["groups"].as_array().unwrap().len(),
        3
    );
    assert_eq!(cache.system_group("a1").as_deref(), Some("g-sys"));

    let v63 = first_event(
        63,
        json!({
            "area": "a1",
            "groups": [{"id": "g-sys", "name": "无分类", "sort": 0, "system": true, "channels": []}]
        }),
        &cache,
    );
    assert_eq!(v63["content"]["type"], "oopz_channel_drag");
    assert_eq!(v63["content"]["body"]["area"], "a1");
}

#[test]
fn normalizes_channel_create_delete_and_setting_events() {
    let cache = OopzCache::default();

    let v64 = first_event(
        64,
        json!({
            "area": "a1",
            "channel": "ch1",
            "name": "私密帖子",
            "type": "ARTICLE",
            "groupId": "g1",
            "secret": true,
            "hasPassword": false,
            "accessControlEnabled": true,
            "articleControlEnabled": true,
            "articleRoles": [100],
            "articleGapSecond": 30,
            "commentGapSecond": 60,
            "isTemp": false
        }),
        &cache,
    );
    assert_eq!(v64["content"]["type"], "oopz_channel_create");
    assert_eq!(v64["content"]["body"]["channel"], "ch1");
    assert_eq!(v64["content"]["body"]["secret"], true);
    assert_eq!(v64["content"]["body"]["articleRoles"], json!([100]));
    assert_eq!(cache.area_of_channel("ch1").as_deref(), Some("a1"));

    let v15 = first_event(
        15,
        json!({"area": "a1", "channel": "ch1", "isNoPeople": false}),
        &cache,
    );
    assert_eq!(v15["content"]["type"], "oopz_channel_delete");
    assert_eq!(v15["content"]["body"]["channel"], "ch1");
    assert_eq!(v15["content"]["body"]["isNoPeople"], false);
    assert_eq!(cache.area_of_channel("ch1"), None);

    let v18 = first_event(
        18,
        json!({
            "area": "a1",
            "channel": "ch1",
            "name": "改名",
            "type": "TEXT",
            "secret": true,
            "hasPassword": false,
            "accessControlEnabled": true,
            "textControlEnabled": true,
            "textRoles": [100],
            "accessibleRoles": [100, 101],
            "textGapSecond": 15
        }),
        &cache,
    );
    assert_eq!(v18["content"]["type"], "oopz_channel_setting_changed");
    assert_eq!(v18["content"]["body"]["secret"], true);
    assert_eq!(v18["content"]["body"]["textGapSecond"], 15);
    assert_eq!(v18["content"]["body"]["accessibleRoles"], json!([100, 101]));
}

#[test]
fn normalizes_role_and_privilege_events_and_ignores_missing_area() {
    let cache = OopzCache::default();

    let v52 = first_event(
        52,
        json!({"area": "a1", "roleID": 101, "name": "管理员"}),
        &cache,
    );
    assert_eq!(v52["target_id"], "a1");
    assert_eq!(v52["content"]["type"], "oopz_role_changed");
    assert_eq!(v52["content"]["body"]["roleID"], 101);

    let v53 = first_event(53, json!({"area": "a1", "roles": [100, 101, 102]}), &cache);
    assert_eq!(v53["content"]["type"], "oopz_role_order_changed");
    assert_eq!(v53["content"]["body"]["roles"], json!([100, 101, 102]));

    let v14 = first_event(
        14,
        json!({"area": "a1", "uid": "u2", "privilegeKeys": ["MANAGE_CHANNEL"]}),
        &cache,
    );
    assert_eq!(v14["content"]["type"], "oopz_privilege_changed");
    assert_eq!(v14["content"]["body"]["area"], "a1");
    assert_eq!(
        v14["content"]["body"]["privilegeKeys"],
        json!(["MANAGE_CHANNEL"])
    );

    let missing_area = handle_frame(
        &Frame {
            event: 59,
            body: json!({"groupId": "g1"}),
        },
        "me",
        &cache,
    );
    assert_eq!(missing_area.len(), 0);
}

#[test]
fn oopz_cache_record_channels_cleans_stale_and_remove_channel_clears_entries() {
    use super::super::cache::GatewaySubCmd;
    use crate::platform::types::{Channel, ChannelKind};

    let make_ch = |id: &str, kind: ChannelKind| Channel {
        id: id.into(),
        name: id.into(),
        kind,
        raw_type: 0,
        parent_id: None,
        level: 0,
        limit: 0,
        overwrites: Vec::new(),
        user_overwrites: Vec::new(),
        has_password: false,
        permission_sync: false,
        users: Vec::new(),
        preview: String::new(),
        secret: false,
        home: false,
        temp: false,
        raw_kind: String::new(),
        topic: String::new(),
        slow_mode: 0,
        slow_mode_reply: 0,
        voice_quality: String::new(),
        default_layout: 0,
        sort_order: 0,
        is_private: false,
        oopz_access: None,
    };

    let cache = OopzCache::default();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    cache.set_gw_sub(Some(tx));
    cache.record_channels(
        "a1",
        &[
            make_ch("t1", ChannelKind::Text),
            make_ch("v1", ChannelKind::Voice),
            make_ch("v2", ChannelKind::Voice),
        ],
        true,
    );
    cache.record_channels("a2", &[make_ch("other", ChannelKind::Voice)], true);
    cache.set_voice_member("a1", "v1", "u1", true);
    cache.set_voice_member("a1", "v2", "u2", true);
    let _ = rx.try_recv();
    let _ = rx.try_recv();

    cache.record_channels(
        "a1",
        &[
            make_ch("t1", ChannelKind::Text),
            make_ch("v2", ChannelKind::Voice),
        ],
        true,
    );
    assert_eq!(cache.area_of_channel("v1"), None);
    assert!(!cache.is_voice_channel("v1"));
    assert_eq!(cache.voice_location("u1"), None);
    assert_eq!(cache.area_of_channel("t1").as_deref(), Some("a1"));
    assert_eq!(cache.area_of_channel("other").as_deref(), Some("a2"));
    assert!(cache.is_voice_channel("v2"));
    assert_eq!(cache.voice_location("u2"), Some(("a1".into(), "v2".into())));
    let _ = rx.try_recv();

    cache.remove_channel("v2");
    assert_eq!(cache.area_of_channel("v2"), None);
    assert!(!cache.is_voice_channel("v2"));
    assert_eq!(cache.voice_location("u2"), None);
    assert_eq!(cache.voice_channels(), vec!["other".to_owned()]);
    assert!(matches!(
        rx.try_recv(),
        Ok(GatewaySubCmd::VoiceChannels(v)) if v == vec!["other".to_owned()]
    ));
}
