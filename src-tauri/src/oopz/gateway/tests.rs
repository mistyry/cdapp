use serde_json::json;

use super::super::cache::{OopzCache, OopzVoiceBusEvent};
use super::dispatch::handle_frame;
use super::normalize::normalize_oopz_message;
use super::protocol::{Frame, decode_frame, encode_frame};
use crate::platform::types::GatewayEvent;

#[test]
fn encodes_and_decodes_gateway_envelope() {
    let raw = encode_frame(253, &json!({ "person": "u1", "reconnect": 0 })).unwrap();
    let f = decode_frame(&raw).unwrap();
    assert_eq!(f.event, 253);
    assert_eq!(f.body["person"], "u1");
}

#[test]
fn normalizes_ws_channel_message_edit_and_recall() {
    let cache = OopzCache::default();
    let f9 = decode_frame(
        r#"{"time":"1794813653678","event":9,"body":"{\"type\":\"TEXT\",\"data\":\"{\\\"area\\\":\\\"a1\\\",\\\"channel\\\":\\\"c1\\\",\\\"messageId\\\":\\\"m1\\\",\\\"timestamp\\\":\\\"1794813653660402\\\",\\\"person\\\":\\\"u1\\\",\\\"content\\\":\\\"hello\\\"}\"}"}"#,
    )
    .unwrap();
    let evs = handle_frame(&f9, "u2", &cache);
    assert_eq!(evs.len(), 1);
    let GatewayEvent::Event(v) = &evs[0] else {
        panic!();
    };
    assert_eq!(v["channelType"], "GROUP");
    assert_eq!(v["msgId"], "m1");
    assert_eq!(v["msgTimestamp"], 1_794_813_653_660i64);
    assert_eq!(
        cache.message_meta("m1").unwrap().raw_timestamp,
        "1794813653660402"
    );

    let f33 = decode_frame(
        r#"{"time":"1","event":33,"body":"{\"area\":\"a1\",\"channel\":\"c1\",\"uid\":\"u1\",\"state\":\"OPEN\",\"framerate\":\"60帧\",\"dimensions\":\"1080p\",\"peopleLimit\":20}"}"#,
    )
    .unwrap();
    let ev33 = handle_frame(&f33, "u2", &cache);
    let GatewayEvent::Event(v33) = &ev33[0] else {
        panic!();
    };
    assert_eq!(v33["content"]["type"], "live_status_changed");
    assert_eq!(
        v33["content"]["body"]["user"]["live_info"]["resolution"],
        1080
    );
    assert_eq!(
        v33["content"]["body"]["user"]["live_info"]["frame_rate"],
        60
    );
}

#[test]
fn normalizes_text_type_image_message_and_preserves_plain_text() {
    let cache = OopzCache::default();
    let url = "https://cdn.oopz.cn/img/pic.png";
    let raw_img = json!({
        "messageId": "m-img",
        "area": "a1",
        "channel": "c1",
        "person": "u1",
        "timestamp": "1794813653660402",
        "type": "TEXT",
        "content": "![IMAGEw16h16](file-key-1)",
        "attachments": [{
            "fileKey": "file-key-1",
            "url": url,
            "width": 16,
            "height": 16,
            "fileSize": 454,
            "displayName": "pic.png",
            "attachmentType": "IMAGE"
        }]
    });
    let norm_img = normalize_oopz_message(&raw_img, false, "me", &cache).unwrap();
    assert_eq!(norm_img["type"], 2);
    assert_eq!(norm_img["content"], url);
    assert_eq!(norm_img["attachments"]["type"], "image");
    assert_eq!(norm_img["attachments"]["url"], url);

    let raw_plain = json!({
        "messageId": "m-txt",
        "area": "a1",
        "channel": "c1",
        "person": "u1",
        "timestamp": "1794813653660403",
        "type": "TEXT",
        "content": "TEXT about ![IMAGEw16h16](k) inside prose",
        "attachments": []
    });
    let norm_plain = normalize_oopz_message(&raw_plain, false, "me", &cache).unwrap();
    assert_eq!(norm_plain["type"], 1);
    assert_eq!(
        norm_plain["content"],
        "TEXT about ![IMAGEw16h16](k) inside prose"
    );
    assert!(norm_plain["attachments"].is_null());
}

#[test]
fn inbound_dm_records_peer_as_dm_target_and_cached_target_uid() {
    let cache = OopzCache::default();
    let raw_inbound = json!({
        "messageId": "dm-1",
        "channel": "dm-chan-1",
        "person": "other",
        "target": "me",
        "timestamp": "1794813653660402",
        "type": "TEXT",
        "content": "hi"
    });
    normalize_oopz_message(&raw_inbound, true, "me", &cache).unwrap();
    assert_eq!(cache.dm_target("dm-chan-1").as_deref(), Some("other"));
    assert_eq!(cache.message_meta("dm-1").unwrap().target_uid, "other");

    let raw_outbound = json!({
        "messageId": "dm-2",
        "channel": "dm-chan-2",
        "person": "me",
        "target": "peer-2",
        "timestamp": "1794813653660403",
        "type": "TEXT",
        "content": "yo"
    });
    normalize_oopz_message(&raw_outbound, true, "me", &cache).unwrap();
    assert_eq!(cache.dm_target("dm-chan-2").as_deref(), Some("peer-2"));
    assert_eq!(cache.message_meta("dm-2").unwrap().target_uid, "peer-2");
}

#[test]
fn reaction_frame_does_not_misattribute_anchor_as_reactor() {
    let cache = OopzCache::default();
    let f31_anchor_only = Frame {
        event: 31,
        body: json!({
            "messageId": "dm-1",
            "channel": "dm-chan-1",
            "emoji": "👍",
            "type": "REPLY",
            "anchor": "author-1"
        }),
    };
    let evs = handle_frame(&f31_anchor_only, "me", &cache);
    let GatewayEvent::Event(v) = &evs[0] else {
        panic!();
    };
    assert_eq!(v["content"]["body"]["user_id"], "");

    let f31_with_person = Frame {
        event: 31,
        body: json!({
            "messageId": "dm-1",
            "channel": "dm-chan-1",
            "emoji": "👍",
            "type": "REPLY",
            "person": "reactor-1",
            "anchor": "author-1"
        }),
    };
    let evs2 = handle_frame(&f31_with_person, "me", &cache);
    let GatewayEvent::Event(v2) = &evs2[0] else {
        panic!();
    };
    assert_eq!(v2["content"]["body"]["user_id"], "reactor-1");
}

#[test]
fn control_voice_disable_parses_string_and_number_disable_to() {
    let cache = OopzCache::default();
    let mut rx = cache.subscribe_voice_bus();

    let f_str = Frame {
        event: 11,
        body: json!({
            "ackId": "0",
            "type": "",
            "area": "a1",
            "disableTo": "1795524926786"
        }),
    };
    let evs_str = handle_frame(&f_str, "me", &cache);
    let GatewayEvent::Event(v_str) = &evs_str[0] else {
        panic!();
    };
    assert_eq!(v_str["content"]["body"]["disableTo"], 1_795_524_926_786i64);
    assert!(matches!(
        rx.try_recv().unwrap(),
        OopzVoiceBusEvent::VoiceDisabled { area, disable_to: 1_795_524_926_786 } if area == "a1"
    ));

    let f_zero_str = Frame {
        event: 11,
        body: json!({
            "area": "a1",
            "disableTo": "0"
        }),
    };
    let evs_zero_str = handle_frame(&f_zero_str, "me", &cache);
    let GatewayEvent::Event(v_zero_str) = &evs_zero_str[0] else {
        panic!();
    };
    assert_eq!(v_zero_str["content"]["body"]["disableTo"], 0);
    assert!(matches!(
        rx.try_recv().unwrap(),
        OopzVoiceBusEvent::VoiceDisabled { area, disable_to: 0 } if area == "a1"
    ));

    let f_num = Frame {
        event: 11,
        body: json!({
            "area": "a1",
            "disableTo": 0
        }),
    };
    let evs_num = handle_frame(&f_num, "me", &cache);
    let GatewayEvent::Event(v_num) = &evs_num[0] else {
        panic!();
    };
    assert_eq!(v_num["content"]["body"]["disableTo"], 0);
    assert!(matches!(
        rx.try_recv().unwrap(),
        OopzVoiceBusEvent::VoiceDisabled { area, disable_to: 0 } if area == "a1"
    ));

    let f_edit = Frame {
        event: 57,
        body: json!({
            "messageId": "m1",
            "channel": "c1",
            "text": "edited",
            "editTime": "1795524926999"
        }),
    };
    let ev_edit = handle_frame(&f_edit, "me", &cache);
    let GatewayEvent::Event(v_edit) = &ev_edit[0] else {
        panic!();
    };
    assert_eq!(
        v_edit["content"]["body"]["updated_at"],
        1_795_524_926_999i64
    );

    let f_live = Frame {
        event: 33,
        body: json!({
            "area": "a1",
            "channel": "c1",
            "uid": "u1",
            "state": "OPEN",
            "framerate": "60",
            "dimensions": "1080p",
            "peopleLimit": "25"
        }),
    };
    let ev_live = handle_frame(&f_live, "me", &cache);
    let GatewayEvent::Event(v_live) = &ev_live[0] else {
        panic!();
    };
    assert_eq!(
        v_live["content"]["body"]["user"]["live_info"]["audience_limit"],
        25
    );
}

#[test]
fn live_frame_updates_and_clears_cached_audience_limit() {
    let cache = OopzCache::default();
    let f_open = Frame {
        event: 33,
        body: json!({
            "area": "a1",
            "channel": "c1",
            "uid": "u1",
            "state": "OPEN",
            "framerate": "60",
            "dimensions": "1080p",
            "peopleLimit": "25"
        }),
    };
    let _ = handle_frame(&f_open, "me", &cache);
    #[cfg(windows)]
    assert_eq!(cache.live_audience_limit("c1", "u1"), 25);

    let f_close = Frame {
        event: 33,
        body: json!({
            "area": "a1",
            "channel": "c1",
            "uid": "u1",
            "state": "CLOSE",
            "framerate": "0",
            "dimensions": "",
            "peopleLimit": 0
        }),
    };
    let _ = handle_frame(&f_close, "me", &cache);
    #[cfg(windows)]
    assert_eq!(cache.live_audience_limit("c1", "u1"), 0);
}
