use cdapp_rtc_bridge::{NAME_LEN, RawSource};

use super::live::event;
use super::types::{ERR_JOIN, ERR_LOAD, ERR_NOT_STARTED, ERR_SUBSCRIBE, OK, check};
use super::watch::watch_event;
use super::{BridgeError, Event, Source, SourceKind, WatchEvent, parse_id};

#[test]
fn maps_return_codes() {
    assert_eq!(check(OK, 0), Ok(()));
    assert_eq!(check(ERR_NOT_STARTED, 0), Err(BridgeError::NotStarted));
    assert_eq!(check(ERR_LOAD, 126), Err(BridgeError::Load(126)));
    assert_eq!(check(ERR_JOIN, -1000), Err(BridgeError::Join(-1000)));
    assert_eq!(check(-99, 0), Err(BridgeError::Unknown(-99)));
}

#[test]
fn maps_events() {
    assert_eq!(event(1, 0, 0, 0, 0), Some(Event::RoomState(0)));
    assert_eq!(
        event(2, 1920, 1080, 0, 0),
        Some(Event::FirstFrame {
            width: 1920,
            height: 1080
        })
    );
    assert_eq!(event(4, 0, 0, 0, 0), Some(Event::TokenWillExpire));
    assert_eq!(event(8, 0, 0, 0, 0), Some(Event::SourceGone));
    assert_eq!(event(9, 1, 0, 0, 0), Some(Event::Paused(true)));
    assert_eq!(event(9, 0, 0, 0, 0), Some(Event::Paused(false)));
    assert_eq!(event(99, 0, 0, 0, 0), None);
}

#[test]
fn maps_watch_events() {
    assert_eq!(watch_event(1, 0, 0, 0, 0), Some(WatchEvent::RoomState(0)));
    assert_eq!(watch_event(1, 0, 1, 0, 0), Some(WatchEvent::RoomState(0)));
    assert_eq!(
        watch_event(1, -1000, 1, 0, 0),
        Some(WatchEvent::RoomState(-1000))
    );
    assert_eq!(watch_event(2, 1, 0, 0, 0), Some(WatchEvent::Published));
    assert_eq!(watch_event(2, 0, 3, 0, 0), Some(WatchEvent::Unpublished(3)));
    assert_eq!(
        watch_event(3, 0, 0, 0, 0),
        Some(WatchEvent::TokenWillExpire)
    );
    assert_eq!(
        watch_event(4, 2000, 1920, 1080, 1),
        Some(WatchEvent::Stats {
            kbps: 2000,
            width: 1920,
            height: 1080,
            stalls: 1
        })
    );
    assert_eq!(watch_event(6, 0, 0, 0, 0), Some(WatchEvent::Ended));
    assert_eq!(watch_event(7, 1, 0, 0, 0), Some(WatchEvent::Paused(true)));
    assert_eq!(watch_event(7, 0, 0, 0, 0), Some(WatchEvent::Paused(false)));
    assert_eq!(watch_event(8, 0, 0, 0, 0), Some(WatchEvent::PeersReset));
    assert_eq!(watch_event(9, 0, 0, 0, 0), None);
    assert_eq!(check(ERR_SUBSCRIBE, -2), Err(BridgeError::Subscribe(-2)));
}

#[test]
fn source_id_round_trips_as_string() {
    let s = Source {
        kind: SourceKind::Window,
        id: u64::MAX,
        pid: 1,
        primary: false,
        width: 1,
        height: 1,
        name: String::new(),
        application: String::new(),
    };
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["id"], "18446744073709551615");
    assert_eq!(v["kind"], "window");
    assert_eq!(parse_id(v["id"].as_str().unwrap()), Ok(u64::MAX));
    assert_eq!(parse_id("x"), Err(BridgeError::Source));
}

#[test]
fn layout_matches_header() {
    assert_eq!(
        std::mem::size_of::<RawSource>(),
        8 + 8 + 6 * 4 + 2 * NAME_LEN
    );
}
