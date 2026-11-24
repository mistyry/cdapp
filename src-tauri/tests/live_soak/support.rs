use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cdapp_lib::audio::capture::Source;
use cdapp_lib::audio::output::Sink as Out;
use cdapp_lib::kook::api::Api;
use cdapp_lib::kook::voice::health::{DownStats, Quality, UpStats};
use cdapp_lib::kook::voice::{
    EndReason, MicPrefs, Phase, Sink, VoiceEvent, VoiceSession, start_with,
};

pub(crate) type Log = Arc<Mutex<Vec<(f64, VoiceEvent)>>>;

pub(crate) const MAIN_TONE: f32 = 523.0;
pub(crate) const ALT_TONE: f32 = 660.0;
pub(crate) const MAIN_MARK: f32 = 1200.0;
pub(crate) const ALT_MARK: f32 = 1500.0;

pub(crate) fn env(key: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| panic!("缺少环境变量 {key}"))
}

pub(crate) fn env_num(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

struct StderrLog(Instant);

impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info && m.target().starts_with("cdapp")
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

pub(crate) fn init_log() {
    let l: &'static StderrLog = Box::leak(Box::new(StderrLog(Instant::now())));
    if log::set_logger(l).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

#[derive(Default)]
pub(crate) struct Rec {
    pub(crate) samples: Vec<f32>,
}

pub(crate) struct Party {
    pub(crate) session: VoiceSession,
    pub(crate) log: Log,
    pub(crate) tap: Arc<Mutex<Vec<f32>>>,
}

pub(crate) fn start(token: &str, channel: &str, tone: f32, mark: f32) -> Party {
    let log: Log = Arc::default();
    let tap = Arc::new(Mutex::new(Vec::new()));
    let l = log.clone();
    let sink: Sink = Arc::new(move |e| l.lock().unwrap().push((now_ms(), e)));
    let api = Api::new(Some(token.to_owned())).unwrap();
    let session = start_with(
        api,
        channel.to_owned(),
        1,
        sink,
        MicPrefs {
            source: Source::Marked(tone, mark),
            output: Out::Null,
            tap: Some(tap.clone()),
            ..MicPrefs::default()
        },
    );
    Party { session, log, tap }
}

pub(crate) async fn wait_for(log: &Log, secs: u64, f: impl Fn(&VoiceEvent) -> bool) -> bool {
    for _ in 0..secs * 10 {
        if log.lock().unwrap().iter().any(|(_, e)| f(e)) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

pub(crate) fn connected_count(log: &Log) -> usize {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(_, e)| {
            matches!(
                e,
                VoiceEvent::State {
                    phase: Phase::Connected,
                    ..
                }
            )
        })
        .count()
}

pub(crate) async fn wait_connected(log: &Log, n: usize, secs: u64) -> bool {
    for _ in 0..secs * 10 {
        if connected_count(log) >= n {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

pub(crate) async fn record(tap: &Arc<Mutex<Vec<f32>>>, ms: u64) -> (Rec, f64) {
    tap.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_millis(ms)).await;
    let samples = std::mem::take(&mut *tap.lock().unwrap());
    (Rec { samples }, now_ms())
}

pub(crate) fn last_link(log: &Log) -> Option<(Option<Quality>, Option<UpStats>, DownStats)> {
    log.lock().unwrap().iter().rev().find_map(|(_, e)| match e {
        VoiceEvent::Link {
            quality, up, down, ..
        } => Some((*quality, *up, *down)),
        _ => None,
    })
}

pub(crate) fn count(log: &Log, f: impl Fn(&VoiceEvent) -> bool) -> usize {
    log.lock().unwrap().iter().filter(|(_, e)| f(e)).count()
}

pub(crate) fn reconnecting(e: &VoiceEvent) -> bool {
    matches!(
        e,
        VoiceEvent::State {
            phase: Phase::Reconnecting,
            ..
        }
    )
}

pub(crate) fn ended(e: &VoiceEvent) -> Option<EndReason> {
    match e {
        VoiceEvent::State {
            phase: Phase::Disconnected,
            reason,
            ..
        } => *reason,
        _ => None,
    }
}

pub(crate) fn fmt_up(up: Option<UpStats>) -> String {
    up.map_or_else(
        || "无".into(),
        |u| {
            format!(
                "score={} loss={:.3} pkts={} lost={} kbps={}",
                u.score,
                u.loss,
                u.packets,
                u.lost,
                u.bitrate / 1000
            )
        },
    )
}

pub(crate) fn fmt_down(d: DownStats) -> String {
    format!(
        "pkts={} lost={} late={} overflow={} underruns={} depth={}ms",
        d.packets, d.lost, d.late, d.overflow, d.underruns, d.depth_ms
    )
}

pub(crate) fn opt(v: Option<f64>, digits: usize) -> String {
    v.map_or_else(|| "-".into(), |x| format!("{x:.digits$}"))
}
