use std::time::{Duration, Instant};

use cdapp_lib::audio::capture::live_captures;
use cdapp_lib::audio::output::live_outputs;
use cdapp_lib::kook::voice::health::STABLE_AFTER;
use cdapp_lib::kook::voice::{EndReason, Fault, Phase, VoiceEvent};

#[path = "live_soak/metrics.rs"]
mod metrics;
#[path = "live_soak/signal.rs"]
mod signal;
#[path = "live_soak/support.rs"]
mod support;

use metrics::{alive_tasks, res, slope};
use signal::{heard, median, probe};
use support::{
    ALT_MARK, ALT_TONE, MAIN_MARK, MAIN_TONE, Party, connected_count, count, ended, env, env_num,
    fmt_down, fmt_up, init_log, last_link, opt, reconnecting, start, wait_connected, wait_for,
};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "需要真实账号与语音频道"]
#[allow(clippy::too_many_lines)]
async fn long_call() {
    init_log();
    let (main, alt, ch) = (
        env("CDAPP_LIVE_TOKEN"),
        env("CDAPP_LIVE_TOKEN2"),
        env("CDAPP_LIVE_VOICE"),
    );
    let minutes = env_num("CDAPP_SOAK_MINUTES", 30);
    let base = res();
    let a = start(&main, &ch, MAIN_TONE, MAIN_MARK);
    assert!(wait_connected(&a.log, 1, 20).await, "主号未连接");
    let b = start(&alt, &ch, ALT_TONE, ALT_MARK);
    assert!(wait_connected(&b.log, 1, 20).await, "小号未连接");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let t0 = Instant::now();
    let r0 = res();
    println!(
        "加入前 rss={:.1}MB threads={} fds={}，加入后 rss={:.1}MB threads={} fds={} 采集线程={} 播放线程={}",
        base.rss_mb,
        base.threads,
        base.fds,
        r0.rss_mb,
        r0.threads,
        r0.fds,
        live_captures(),
        live_outputs()
    );
    println!(
        "分钟 | 主号收到 Hz/rms/延迟ms | 小号收到 Hz/rms/延迟ms | rss MB | CPU% | 线程 | fd | 主号接收 | 主号推流 | 小号接收 | 小号推流 | 质量"
    );
    let (mut rss, mut ok, mut delays) = (Vec::new(), 0u64, Vec::new());
    let mut prev_cpu = r0.cpu_s;
    let mut prev_t = t0;
    for m in 1..=minutes {
        let due = t0 + Duration::from_secs(60 * m);
        tokio::time::sleep(due.saturating_duration_since(Instant::now() + Duration::from_secs(5)))
            .await;
        let p = probe(&a, &b, 5000).await;
        let r = res();
        let dt = prev_t.elapsed().as_secs_f64();
        let cpu = (r.cpu_s - prev_cpu) / dt * 100.0;
        prev_cpu = r.cpu_s;
        prev_t = Instant::now();
        let (la, lb) = (last_link(&a.log), last_link(&b.log));
        let good = heard(p[0], ALT_TONE) && heard(p[3], MAIN_TONE);
        ok += u64::from(good);
        delays.extend([p[2], p[5]].into_iter().flatten());
        rss.push(r.rss_mb);
        println!(
            "{m:>3} | {}/{}/{} | {}/{}/{} | {:.1} | {:.1} | {} | {} | {} | {} | {} | {} | {:?}/{:?}",
            opt(p[0], 0),
            opt(p[1], 3),
            opt(p[2], 0),
            opt(p[3], 0),
            opt(p[4], 3),
            opt(p[5], 0),
            r.rss_mb,
            cpu,
            r.threads,
            r.fds,
            la.map_or_else(|| "-".into(), |l| fmt_down(l.2)),
            fmt_up(la.and_then(|l| l.1)),
            lb.map_or_else(|| "-".into(), |l| fmt_down(l.2)),
            fmt_up(lb.and_then(|l| l.1)),
            la.and_then(|l| l.0),
            lb.and_then(|l| l.0),
        );
    }
    let total = t0.elapsed().as_secs_f64();
    let r1 = res();
    let rebuilt = count(&a.log, reconnecting) + count(&b.log, reconnecting);
    let mut d = delays.clone();
    let med = median(&mut d);
    let (lo, hi) = delays
        .iter()
        .fold((f64::MAX, 0.0f64), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    println!(
        "通话 {:.1} 分钟，双向可听 {ok}/{minutes} 次，重建 {rebuilt} 次，平均 CPU {:.1}%，\
         rss 从 {:.1} 到 {:.1} MB，斜率 {:.3} MB/分钟，线程 {}→{}，fd {}→{}，延迟中位数 {} ms，样本 {} 个，范围 {:.0}–{:.0} ms",
        total / 60.0,
        (r1.cpu_s - r0.cpu_s) / total * 100.0,
        rss.first().copied().unwrap_or(0.0),
        rss.last().copied().unwrap_or(0.0),
        slope(&rss),
        r0.threads,
        r1.threads,
        r0.fds,
        r1.fds,
        opt(med, 0),
        delays.len(),
        if delays.is_empty() { 0.0 } else { lo },
        hi,
    );
    let t = Instant::now();
    a.session.leave().await;
    let la = t.elapsed().as_millis();
    let t = Instant::now();
    b.session.leave().await;
    println!("离开耗时 主号 {la} ms，小号 {} ms", t.elapsed().as_millis());
    tokio::time::sleep(Duration::from_millis(500)).await;
    let r2 = res();
    println!(
        "退出后 采集线程={} 播放线程={} threads={} fds={} rss={:.1}MB",
        live_captures(),
        live_outputs(),
        r2.threads,
        r2.fds,
        r2.rss_mb
    );
    assert_eq!(live_captures() + live_outputs(), 0);
    assert!(ok * 10 >= minutes * 9, "双向可听的分钟数不足九成");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "需要真实账号与语音频道"]
#[allow(clippy::many_single_char_names)]
async fn join_leave_rounds() {
    let (main, alt, ch) = (
        env("CDAPP_LIVE_TOKEN"),
        env("CDAPP_LIVE_TOKEN2"),
        env("CDAPP_LIVE_VOICE"),
    );
    let rounds = env_num("CDAPP_SOAK_ROUNDS", 20);
    let b = start(&alt, &ch, ALT_TONE, ALT_MARK);
    assert!(wait_connected(&b.log, 1, 20).await, "小号未连接");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let r0 = res();
    let tasks0 = alive_tasks();
    println!(
        "初始 rss={:.1}MB threads={} fds={} tokio 任务={tasks0}",
        r0.rss_mb, r0.threads, r0.fds
    );
    println!(
        "轮次 | 加入ms | 主号收到Hz | 小号收到Hz | rss MB | 线程 | fd | tokio 任务 | 采集/播放线程"
    );
    let (mut rss, mut th, mut fds, mut tasks) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut heard_ok = 0;
    for round in 1..=rounds {
        let t = Instant::now();
        let a = start(&main, &ch, MAIN_TONE, MAIN_MARK);
        assert!(wait_connected(&a.log, 1, 20).await, "第 {round} 轮未连接");
        let join_ms = t.elapsed().as_millis();
        tokio::time::sleep(Duration::from_secs(3)).await;
        let p = probe(&a, &b, 2000).await;
        heard_ok += u32::from(heard(p[0], ALT_TONE) && heard(p[3], MAIN_TONE));
        a.session.leave().await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let r = res();
        let n = alive_tasks();
        #[allow(clippy::cast_precision_loss)]
        {
            rss.push(r.rss_mb);
            th.push(r.threads as f64);
            fds.push(r.fds as f64);
            tasks.push(n as f64);
        }
        println!(
            "{round:>2} | {join_ms} | {} | {} | {:.1} | {} | {} | {n} | {}/{}",
            opt(p[0], 0),
            opt(p[3], 0),
            r.rss_mb,
            r.threads,
            r.fds,
            live_captures(),
            live_outputs()
        );
    }
    b.session.leave().await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let r1 = res();
    let half = rss.len() / 2;
    println!(
        "共 {rounds} 轮，双向可听 {heard_ok}/{rounds} 轮。\
         rss 从 {:.1} 到 {:.1} MB，斜率 {:.3} MB/轮，后半段 {:.3}。线程从 {} 到 {}，斜率 {:.3}/轮。\
         fd 从 {} 到 {}，斜率 {:.3}/轮。tokio 任务从 {} 到 {}，斜率 {:.3}/轮。\
         结束后 threads={} fds={} tokio 任务={} 采集/播放线程={}/{}",
        rss[0],
        rss[rss.len() - 1],
        slope(&rss),
        slope(&rss[half..]),
        th[0],
        th[th.len() - 1],
        slope(&th),
        fds[0],
        fds[fds.len() - 1],
        slope(&fds),
        tasks[0],
        tasks[tasks.len() - 1],
        slope(&tasks),
        r1.threads,
        r1.fds,
        alive_tasks(),
        live_captures(),
        live_outputs()
    );
    assert_eq!(live_captures() + live_outputs(), 0);
    assert!(slope(&fds) < 0.5, "fd 持续增长");
    assert!(slope(&th) < 0.5, "线程持续增长");
    assert!(slope(&tasks) < 0.5, "tokio 任务持续增长");
}

async fn recover(a: &Party, b: &Party, fault: Fault, label: &str) -> u128 {
    tokio::time::sleep(STABLE_AFTER + Duration::from_secs(2)).await;
    let before = connected_count(&a.log);
    let t = Instant::now();
    a.session.control().inject(fault);
    assert!(
        wait_connected(&a.log, before + 1, 40).await,
        "{label}后未重新连接"
    );
    let ms = t.elapsed().as_millis();
    tokio::time::sleep(Duration::from_secs(3)).await;
    let p = probe(a, b, 3000).await;
    let (ra, rb) = (heard(p[0], ALT_TONE), heard(p[3], MAIN_TONE));
    let joined = count(&b.log, |e| matches!(e, VoiceEvent::PeerJoined { .. }));
    let left = count(&b.log, |e| matches!(e, VoiceEvent::PeerLeft { .. }));
    println!(
        "{label}：恢复用时 {ms} ms，主号收到 {} Hz，小号收到 {} Hz，成员加入 {joined} 次，离开 {left} 次",
        opt(p[0], 0),
        opt(p[3], 0)
    );
    assert!(ra && rb, "{label}后未恢复双向收听");
    assert!(joined >= left, "{label}后成员状态不一致");
    ms
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "需要真实账号与语音频道"]
#[allow(clippy::many_single_char_names)]
async fn fault_recovery() {
    init_log();
    let (main, alt, ch) = (
        env("CDAPP_LIVE_TOKEN"),
        env("CDAPP_LIVE_TOKEN2"),
        env("CDAPP_LIVE_VOICE"),
    );
    let a = start(&main, &ch, MAIN_TONE, MAIN_MARK);
    assert!(wait_connected(&a.log, 1, 20).await, "主号未连接");
    let b = start(&alt, &ch, ALT_TONE, ALT_MARK);
    assert!(wait_connected(&b.log, 1, 20).await, "小号未连接");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let p = probe(&a, &b, 3000).await;
    println!("主号收到 {} Hz，小号收到 {} Hz", opt(p[0], 0), opt(p[3], 0));
    assert!(heard(p[0], ALT_TONE) && heard(p[3], MAIN_TONE));

    recover(&a, &b, Fault::CloseSignal, "信令断开").await;
    recover(&a, &b, Fault::Sleep, "系统睡眠").await;
    let attempts: Vec<(Option<u32>, Option<u64>)> = a
        .log
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(_, e)| match e {
            VoiceEvent::State {
                phase: Phase::Reconnecting,
                attempt,
                retry_in_ms,
                ..
            } => Some((*attempt, *retry_in_ms)),
            _ => None,
        })
        .collect();
    println!("重连次数与等待时长：{attempts:?}");

    tokio::time::sleep(STABLE_AFTER + Duration::from_secs(2)).await;
    let t = Instant::now();
    a.session.control().inject(Fault::FailJoin);
    assert!(
        wait_for(&a.log, 60, |e| ended(e) == Some(EndReason::Lost)).await,
        "重建次数用尽后未结束"
    );
    let n = a
        .log
        .lock()
        .unwrap()
        .iter()
        .rev()
        .take_while(|(_, e)| {
            !matches!(
                e,
                VoiceEvent::State {
                    phase: Phase::Connected,
                    ..
                }
            )
        })
        .filter(|(_, e)| reconnecting(e))
        .count();
    println!(
        "结束用时 {} ms，重连 {n} 次，会话已结束={}",
        t.elapsed().as_millis(),
        a.session.is_finished()
    );
    let left = wait_for(&b.log, 15, |e| matches!(e, VoiceEvent::PeerLeft { .. })).await;
    println!("小号看到主号离开={left}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(a.session.is_finished());
    let t = Instant::now();
    a.session.leave().await;
    let la = t.elapsed().as_millis();
    let t = Instant::now();
    b.session.leave().await;
    println!("离开耗时 主号 {la} ms，小号 {} ms", t.elapsed().as_millis());
    tokio::time::sleep(Duration::from_millis(500)).await;
    println!(
        "退出后 采集/播放线程={}/{}",
        live_captures(),
        live_outputs()
    );
    assert_eq!(live_captures() + live_outputs(), 0);
}
