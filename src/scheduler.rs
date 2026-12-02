use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakKind {
    Short,
    Long,
}

impl BreakKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Short => "Eye break",
            Self::Long => "Long break",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScheduleSettings {
    pub short_interval: Duration,
    pub short_duration: Duration,
    pub long_interval: Duration,
    pub long_duration: Duration,
    pub short_postpone_duration: Duration,
    pub long_postpone_duration: Duration,
    pub allow_skip_short: bool,
    pub allow_postpone_short: bool,
    pub allow_skip_long: bool,
    pub allow_postpone_long: bool,
}

impl Default for ScheduleSettings {
    fn default() -> Self {
        Self {
            short_interval: Duration::from_secs(20 * 60),
            short_duration: Duration::from_secs(20),
            long_interval: Duration::from_secs(60 * 60),
            long_duration: Duration::from_secs(5 * 60),
            short_postpone_duration: Duration::from_secs(5 * 60),
            long_postpone_duration: Duration::from_secs(5 * 60),
            allow_skip_short: false,
            allow_postpone_short: false,
            allow_skip_long: true,
            allow_postpone_long: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SessionStats {
    pub completed: u32,
    pub skipped: u32,
    pub break_seconds: u64,
}

#[derive(Clone, Debug)]
pub struct ActiveBreak {
    pub kind: BreakKind,
    pub started_at: Instant,
    pub ends_at: Instant,
    pub duration: Duration,
    pub message: String,
    pub manually_started: bool,
}

#[derive(Clone, Debug)]
pub enum SchedulerEvent {
    Started(BreakKind),
    Completed(BreakKind),
}

pub struct Scheduler {
    settings: ScheduleSettings,
    running: bool,
    paused: bool,
    paused_at: Option<Instant>,
    next_short: Option<Instant>,
    next_long: Option<Instant>,
    active: Option<ActiveBreak>,
    postponed: Option<(BreakKind, Instant, String)>,
    stats: SessionStats,
}

impl Scheduler {
    pub fn new(settings: ScheduleSettings) -> Self {
        Self {
            settings,
            running: false,
            paused: false,
            paused_at: None,
            next_short: None,
            next_long: None,
            active: None,
            postponed: None,
            stats: SessionStats::default(),
        }
    }

    pub fn settings(&self) -> &ScheduleSettings {
        &self.settings
    }

    pub fn update_settings(&mut self, settings: ScheduleSettings, now: Instant) {
        self.settings = settings;
        if self.running {
            // Applying new intervals starts a fresh work interval for both break types.
            // An active break keeps its current end time; the new intervals apply afterward.
            self.next_short = Some(now + self.settings.short_interval);
            self.next_long = Some(now + self.settings.long_interval);
            if self.paused {
                // The new deadlines are measured from the moment settings were applied.
                self.paused_at = Some(now);
            }
        }
    }

    pub fn start(&mut self, now: Instant) {
        self.running = true;
        self.paused = false;
        self.paused_at = None;
        self.active = None;
        self.postponed = None;
        self.next_short = Some(now + self.settings.short_interval);
        self.next_long = Some(now + self.settings.long_interval);
    }

    pub fn stop(&mut self) {
        self.running = false;
        self.paused = false;
        self.paused_at = None;
        self.active = None;
        self.postponed = None;
        self.next_short = None;
        self.next_long = None;
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn active_break(&self) -> Option<&ActiveBreak> {
        self.active.as_ref()
    }

    pub fn active_remaining(&self, now: Instant) -> Option<Duration> {
        let reference_time = if self.paused {
            self.paused_at.unwrap_or(now)
        } else {
            now
        };
        self.active
            .as_ref()
            .map(|active| active.ends_at.saturating_duration_since(reference_time))
    }

    pub fn stats(&self) -> &SessionStats {
        &self.stats
    }

    pub fn pause(&mut self, now: Instant) {
        if self.running && !self.paused {
            self.paused = true;
            self.paused_at = Some(now);
        }
    }

    pub fn resume(&mut self, now: Instant) {
        if !self.paused {
            return;
        }
        if let Some(paused_at) = self.paused_at.take() {
            let shift = now.saturating_duration_since(paused_at);
            self.next_short = self.next_short.map(|due| due + shift);
            self.next_long = self.next_long.map(|due| due + shift);
            self.postponed = self
                .postponed
                .take()
                .map(|(kind, due, message)| (kind, due + shift, message));
            if let Some(active) = self.active.as_mut() {
                active.ends_at += shift;
            }
        }
        self.paused = false;
    }

    pub fn trigger_now(
        &mut self,
        kind: BreakKind,
        message: String,
        now: Instant,
    ) -> Option<SchedulerEvent> {
        if !self.running || self.active.is_some() || self.paused {
            return None;
        }
        self.begin_break(kind, message, now, true);
        Some(SchedulerEvent::Started(kind))
    }

    pub fn tick(
        &mut self,
        now: Instant,
        short_message: String,
        long_message: String,
    ) -> Option<SchedulerEvent> {
        if !self.running || self.paused {
            return None;
        }

        if let Some(active) = self.active.as_ref() {
            if now >= active.ends_at {
                let kind = active.kind;
                let duration = active.duration;
                self.active = None;
                self.stats.completed = self.stats.completed.saturating_add(1);
                self.stats.break_seconds =
                    self.stats.break_seconds.saturating_add(duration.as_secs());
                // Short breaks restart the short work interval after the break. A long break
                // resets both work clocks so the coincident short reminder is not replayed.
                self.next_short = Some(now + self.settings.short_interval);
                if kind == BreakKind::Long {
                    self.next_long = Some(now + self.settings.long_interval);
                }
                return Some(SchedulerEvent::Completed(kind));
            }
            return None;
        }

        if let Some((kind, due, message)) = self.postponed.clone() {
            if now >= due {
                self.postponed = None;
                self.begin_break(kind, message, now, false);
                return Some(SchedulerEvent::Started(kind));
            }
            return None;
        }

        let short_due = self.next_short.is_some_and(|due| now >= due);
        let long_due = self.next_long.is_some_and(|due| now >= due);

        // A long break wins when both reminders are due in the same scheduler tick.
        if long_due {
            self.next_long = self.next_long.map(|due| due + self.settings.long_interval);
            if short_due {
                self.next_short = self
                    .next_short
                    .map(|due| due + self.settings.short_interval);
            }
            self.begin_break(BreakKind::Long, long_message, now, false);
            return Some(SchedulerEvent::Started(BreakKind::Long));
        }

        if short_due {
            self.next_short = self
                .next_short
                .map(|due| due + self.settings.short_interval);
            self.begin_break(BreakKind::Short, short_message, now, false);
            return Some(SchedulerEvent::Started(BreakKind::Short));
        }

        None
    }

    pub fn skip_current(&mut self) {
        if self.active.take().is_some() {
            self.stats.skipped = self.stats.skipped.saturating_add(1);
        }
    }

    pub fn postpone_current(&mut self, now: Instant) {
        if let Some(active) = self.active.take() {
            let delay = match active.kind {
                BreakKind::Short => self.settings.short_postpone_duration,
                BreakKind::Long => self.settings.long_postpone_duration,
            };
            self.postponed = Some((active.kind, now + delay, active.message));
        }
    }

    pub fn next_break_in(&self, now: Instant) -> Option<Duration> {
        if !self.running {
            return None;
        }
        if self.paused {
            return None;
        }
        if let Some(active) = self.active.as_ref() {
            return Some(active.ends_at.saturating_duration_since(now));
        }
        if let Some((_, due, _)) = self.postponed.as_ref() {
            return Some(due.saturating_duration_since(now));
        }
        [self.next_short, self.next_long]
            .into_iter()
            .flatten()
            .map(|due| due.saturating_duration_since(now))
            .min()
    }

    pub fn next_break_kind(&self, now: Instant) -> Option<BreakKind> {
        if let Some(active) = self.active.as_ref() {
            return Some(active.kind);
        }
        if let Some((kind, _, _)) = self.postponed.as_ref() {
            return Some(*kind);
        }
        let short = self.next_short?;
        let long = self.next_long?;
        if long <= short || now >= long {
            Some(BreakKind::Long)
        } else {
            Some(BreakKind::Short)
        }
    }

    fn begin_break(
        &mut self,
        kind: BreakKind,
        message: String,
        now: Instant,
        manually_started: bool,
    ) {
        let duration = match kind {
            BreakKind::Short => self.settings.short_duration,
            BreakKind::Long => self.settings.long_duration,
        };
        self.active = Some(ActiveBreak {
            kind,
            started_at: now,
            ends_at: now + duration,
            duration,
            message,
            manually_started,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> ScheduleSettings {
        ScheduleSettings {
            short_interval: Duration::from_secs(20),
            short_duration: Duration::from_secs(2),
            long_interval: Duration::from_secs(40),
            long_duration: Duration::from_secs(5),
            short_postpone_duration: Duration::from_secs(10),
            long_postpone_duration: Duration::from_secs(10),
            allow_skip_short: false,
            allow_postpone_short: false,
            allow_skip_long: true,
            allow_postpone_long: true,
        }
    }

    #[test]
    fn long_break_replaces_short_when_both_are_due() {
        let now = Instant::now();
        let mut scheduler = Scheduler::new(settings());
        scheduler.start(now);
        // Advance test time by restarting at a known point where both are due.
        scheduler.next_short = Some(now);
        scheduler.next_long = Some(now);
        let event = scheduler.tick(now, "Blink".into(), "Drink".into());
        assert!(matches!(
            event,
            Some(SchedulerEvent::Started(BreakKind::Long))
        ));
    }

    #[test]
    fn inactivity_pause_preserves_remaining_deadline() {
        let now = Instant::now();
        let mut scheduler = Scheduler::new(settings());
        scheduler.start(now);
        scheduler.pause(now + Duration::from_secs(5));
        scheduler.resume(now + Duration::from_secs(25));
        assert_eq!(
            scheduler.next_break_in(now + Duration::from_secs(25)),
            Some(Duration::from_secs(15))
        );
    }

    #[test]
    fn skip_is_counted_in_session_only() {
        let now = Instant::now();
        let mut scheduler = Scheduler::new(settings());
        scheduler.start(now);
        scheduler
            .trigger_now(BreakKind::Short, "Blink".into(), now)
            .unwrap();
        scheduler.skip_current();
        assert_eq!(scheduler.stats().skipped, 1);
    }

    #[test]
    fn manual_break_becomes_active_until_its_deadline() {
        let now = Instant::now();
        let mut scheduler = Scheduler::new(settings());
        scheduler.start(now);
        let event = scheduler.trigger_now(BreakKind::Short, "Blink".into(), now);
        assert!(matches!(
            event,
            Some(SchedulerEvent::Started(BreakKind::Short))
        ));
        assert_eq!(
            scheduler.active_break().map(|b| b.message.as_str()),
            Some("Blink")
        );
        assert!(
            scheduler
                .tick(now + Duration::from_secs(1), "Blink".into(), "Drink".into())
                .is_none()
        );
        assert!(matches!(
            scheduler.tick(now + Duration::from_secs(3), "Blink".into(), "Drink".into()),
            Some(SchedulerEvent::Completed(BreakKind::Short))
        ));
    }

    #[test]
    fn postponement_uses_the_active_break_type_duration() {
        let now = Instant::now();
        let mut configured = settings();
        configured.long_postpone_duration = Duration::from_secs(30);
        let mut scheduler = Scheduler::new(configured);
        scheduler.start(now);
        scheduler
            .trigger_now(BreakKind::Long, "Drink water".into(), now)
            .unwrap();
        scheduler.postpone_current(now);
        assert_eq!(scheduler.next_break_in(now), Some(Duration::from_secs(30)));
    }

    #[test]
    fn active_break_countdown_freezes_when_scheduler_is_paused() {
        let now = Instant::now();
        let mut scheduler = Scheduler::new(settings());
        scheduler.start(now);
        scheduler
            .trigger_now(BreakKind::Short, "Blink".into(), now)
            .unwrap();
        let pause_time = now + Duration::from_secs(1);
        scheduler.pause(pause_time);
        assert_eq!(
            scheduler.active_remaining(now + Duration::from_secs(10)),
            Some(Duration::from_secs(1))
        );
    }

    #[test]
    fn applying_settings_resets_both_future_deadlines() {
        let now = Instant::now();
        let mut scheduler = Scheduler::new(settings());
        scheduler.start(now);
        let later = now + Duration::from_secs(7);
        let mut changed = settings();
        changed.short_interval = Duration::from_secs(30);
        changed.long_interval = Duration::from_secs(90);
        scheduler.update_settings(changed, later);
        assert_eq!(
            scheduler.next_break_in(later),
            Some(Duration::from_secs(30))
        );
    }
}
