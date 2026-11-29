use serde_json::json;

use super::*;

#[test]
fn dm_sent_parsed() {
    let s = DmSent::from_raw(
        &json!({"code": "c".repeat(32), "msg_id": "m-1", "msg_timestamp": 5, "nonce": "n"}),
    )
    .unwrap();
    assert_eq!((s.id.as_str(), s.code.len(), s.create_at), ("m-1", 32, 5));
    assert!(DmSent::from_raw(&json!({"code": "c"})).is_err());
    assert!(DmSent::from_raw(&json!([])).is_err());
}

#[test]
fn live_info_only_when_in_live() {
    let on = json!({"id": "1", "live_info": {"in_live": true, "resolution": 1080, "frame_rate": 30,
        "live_start_time": 1_794_400_589_437_i64, "audience_count": 2, "audience_limit": 20}});
    let live = VoiceUser::from_raw(&on).unwrap().live.unwrap();
    assert_eq!(
        (
            live.resolution,
            live.frame_rate,
            live.audience_count,
            live.audience_limit
        ),
        (1080, 30, 2, 20)
    );
    assert_eq!(live.start_time, 1_794_400_589_437);
    let off = json!({"id": "1", "live_info": {"in_live": false, "resolution": 0}});
    assert!(VoiceUser::from_raw(&off).unwrap().live.is_none());
    assert!(
        VoiceUser::from_raw(&json!({"id": "1", "live_info": null}))
            .unwrap()
            .live
            .is_none()
    );
    assert!(
        VoiceUser::from_raw(&json!({"id": "1"}))
            .unwrap()
            .live
            .is_none()
    );
}

#[test]
fn unread_snapshot() {
    let v = json!({
        "1": {"id": "1", "channels": {
            "a": {"id": "a", "message_count": 1, "mention_count": 0, "last_read_message_time": 5},
            "b": {"id": "b", "message_count": 0, "mention_count": 2},
            "c": {"id": "c", "message_count": 0, "mention_count": 0},
            "d": {}
        }},
        "2": {"id": "2"}
    });
    let mut u = parse_unread(&v).unwrap();
    u.sort_by(|x, y| x.channel_id.cmp(&y.channel_id));
    assert_eq!(u.len(), 2);
    assert_eq!((u[0].unread, u[0].mentions, u[0].read_at), (true, 0, 5));
    assert_eq!(
        (u[1].unread, u[1].mentions, u[1].guild_id.as_str()),
        (true, 2, "1")
    );
    assert!(parse_unread(&json!([])).is_err());
    assert!(parse_unread(&Value::Null).is_err());
}

#[test]
fn converts_full_and_sparse_items() {
    let c = Channel::from_raw(&json!({
        "id": "1", "name": "n", "type": 2, "parent_id": "9", "level": 3, "limit_amount": 5,
        "is_category": false
    }))
    .unwrap();
    assert_eq!(c.kind, ChannelKind::Voice);
    assert_eq!(c.parent_id.as_deref(), Some("9"));
    assert_eq!((c.level, c.limit), (3, 5));

    let c = Channel::from_raw(&json!({"id": 7})).unwrap();
    assert_eq!(c.id, "7");
    assert_eq!(c.kind, ChannelKind::Unknown);
    assert_eq!(
        Channel::from_raw(&json!({"id": 8, "type": 5}))
            .unwrap()
            .kind,
        ChannelKind::Radio
    );
    assert_eq!(
        Channel::from_raw(&json!({"id": 9, "type": 4}))
            .unwrap()
            .kind,
        ChannelKind::Article
    );
    assert_eq!(
        (c.name.as_str(), c.parent_id, c.level, c.limit),
        ("", None, 0, 0)
    );

    assert_eq!(
        Channel::from_raw(&json!({"id": "3", "type": 1, "parent_id": "0"}))
            .unwrap()
            .parent_id,
        None
    );
    assert_eq!(
        Channel::from_raw(&json!({"id": "3", "type": 9, "is_category": true}))
            .unwrap()
            .kind,
        ChannelKind::Category
    );
    assert_eq!(
        Channel::from_raw(&json!({"id": "4", "type": 9, "is_category": 1}))
            .unwrap()
            .kind,
        ChannelKind::Category
    );
    let post = Channel::from_raw(&json!({
        "id": "5", "type": 4, "topic": "帖子简介", "slow_mode": 60000,
        "slow_mode_reply": 15000, "voice_quality": "3", "default_layout": 2,
        "sort_order": 2, "is_private": true
    }))
    .unwrap();
    assert_eq!(
        (
            post.topic.as_str(),
            post.slow_mode,
            post.slow_mode_reply,
            post.voice_quality.as_str(),
            post.default_layout,
            post.sort_order,
            post.is_private
        ),
        ("帖子简介", 60_000, 15_000, "3", 2, 2, true)
    );
    assert!(Channel::from_raw(&json!({"name": "x"})).is_none());
    assert!(Channel::from_raw(&json!({"id": ""})).is_none());
}

#[test]
fn parses_pages_and_rejects_malformed() {
    let p = Page::from_raw(json!({"items": [{"id": "1"}], "meta": {"page": 1, "page_total": 3}}))
        .unwrap();
    assert_eq!((p.items.len(), p.page_total), (1, 3));
    assert_eq!(Page::from_raw(json!({"items": []})).unwrap().page_total, 1);
    assert!(Page::from_raw(json!([])).is_err());
    assert!(Page::from_raw(json!({})).is_err());
    assert!(Page::from_raw(Value::Null).is_err());
}

#[test]
fn flattens_view_channels() {
    let top = vec![
        json!({"id": "c1", "type": 0, "channels": [
            {"id": "t1", "type": 1, "parent_id": "c1"},
            {"id": "t2", "type": 2, "users": [{"id": "u1", "username": "a", "nickname": "b"}, {"name": "x"}]},
        ]}),
        json!({"id": "t3", "type": 1, "parent_id": "", "last_msg_content": "甲：你好"}),
    ];
    let (list, _) = merge_channels([flatten_view_channels(&top)]);
    let ids: Vec<_> = list.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["c1", "t1", "t2", "t3"]);
    assert_eq!(list[0].kind, ChannelKind::Category);
    assert_eq!(list[1].parent_id.as_deref(), Some("c1"));
    assert_eq!(list[2].parent_id.as_deref(), Some("c1"));
    assert_eq!(list[3].parent_id, None);
    assert_eq!(list[3].preview, "甲：你好");
    assert_eq!(list[2].users.len(), 1);
    assert_eq!(list[2].users[0].id, "u1");
    assert_eq!(list[2].users[0].nickname, "b");
    assert_eq!(list[1].users.len(), 0);
    assert!(!list[0].has_password);
}

#[test]
fn merges_without_duplicates() {
    let (list, skipped) = merge_channels([
        vec![json!({"id": "1"}), json!({"id": "2"})],
        vec![json!({"id": "2"}), json!({"x": 1}), json!({"id": "3"})],
    ]);
    let ids: Vec<_> = list.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["1", "2", "3"]);
    assert_eq!(skipped, 1);
}

#[test]
fn overwrites_keep_everyone_role() {
    let c = Channel::from_raw(&json!({
        "id": "1", "type": 1,
        "permission_overwrites": [{"role_id": 0, "allow": 0, "deny": 2048}, {"role_id": 5, "allow": 4096, "deny": 0}, {"x": 1}],
        "permission_users": [{"user": {"id": "u1"}, "user_id": "u1", "allow": 2048, "deny": 0}, {"user": {"id": 9}, "allow": 1, "deny": 0}, {}]
    }))
    .unwrap();
    assert_eq!(c.overwrites.len(), 2);
    assert_eq!((c.overwrites[0].role_id, c.overwrites[0].deny), (0, 2048));
    let ids: Vec<_> = c
        .user_overwrites
        .iter()
        .map(|u| u.user_id.as_str())
        .collect();
    assert_eq!(ids, ["u1", "9"]);
}

#[test]
fn guild_access() {
    let a = GuildAccess::from_raw(&json!({
        "id": "g", "user_id": "o", "is_master": false, "my_roles": [5],
        "roles": [{"role_id": 0, "type": 255, "permissions": 6144}, {"role_id": 5, "name": "r", "color": 49050, "position": 1, "hoist": 1, "permissions": 1}]
    }))
    .unwrap();
    assert_eq!(
        (a.owner_id.as_str(), a.master, a.my_roles.as_slice()),
        ("o", false, &[5][..])
    );
    assert_eq!(a.roles[0].id, 0);
    assert_eq!(
        (a.roles[0].kind, a.roles[0].rank),
        (RoleKind::Everyone, i64::MIN)
    );
    assert_eq!((a.roles[1].kind, a.roles[1].rank), (RoleKind::Custom, -1));
    assert_eq!((a.everyone_role_id, a.owner_role_id), (0, None));
    assert!(a.roles[1].hoist && a.roles[1].color == 49050);
    assert!(GuildAccess::from_raw(&Value::Null).is_err());
    assert!(GuildAccess::from_raw(&json!({"id": "g"})).is_err());
}

#[test]
fn member_page() {
    let p = MemberPage::from_raw(&json!({
        "items": [{"id": "1", "nickname": "n", "online": true, "roles": [3], "color": 0}, {"username": "无 ID"}, {"id": 2}],
        "meta": {"page": 2, "page_total": 4, "page_size": 50, "total": 160},
        "online_count": 10, "offline_count": 150
    }))
    .unwrap();
    assert_eq!(p.items.len(), 2);
    assert_eq!(
        (p.page, p.page_total, p.total, p.online, p.offline),
        (2, 4, 160, 10, 150)
    );
    assert!(!p.items[1].online && p.items[1].roles.is_empty());
    let p = MemberPage::from_raw(&json!({"items": [], "meta": {"total": 5}, "online_count": 2}))
        .unwrap();
    assert_eq!((p.page, p.offline), (1, 3));
    assert!(MemberPage::from_raw(&json!({})).is_err());
    assert!(MemberPage::from_raw(&Value::Null).is_err());
}

#[test]
fn member_page_v2_parses_activities_and_offline_clears() {
    use crate::platform::{ActivityKind, MemberActivity};

    let p = MemberPage::from_raw(&json!({
        "data": [
            {
                "id": "1",
                "nickname": "gamer",
                "online": true,
                "game": {"id": 3, "name": "英雄联盟", "game_type": 0},
                "music": {"software": "cloudmusic", "singer": "周杰伦", "music_name": "晴天"}
            },
            {
                "id": "2",
                "nickname": "designer",
                "online": true,
                "game": {"id": 9, "name": "Photoshop", "game_type": 6}
            },
            {
                "id": "3",
                "nickname": "listener",
                "online": true,
                "music": {"software": "spotify", "singer": "Aimer", "music_name": "Ref:rain"}
            },
            {
                "id": "4",
                "nickname": "offline",
                "online": false,
                "game": {"id": 3, "name": "英雄联盟", "game_type": 0}
            }
        ],
        "user_count": 4,
        "online_count": 3,
        "offline_count": 1
    }))
    .unwrap();
    assert_eq!((p.total, p.online, p.offline, p.items.len()), (4, 3, 1, 4));
    assert_eq!(
        p.items[0].activity,
        Some(MemberActivity {
            kind: ActivityKind::Game,
            name: "英雄联盟".into(),
            detail: String::new(),
        })
    );
    assert_eq!(
        p.items[1].activity,
        Some(MemberActivity {
            kind: ActivityKind::Application,
            name: "Photoshop".into(),
            detail: String::new(),
        })
    );
    assert_eq!(
        p.items[2].activity,
        Some(MemberActivity {
            kind: ActivityKind::Music,
            name: "Ref:rain".into(),
            detail: "Aimer".into(),
        })
    );
    assert_eq!(p.items[3].activity, None);
}

#[test]
fn member_page_v2_skips_hidden_game_and_falls_back_total() {
    use crate::platform::{ActivityKind, MemberActivity};

    let p = MemberPage::from_raw(&json!({
        "data": [
            {
                "id": "1",
                "nickname": "hidden-game-with-music",
                "online": true,
                "game": {"id": 3, "name": "英雄联盟", "game_type": 0, "hidden": true},
                "music": {"software": "cloudmusic", "singer": "周杰伦", "music_name": "晴天"}
            },
            {
                "id": "2",
                "nickname": "hidden-game-only",
                "online": true,
                "game": {"id": 3, "name": "英雄联盟", "game_type": 0, "hidden": true}
            }
        ],
        "online_count": 2,
        "offline_count": 53
    }))
    .unwrap();
    assert_eq!((p.total, p.online, p.offline, p.page_total), (55, 2, 53, 2));
    assert_eq!(
        p.items[0].activity,
        Some(MemberActivity {
            kind: ActivityKind::Music,
            name: "晴天".into(),
            detail: "周杰伦".into(),
        })
    );
    assert_eq!(p.items[1].activity, None);

    let items_only = MemberPage::from_raw(&json!({
        "data": [{"id": "1", "online": true}, {"id": "2", "online": false}]
    }))
    .unwrap();
    assert_eq!((items_only.total, items_only.page_total), (2, 1));
}

#[test]
fn history_page() {
    let empty = History::from_raw(Value::Null, 50).unwrap();
    assert!(empty.end && empty.items.is_empty());
    let raw = serde_json::json!([
        {"id": "2", "rong_id": "b", "create_at": 20},
        {"id": "1", "rong_id": "a", "create_at": 10},
        {"content": "无 ID"}
    ]);
    let h = History::from_raw(raw.clone(), 3).unwrap();
    assert_eq!(h.items.len(), 2);
    assert_eq!(h.items[0]["rong_id"], "a");
    assert!(!h.end, "满页不视为结束");
    assert!(History::from_raw(raw, 50).unwrap().end);
    assert!(History::from_raw(serde_json::json!({"items": []}), 50).is_err());
}

#[test]
fn message_location() {
    let l = MessageLocation::from_raw(
        &serde_json::json!({"id": "r1", "channel_id": 42, "create_at": 7, "quote": null}),
    )
    .unwrap();
    assert_eq!(
        l,
        MessageLocation {
            id: "r1".into(),
            channel_id: "42".into(),
            create_at: 7
        }
    );
    assert!(MessageLocation::from_raw(&serde_json::json!({"id": "r1"})).is_err());
    assert!(MessageLocation::from_raw(&Value::Null).is_err());
}

#[test]
fn asset() {
    let a =
        Asset::from_raw(&serde_json::json!({"url": "https://x/a.png", "media_id": "m"})).unwrap();
    assert_eq!(a.url, "https://x/a.png");
    assert!(Asset::from_raw(&serde_json::json!({"url": "http://x/a.png"})).is_err());
    assert!(Asset::from_raw(&serde_json::json!({"media_id": "m"})).is_err());
    assert!(Asset::from_raw(&Value::Null).is_err());
}

#[test]
fn dm_page() {
    let user = |id: Value| json!({"id": id, "username": "u", "online": true, "is_sys": 1});
    let p = DmPage::from_raw(&json!({
        "items": [
            {"code": "a", "target_info": user(json!("1")), "latest_msg_time": 10, "unread_count": 2, "last_msg_content": "hi"},
            {"code": "b", "target_info": user(json!(2)), "latest_msg_time": 30},
            {"code": "", "target_info": user(json!("3"))},
            {"code": "c"}
        ],
        "meta": {"page": 1, "page_total": 2, "page_size": 50, "total": 60}
    }))
    .unwrap();
    assert_eq!(p.items.len(), 2);
    assert_eq!(p.items[0].code, "b", "按最近消息时间降序");
    assert_eq!(p.items[0].target.id, "2");
    let a = &p.items[1];
    assert_eq!(
        (
            a.unread,
            a.preview.as_str(),
            a.target.system,
            a.target.online
        ),
        (2, "hi", true, true)
    );
    assert_eq!((p.page, p.page_total, p.total), (1, 2, 60));
    assert!(DmPage::from_raw(&json!({})).is_err());
    assert!(DmPage::from_raw(&Value::Null).is_err());
}

#[test]
fn dm_history() {
    let h = History::from_dm(
        &json!({"items": [{"id": "b", "create_at": 20}, {"id": "a", "create_at": 10}, {"content": "无 ID"}]}),
        2,
    )
    .unwrap();
    assert_eq!(h.items.len(), 2);
    assert_eq!(h.items[0]["id"], "a");
    assert!(!h.end);
    assert!(History::from_dm(&json!({"items": []}), 50).unwrap().end);
    assert!(History::from_dm(&json!([]), 50).is_err());
    assert!(History::from_dm(&Value::Null, 50).is_err());
}

#[test]
fn member_mobile_online_and_hoist_require_online() {
    let p = MemberPage::from_raw(&json!({
        "data": [
            {
                "id": "1",
                "username": "ios-hoist",
                "online": true,
                "os": "iOS",
                "hoist_info": {"role_id": 414_159, "name": "氦能部", "color": 16_592_220}
            },
            {
                "id": "2",
                "username": "android-plain",
                "online": true,
                "os": "Android",
                "hoist_info": {"role_id": 0, "name": "忽略"}
            },
            {
                "id": "3",
                "username": "web-online",
                "online": true,
                "os": "Websocket"
            },
            {
                "id": "4",
                "username": "offline-ios-with-hoist",
                "online": false,
                "os": "iOS",
                "hoist_info": {"role_id": 414_159, "name": "氦能部"}
            }
        ],
        "user_count": 4,
        "online_count": 3,
        "offline_count": 1
    }))
    .unwrap();
    assert!(p.group_counts.is_empty());
    assert!(p.items[0].mobile_online);
    assert_eq!(p.items[0].hoist_role_id, Some(414_159));
    assert_eq!(p.items[0].hoist_role_name, "氦能部");
    assert!(p.items[1].mobile_online);
    assert_eq!(p.items[1].hoist_role_id, None);
    assert_eq!(p.items[1].hoist_role_name, "");
    assert!(!p.items[2].mobile_online);
    assert_eq!(p.items[2].hoist_role_id, None);
    assert!(!p.items[3].mobile_online);
    assert_eq!(p.items[3].hoist_role_id, None);
    assert_eq!(p.items[3].hoist_role_name, "");
}

#[test]
fn dm_user_mobile_online_requires_online() {
    let p = DmPage::from_raw(&json!({
        "items": [
            {"code": "a", "target_info": {"id": "1", "username": "u1", "online": true, "os": "iOS"}, "latest_msg_time": 30},
            {"code": "b", "target_info": {"id": "2", "username": "u2", "online": true, "os": "Websocket"}, "latest_msg_time": 20},
            {"code": "c", "target_info": {"id": "3", "username": "u3", "online": false, "os": "Android"}, "latest_msg_time": 10}
        ],
        "meta": {"page": 1, "page_total": 1, "total": 3}
    }))
    .unwrap();
    assert!(p.items[0].target.mobile_online);
    assert!(!p.items[1].target.mobile_online);
    assert!(!p.items[2].target.mobile_online);
}
