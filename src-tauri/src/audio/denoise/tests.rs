use wasmtime::format_err;

use super::stage::RNN_FRAME;
use super::wasm::checked_range;
use super::*;

#[test]
fn agora_without_instance_falls_back_to_rnnoise() {
    let _g = TEST_LOCK.blocking_lock();
    let d = Denoise::default();
    let mut s = d.stage();
    let mut x = vec![0.5f32; 300];
    s.process(&mut x);
    assert_eq!(x, vec![0.5f32; 300]);
    d.set(true);
    let mut x = vec![0.5f32; 300];
    s.process(&mut x);
    assert!(s.fallback);
    assert_eq!(x.len() + s.pending.len(), 300);
}

#[test]
fn child_shares_mode_and_hook() {
    let _g = TEST_LOCK.blocking_lock();
    let d = Denoise::default();
    let hits = Arc::new(Mutex::new(0));
    let h = hits.clone();
    d.on_fail(Box::new(move |_| *h.lock().unwrap() += 1));
    let c = d.child();
    assert!(c.on());
    d.set_mode(Mode::Rnnoise);
    assert_eq!(c.mode(), Mode::Rnnoise);
    retry_agora();
    c.fail(&format_err!("x"));
    assert_eq!(*hits.lock().unwrap(), 1);
    assert!(broken());
    retry_agora();
}

#[test]
fn rnnoise_instance_is_prebuilt_outside_callback() {
    let d = Denoise::default();
    d.set(true);
    d.set_mode(Mode::Rnnoise);
    let mut s = d.stage();
    assert!(s.rnn.is_some() && !s.rnn_used);
    let first: *const _ = s.rnn.as_deref().unwrap();
    let mut v = vec![0.1f32; RNN_FRAME];
    s.process(&mut v);
    assert_eq!(v.len(), RNN_FRAME);
    let used: *const _ = s.rnn.as_deref().unwrap();
    assert!(std::ptr::eq(first, used));
}

#[test]
fn rnnoise_keeps_sample_count_and_mode_switch_flushes() {
    let d = Denoise::default();
    d.set(true);
    d.set_mode(Mode::Rnnoise);
    let mut s = d.stage();
    let mut total = 0;
    for _ in 0..10 {
        let mut x = vec![0.01f32; 300];
        s.process(&mut x);
        total += x.len();
    }
    assert_eq!(total, 3000 / RNN_FRAME * RNN_FRAME);
    d.set(false);
    let mut x = vec![0.0f32; 10];
    s.process(&mut x);
    assert_eq!(total + x.len(), 3010);
}

#[test]
fn failure_marks_broken_and_notifies_once() {
    let _g = TEST_LOCK.blocking_lock();
    let d = Denoise::default();
    let hits = Arc::new(Mutex::new(Vec::new()));
    let h = hits.clone();
    d.on_fail(Box::new(move |r| h.lock().unwrap().push(r)));
    d.set(true);
    retry_agora();
    d.fail(&format_err!("陷入"));
    assert!(d.on() && broken());
    d.fail(&format_err!("再次"));
    assert_eq!(*hits.lock().unwrap(), vec!["陷入".to_owned()]);
    retry_agora();
    d.fail(&format_err!("第三次"));
    assert_eq!(hits.lock().unwrap().len(), 2);
    retry_agora();
}

#[test]
fn unknown_and_legacy_modes_map_to_agora() {
    assert_eq!(
        serde_json::from_str::<Mode>("\"agora\"").unwrap(),
        Mode::Agora
    );
    assert_eq!(
        serde_json::from_str::<Mode>("\"kook\"").unwrap(),
        Mode::Agora
    );
    assert_eq!(serde_json::from_str::<Mode>("\"x\"").unwrap(), Mode::Agora);
    assert_eq!(serde_json::to_string(&Mode::Agora).unwrap(), "\"agora\"");
    assert_eq!(
        serde_json::to_string(&Mode::Rnnoise).unwrap(),
        "\"rnnoise\""
    );
}

#[test]
fn checked_range_rejects_negative_and_overflow() {
    assert_eq!(checked_range(16, 4).unwrap(), 16..20);
    assert!(checked_range(-1, 4).is_err());
    assert!(checked_range(1, usize::MAX).is_err());
}
