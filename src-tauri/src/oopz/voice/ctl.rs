use std::time::Duration;

use crate::voice::{Ctl, EndReason, Outcome, Prefs, Sink, offline_ctl};

pub(super) const EXIT_ROOM_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) async fn await_with_offline_ctl<F: std::future::Future>(
    fut: F,
    ctl: &mut tokio::sync::mpsc::UnboundedReceiver<Ctl>,
    sink: &Sink,
    prefs: &Prefs,
) -> Option<F::Output> {
    tokio::pin!(fut);
    loop {
        tokio::select! {
            biased;
            c = ctl.recv() => match c {
                Some(Ctl::Leave) | None => return None,
                Some(c) => offline_ctl(c, sink, prefs),
            },
            res = &mut fut => return Some(res),
        }
    }
}

pub(super) fn drain_offline_ctl(
    ctl: &mut tokio::sync::mpsc::UnboundedReceiver<Ctl>,
    sink: &Sink,
    prefs: &Prefs,
) -> bool {
    loop {
        match ctl.try_recv() {
            Ok(Ctl::Leave) | Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                return false;
            }
            Ok(c) => offline_ctl(c, sink, prefs),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => return true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum JoinWait {
    Ready,
    Left,
    Lost(String),
    Failed(String),
}

pub(super) async fn wait_for_join<E>(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<E>,
    timeout: Duration,
    ctl: &mut tokio::sync::mpsc::UnboundedReceiver<Ctl>,
    sink: &Sink,
    prefs: &Prefs,
    classify: impl Fn(E) -> Option<JoinWait>,
) -> JoinWait {
    let wait_fut = async {
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                biased;
                ev = rx.recv() => match ev {
                    Some(e) => if let Some(res) = classify(e) {
                        return res;
                    }
                    None => return JoinWait::Lost("Agora 事件通道中断".into()),
                },
                () = &mut deadline => return JoinWait::Lost("加入 Agora 语音频道超时".into()),
            }
        }
    };
    match await_with_offline_ctl(wait_fut, ctl, sink, prefs).await {
        Some(JoinWait::Ready) => {
            if drain_offline_ctl(ctl, sink, prefs) {
                JoinWait::Ready
            } else {
                JoinWait::Left
            }
        }
        Some(other) => other,
        None => JoinWait::Left,
    }
}

pub(super) fn should_exit_room(outcome: &Outcome) -> bool {
    !matches!(
        outcome,
        Outcome::End(
            EndReason::Kicked | EndReason::Replaced | EndReason::Password | EndReason::Unauthorized,
            _,
        )
    )
}

pub(super) async fn exit_room_timeout<F, T, E>(fut: F) -> bool
where
    F: std::future::Future<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    match tokio::time::timeout(EXIT_ROOM_TIMEOUT, fut).await {
        Ok(Ok(_)) => true,
        Ok(Err(e)) => {
            log::warn!("OOPZ 退出语音频道请求失败：{e}");
            false
        }
        Err(_) => {
            log::warn!("OOPZ 退出语音频道请求超时");
            false
        }
    }
}
