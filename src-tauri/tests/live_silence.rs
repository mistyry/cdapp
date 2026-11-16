use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cdapp_lib::audio::capture::Source;
use cdapp_lib::audio::dsp::Gain;
use cdapp_lib::audio::output::Sink as Out;
use cdapp_lib::kook::api::Api;
use cdapp_lib::kook::voice::{MicPrefs, Phase, Sink, VoiceEvent, VoiceSession};

type Log = Arc<Mutex<Vec<(Instant, VoiceEvent)>>>;

fn env(key: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| panic!("缺少环境变量 {key}"))
}

fn env_num(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

struct StderrLog(Instant);

impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
            && (m.target().starts_with("cdapp") || m.target().starts_with("rtc_ice"))
    }

    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!(
                "[{:>8.1}s {} {}] {}",
                self.0.elapsed().as_secs_f64(),
                r.level(),
                r.target(),
                r.args()
            );
        }
    }

    fn flush(&self) {}
}

fn start(token: &str, channel: &str, gain: Gain) -> (VoiceSession, Log) {
    let log: Log = Arc::default();
    let l = log.clone();
    let sink: Sink = Arc::new(move |e| l.lock().unwrap().push((Instant::now(), e)));
    let session = VoiceSession::start_with(
        Api::new(Some(token.to_owned())).unwrap(),
        channel.to_owned(),
        1,
        sink,
        MicPrefs {
            source: Source::Tone(440.0),
            gain,
            output: Out::Null,
            ..MicPrefs::default()
        },
    );
    (session, log)
}

fn phases(log: &Log, p: Phase) -> usize {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(_, e)| matches!(e, VoiceEvent::State { phase, .. } if *phase == p))
        .count()
}

fn last_packets(log: &Log) -> Option<u64> {
    log.lock().unwrap().iter().rev().find_map(|(_, e)| match e {
        VoiceEvent::Link { down, .. } => Some(down.packets),
        _ => None,
    })
}

async fn watch(label: &str, rx: &Log, minutes: u64, t0: Instant) {
    let end = Instant::now() + Duration::from_secs(minutes * 60);
    let mut prev = last_packets(rx).unwrap_or(0);
    while Instant::now() < end {
        tokio::time::sleep(Duration::from_secs(10)).await;
        let now = last_packets(rx).unwrap_or(prev);
        println!(
            "[{:>6.0}s] {label} 接收端累计包 {now}，近 10s 增加 {}，重连 {} 次",
            t0.elapsed().as_secs_f64(),
            now.saturating_sub(prev),
            phases(rx, Phase::Reconnecting)
        );
        prev = now;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "需要真实账号与语音频道"]
async fn remote_silence_does_not_rebuild_receiver() {
    let t0 = Instant::now();
    let l: &'static StderrLog = Box::leak(Box::new(StderrLog(t0)));
    if log::set_logger(l).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let ch = env("CDAPP_LIVE_VOICE");
    let rx_gain = Gain::default();
    rx_gain.set(0);
    let (rx, rx_log) = start(&env("CDAPP_LIVE_TOKEN"), &ch, rx_gain);
    let tx_gain = Gain::default();
    let (tx, tx_log) = start(&env("CDAPP_LIVE_TOKEN2"), &ch, tx_gain.clone());
    for _ in 0..300 {
        if phases(&rx_log, Phase::Connected) > 0 && phases(&tx_log, Phase::Connected) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(phases(&rx_log, Phase::Connected) > 0, "接收端未连接");
    assert!(phases(&tx_log, Phase::Connected) > 0, "发送端未连接");
    rx.control().pause(true).await.unwrap();
    println!(
        "[{:>6.0}s] 双方已连接，接收端关麦，发送端播放合成音",
        t0.elapsed().as_secs_f64()
    );
    watch("发声", &rx_log, 1, t0).await;
    tx_gain.set(0);
    println!(
        "[{:>6.0}s] 发送端增益置 0，开麦静音输入",
        t0.elapsed().as_secs_f64()
    );
    watch("静音", &rx_log, env_num("CDAPP_SILENT_MINUTES", 5), t0).await;
    let mute_min = env_num("CDAPP_MUTE_MINUTES", 0);
    if mute_min > 0 {
        tx.control().pause(true).await.unwrap();
        println!("[{:>6.0}s] 发送端关麦", t0.elapsed().as_secs_f64());
        watch("关麦", &rx_log, mute_min, t0).await;
    }
    let (r1, r2) = (
        phases(&rx_log, Phase::Reconnecting),
        phases(&tx_log, Phase::Reconnecting),
    );
    println!("结束：接收端重连 {r1} 次，发送端重连 {r2} 次");
    tx.leave().await;
    rx.leave().await;
    assert_eq!(r1, 0, "对方静默期间接收端发生重建");
}
