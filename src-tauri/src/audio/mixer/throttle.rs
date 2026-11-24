use std::time::{Duration, Instant};

pub struct Throttle {
    interval: Duration,
    last: Option<Instant>,
    sent: Vec<String>,
}

impl Throttle {
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: None,
            sent: Vec::new(),
        }
    }

    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.sent.is_empty()
    }

    pub fn update(&mut self, now: Instant, current: Vec<String>) -> Option<Vec<String>> {
        if current == self.sent {
            return None;
        }
        if self
            .last
            .is_some_and(|l| now.duration_since(l) < self.interval)
        {
            return None;
        }
        self.last = Some(now);
        self.sent.clone_from(&current);
        Some(current)
    }
}
