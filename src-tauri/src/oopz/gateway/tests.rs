use serde_json::json;

use super::super::cache::OopzCache;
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
