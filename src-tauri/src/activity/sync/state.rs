use std::collections::HashSet;
use std::sync::Mutex;

use serde::Serialize;
use tokio::sync::watch;

use crate::activity::collector::SystemSnapshot;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStatus {
    pub detected_game: Option<String>,
    pub detected_music: Option<String>,
    pub kook_published: Option<String>,
    pub oopz_published: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ActiveGameProcesses {
    pub kook: Option<String>,
    pub oopz: Option<String>,
}

impl ActiveGameProcesses {
    #[must_use]
    pub fn to_set(&self) -> HashSet<String> {
        let mut set = HashSet::new();
        if let Some(p) = &self.kook {
            set.insert(p.clone());
        }
        if let Some(p) = &self.oopz {
            set.insert(p.clone());
        }
        set
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct SinkSyncResult {
    pub matched_game: Option<String>,
    pub published_game_process: Option<String>,
    pub published: Option<String>,
}

pub(super) struct PlatformOutcome<'a> {
    pub gen_tx: &'a watch::Sender<u64>,
    pub start_gen: u64,
    pub result: Option<SinkSyncResult>,
}

fn format_detected_music(snapshot: &SystemSnapshot) -> Option<String> {
    snapshot.music.as_ref().map(|m| {
        if m.artist.is_empty() {
            m.title.clone()
        } else {
            format!("{} - {}", m.title, m.artist)
        }
    })
}

pub(super) fn apply_sync_status(
    status: &Mutex<ActivityStatus>,
    active_processes: &Mutex<ActiveGameProcesses>,
    snapshot: &SystemSnapshot,
    kook: PlatformOutcome<'_>,
    oopz: PlatformOutcome<'_>,
) {
    let kook_valid = if *kook.gen_tx.borrow() == kook.start_gen {
        kook.result
    } else {
        None
    };
    let oopz_valid = if *oopz.gen_tx.borrow() == oopz.start_gen {
        oopz.result
    } else {
        None
    };
    if let Ok(mut st) = status.lock() {
        if kook_valid.is_some() || oopz_valid.is_some() {
            st.detected_music = format_detected_music(snapshot);
            st.detected_game = kook_valid
                .as_ref()
                .and_then(|r| r.matched_game.clone())
                .or_else(|| oopz_valid.as_ref().and_then(|r| r.matched_game.clone()));
        }
        if let Some(kr) = &kook_valid {
            st.kook_published.clone_from(&kr.published);
        }
        if let Some(or) = &oopz_valid {
            st.oopz_published.clone_from(&or.published);
        }
    }
    if let Ok(mut active) = active_processes.lock() {
        if let Some(kr) = &kook_valid {
            active.kook.clone_from(&kr.published_game_process);
        }
        if let Some(or) = &oopz_valid {
            active.oopz.clone_from(&or.published_game_process);
        }
    }
}
