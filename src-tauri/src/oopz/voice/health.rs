use std::time::{Instant, SystemTime};

use crate::voice::health::{Checked, Health, Problem};
use crate::voice::{Lost, health};

fn check_health_gap(
    health: &mut Health,
    now: Instant,
    wall: SystemTime,
    ctx_label: &str,
) -> Checked {
    let checked = health.check(now, wall);
    if let Some((mono, wall_gap)) = checked.gap {
        log::warn!(
            "OOPZ {ctx_label}间隔异常：单调 {}ms，系统 {}ms；媒体断开 {:?}",
            mono.as_millis(),
            wall_gap.as_millis(),
            health.down_for(now),
        );
    }
    checked
}

pub(super) fn check_voice_health(
    health: &mut Health,
    connected_at: Instant,
    now: Instant,
    wall: SystemTime,
) -> Option<Lost> {
    let checked = check_health_gap(health, now, wall, "语音检查");
    let problem = checked.problem?;
    log::warn!(
        "OOPZ 语音连接异常 {problem:?}，重建；已连接 {}s，媒体断开 {:?}",
        now.saturating_duration_since(connected_at).as_secs(),
        health.down_for(now),
    );
    Some(Lost {
        message: problem.message().into(),
        urgent: problem.urgent(),
        stable: now.saturating_duration_since(connected_at) >= health::STABLE_AFTER,
    })
}

pub(super) fn on_agora_connection_state(
    health: &mut Health,
    state: i32,
    reason: i32,
    connected_at: Instant,
    now: Instant,
) -> Option<Lost> {
    match state {
        5 => {
            log::warn!("OOPZ Agora 连接失败 state={state} reason={reason}");
            Some(Lost {
                message: format!("Agora 连接失败：{reason}"),
                urgent: false,
                stable: now.saturating_duration_since(connected_at) >= health::STABLE_AFTER,
            })
        }
        3 => {
            if let Some(d) = health.on_media(0, true, now) {
                log::info!(
                    "OOPZ Agora 媒体连接恢复，断开 {}ms reason={reason}",
                    d.as_millis()
                );
            }
            None
        }
        1 | 2 | 4 => {
            health.on_media(0, false, now);
            log::info!("OOPZ Agora 连接状态变更 state={state} reason={reason}");
            None
        }
        _ => {
            log::debug!("OOPZ Agora 未知连接状态 state={state} reason={reason}");
            None
        }
    }
}

pub(super) fn on_wake(
    health: &mut Health,
    connected_at: Instant,
    now: Instant,
    wall: SystemTime,
) -> Option<Lost> {
    let checked = check_health_gap(health, now, wall, "唤醒检查");
    let down = health.down_for(now);
    log::info!("主网关或系统网络已恢复；OOPZ 语音媒体断开 {down:?}");
    let slept = checked.problem == Some(Problem::Slept);
    if !slept && !health.disconnected() {
        return None;
    }
    let message = if slept {
        Problem::Slept.message()
    } else {
        "网络恢复后重新连接"
    };
    Some(Lost {
        message: message.into(),
        urgent: true,
        stable: now.saturating_duration_since(connected_at) >= health::STABLE_AFTER,
    })
}
