use serde_json::json;

use super::super::cache::{CachedPerson, CachedSticker, OopzCache};
use super::dispatch::handle_frame;
use super::normalize::normalize_oopz_message;
use super::protocol::Frame;
use crate::platform::types::GatewayEvent;

#[test]
fn normalizes_custom_stickers_with_and_without_url() {
    let cache = OopzCache::default();
    let sticker_url = "https://stickercdn.oopz.cn/im/s1.webp";
    let custom = normalize_oopz_message(
        &json!({
            "messageId": "st-1",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660402",
            "type": "STICKER",
            "content": "",
            "attachments": [{
                "attachmentType": "STICKER",
                "fileKey": "/im/s1.webp",
                "url": sticker_url
            }]
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(custom["type"], 2);
    assert_eq!(custom["content"], sticker_url);
    assert_eq!(custom["sticker"], true);

    let custom_no_url = normalize_oopz_message(
        &json!({
            "messageId": "st-2",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660403",
            "type": "STICKER",
            "content": "",
            "attachments": []
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(custom_no_url["type"], 1);
    assert_eq!(custom_no_url["content"], "[贴纸]");
}

#[test]
fn normalizes_official_stickers_hit_miss_and_mixed() {
    let cache = OopzCache::default();
    let miss_official = normalize_oopz_message(
        &json!({
            "messageId": "st-3",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660404",
            "type": "TEXT",
            "content": "![STICKER]('024')"
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(miss_official["type"], 1);
    assert_eq!(miss_official["content"], "![STICKER]('024')");
    cache.set_official_stickers(Vec::new());
    assert!(!cache.official_stickers_loaded());

    let official_url = "https://resourcecdn.oopz.cn/official_sticker/paper.webp";
    cache.set_official_stickers(vec![CachedSticker {
        id: "024".into(),
        name: "布".into(),
        url: official_url.into(),
        width: 100,
        height: 100,
    }]);
    let hit_official = normalize_oopz_message(
        &json!({
            "messageId": "st-4",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660405",
            "type": "TEXT",
            "content": "![STICKER]('024')"
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(hit_official["type"], 2);
    assert_eq!(hit_official["content"], official_url);
    assert_eq!(hit_official["sticker"], true);
    assert_eq!(hit_official["oopzStickers"]["024"]["name"], "布");

    let mixed_official = normalize_oopz_message(
        &json!({
            "messageId": "st-5",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660406",
            "type": "TEXT",
            "content": "出拳 ![STICKER]('024')"
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(mixed_official["type"], 1);
    assert_eq!(mixed_official["content"], "出拳 ![STICKER]('024')");
    assert_eq!(mixed_official["oopzStickers"]["024"]["url"], official_url);
}

fn test_person(uid: &str, pid: &str, name: &str, avatar: &str) -> CachedPerson {
    CachedPerson {
        uid: uid.into(),
        pid: pid.into(),
        common_id: pid.into(),
        name: name.into(),
        avatar: avatar.into(),
        bot: false,
        system: false,
    }
}

#[test]
fn preserves_mixed_text_multi_image_and_bot_mentions() {
    let cache = OopzCache::default();
    cache.remember_person(test_person(
        "u-target",
        "1",
        "队友甲",
        "https://cdn.oopz.cn/av.png",
    ));

    let mixed = normalize_oopz_message(
        &json!({
            "messageId": "m-mix",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660410",
            "type": "TEXT",
            "content": "![IMAGEw708h934](/im/a.webp)\n往外走！",
            "attachments": [{
                "attachmentType": "IMAGE",
                "fileKey": "/im/a.webp",
                "url": "https://imimagecdn.oopz.cn/im/a.webp",
                "width": 708,
                "height": 934
            }]
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(mixed["type"], 1);
    assert_eq!(mixed["content"], "![IMAGEw708h934](/im/a.webp)\n往外走！");
    assert_eq!(mixed["oopzAttachments"].as_array().unwrap().len(), 1);

    let multi = normalize_oopz_message(
        &json!({
            "messageId": "m-multi",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660411",
            "type": "TEXT",
            "content": "![IMAGEw10h10](/im/1.webp)\n![IMAGEw20h20](/im/2.webp)",
            "attachments": [
                { "attachmentType": "IMAGE", "fileKey": "/im/1.webp", "url": "https://imimagecdn.oopz.cn/im/1.webp" },
                { "attachmentType": "IMAGE", "fileKey": "/im/2.webp", "url": "https://imimagecdn.oopz.cn/im/2.webp" }
            ]
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(multi["type"], 1);
    assert_eq!(multi["oopzAttachments"].as_array().unwrap().len(), 2);

    let bot_msg = normalize_oopz_message(
        &json!({
            "messageId": "m-bot",
            "area": "a1",
            "channel": "c1",
            "person": "chatrobot00000000000000000000000",
            "timestamp": "1794813653660412",
            "type": "TEXT",
            "content": "(met)u-target(met) 你好",
            "senderIsBot": true,
            "senderBotType": "CHAT_ROBOT"
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(bot_msg["author"]["bot"], true);
    assert_eq!(bot_msg["author"]["is_sys"], false);
    assert_eq!(bot_msg["author"]["username"], "OOPZ 助手");
    assert_eq!(bot_msg["kmarkdown"]["mention_part"][0]["id"], "u-target");
    assert_eq!(
        bot_msg["kmarkdown"]["mention_part"][0]["username"],
        "队友甲"
    );

    let other_bot = normalize_oopz_message(
        &json!({
            "messageId": "m-bot2",
            "area": "a1",
            "channel": "c1",
            "person": "bot-other-uid",
            "timestamp": "1794813653660415",
            "type": "TEXT",
            "content": "hi",
            "senderIsBot": true,
            "senderBotType": "CUSTOM"
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(other_bot["author"]["bot"], true);
    assert_eq!(other_bot["author"]["is_sys"], false);
    assert_eq!(other_bot["author"]["username"], "机器人");
}

#[test]
fn preserves_video_metadata_cards_and_gateway_extras() {
    let cache = OopzCache::default();
    cache.remember_person(CachedPerson {
        uid: "u-target".into(),
        pid: "1".into(),
        common_id: "1".into(),
        name: "队友甲".into(),
        avatar: String::new(),
        bot: false,
        system: false,
    });
    let video_msg = normalize_oopz_message(
        &json!({
            "messageId": "m-vid",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660413",
            "type": "VIDEO",
            "content": "",
            "attachments": [{
                "attachmentType": "VIDEO",
                "url": "https://imvideocdn.oopz.cn/v.mp4",
                "displayName": "clip.mp4",
                "fileSize": 1024,
                "width": 1280,
                "height": 720,
                "duration": 12,
                "previewImage": "https://imvideocdn.oopz.cn/v.webp"
            }]
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(video_msg["type"], 3);
    assert_eq!(
        video_msg["attachments"]["poster"],
        "https://imvideocdn.oopz.cn/v.webp"
    );
    assert_eq!(video_msg["attachments"]["width"], 1280);
    assert_eq!(video_msg["attachments"]["height"], 720);
    assert_eq!(video_msg["attachments"]["duration"], 12.0);

    let frame = Frame {
        event: 9,
        body: json!({
            "area": "a1",
            "channel": "c1",
            "messageId": "m-card",
            "person": "u1",
            "timestamp": "1794813653660414",
            "type": "TEXT",
            "content": "(met)u-target(met) https://oopz.cn/i/LfIObx",
            "cards": [{
                "itemType": "AREA",
                "areaName": "来瓦杯",
                "code": "LfIObx",
                "status": "INVITE_NORMAL",
                "avatar": "https://areacdn.oopz.cn/a.webp",
                "onlineCount": 8,
                "subScribeNum": 28
            }]
        }),
    };
    let evs = handle_frame(&frame, "me", &cache);
    let GatewayEvent::Event(ev) = &evs[0] else {
        panic!();
    };
    assert_eq!(
        ev["extra"]["kmarkdown"]["mention_part"][0]["id"],
        "u-target"
    );
    assert_eq!(ev["extra"]["embeds"][0]["type"], "oopz-invite");
    assert_eq!(ev["extra"]["embeds"][0]["name"], "来瓦杯");
    assert_eq!(ev["extra"]["embeds"][0]["url"], "https://oopz.cn/i/LfIObx");
    assert_eq!(ev["extra"]["embeds"][0]["onlineCount"], 8);
    assert_eq!(ev["extra"]["embeds"][0]["memberCount"], 28);
}

#[test]
fn edit_frame_hydrates_mentions_embeds_stickers_and_text_single_media_maps_kind() {
    let cache = OopzCache::default();
    cache.remember_person(CachedPerson {
        uid: "u-edit".into(),
        pid: "2".into(),
        common_id: "2".into(),
        name: "编辑提及".into(),
        avatar: "https://cdn.oopz.cn/u.png".into(),
        bot: false,
        system: false,
    });
    cache.set_official_stickers(vec![CachedSticker {
        id: "024".into(),
        name: "布".into(),
        url: "https://resourcecdn.oopz.cn/official_sticker/paper.webp".into(),
        width: 100,
        height: 100,
    }]);

    let frame = Frame {
        event: 57,
        body: json!({
            "channel": "c1",
            "messageId": "m-ed",
            "text": "(met)u-edit(met) ![STICKER]('024')",
            "editTime": 1_700_000_000_000i64,
            "cards": [{
                "itemType": "AREA",
                "areaName": "新域",
                "code": "NewCd1",
                "status": "INVITE_NORMAL"
            }]
        }),
    };
    let evs = handle_frame(&frame, "me", &cache);
    let GatewayEvent::Event(ev) = &evs[0] else {
        panic!();
    };
    let body = &ev["content"]["body"];
    assert_eq!(body["kmarkdown"]["mention_part"][0]["id"], "u-edit");
    assert_eq!(body["embeds"][0]["name"], "新域");
    assert_eq!(body["oopzStickers"]["024"]["name"], "布");

    for (att_type, expected_kind) in [("VIDEO", 3), ("FILE", 4), ("AUDIO", 8)] {
        let m = normalize_oopz_message(
            &json!({
                "messageId": format!("m-{att_type}"),
                "area": "a1",
                "channel": "c1",
                "person": "u1",
                "timestamp": "1794813653660500",
                "type": "TEXT",
                "content": "",
                "attachments": [{
                    "attachmentType": att_type,
                    "url": "https://cdn.oopz.cn/media.bin"
                }]
            }),
            false,
            "me",
            &cache,
        )
        .unwrap();
        assert_eq!(m["type"], expected_kind);
    }

    let missing_img_url = normalize_oopz_message(
        &json!({
            "messageId": "m-img-no-url",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660501",
            "type": "TEXT",
            "content": "![IMAGEw100h100](/im/missing.webp)",
            "attachments": [{
                "attachmentType": "IMAGE",
                "fileKey": "/im/missing.webp",
                "url": ""
            }]
        }),
        false,
        "me",
        &cache,
    )
    .unwrap();
    assert_eq!(missing_img_url["type"], 2);
    assert_eq!(missing_img_url["content"], "");
}
