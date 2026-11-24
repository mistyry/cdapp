use wasmtime::format_err;

use super::stage::RNN_FRAME;
use super::wasm::civil;
use super::*;

static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn civil_dates() {
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(civil(19_723), (2024, 1, 1));
    assert_eq!(civil(19_782), (2024, 2, 29));
}

#[test]
fn kook_without_instance_falls_back_to_rnnoise() {
    let _g = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let _g = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let d = Denoise::default();
    let hits = Arc::new(Mutex::new(0));
    let h = hits.clone();
    d.on_fail(Box::new(move |_| *h.lock().unwrap() += 1));
    let c = d.child();
    assert!(c.on());
    d.set_mode(Mode::Rnnoise);
    assert_eq!(c.mode(), Mode::Rnnoise);
    retry_kook();
    c.fail(&format_err!("x"));
    assert_eq!(*hits.lock().unwrap(), 1);
    assert!(broken());
    retry_kook();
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
    let _g = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let d = Denoise::default();
    let hits = Arc::new(Mutex::new(Vec::new()));
    let h = hits.clone();
    d.on_fail(Box::new(move |r| h.lock().unwrap().push(r)));
    d.set(true);
    retry_kook();
    d.fail(&format_err!("陷入"));
    assert!(d.on() && broken());
    d.fail(&format_err!("再次"));
    assert_eq!(*hits.lock().unwrap(), vec!["陷入".to_owned()]);
    retry_kook();
    d.fail(&format_err!("第三次"));
    assert_eq!(hits.lock().unwrap().len(), 2);
    retry_kook();
}

#[test]
fn unknown_mode_falls_back_to_kook() {
    let m: Mode = serde_json::from_str("\"x\"").unwrap();
    assert_eq!(m, Mode::Kook);
    assert_eq!(
        serde_json::to_string(&Mode::Rnnoise).unwrap(),
        "\"rnnoise\""
    );
}
