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
    pub long_break_enabled: bool,
    pub long_break_frequency: u32,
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
            long_break_enabled: true,
            long_break_frequency: 4,
            long_interval: Duration::from_secs(4 * 20 * 60),
            long_duration: Duration::from_secs(5 * 60),
            short_postpone_duration: Duration::from_secs(5 * 60),
            long_postpone_duration: Duration::from_secs(5 * 60),
            allow_skip_short: true,
            allow_postpone_short: false,
            allow_skip_long: true,
            allow_postpone_long: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SessionStats {
    pub completed: u32,
    pub short_completed: u32,
    pub long_completed: u32,
    pub skipped: u32,
    pub break_seconds: u64,
}

#[derive(Clone, Debug)]
pub struct ActiveBreak {
    pub kind: BreakKind,
    pub ends_at: Instant,
    pub duration: Duration,
    pub message: String,
}

#[derive(Clone, Debug)]
pub enum SchedulerEvent {
    Started,
    Completed,
}

pub struct Scheduler {
    settings: ScheduleSettings,
    running: bool,
    paused: bool,
    paused_at: Option<Instant>,
    next_short: Option<Instant>,
    next_long: Option<Instant>,
    cycle_micros: u32,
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
            cycle_micros: 0,
            active: None,
            postponed: None,
            stats: SessionStats::default(),
        }
    }

    pub fn cycle_micros(&self) -> u32 {
        self.cycle_micros
    }

    fn sync_long_deadline(&mut self) {
        if !self.settings.long_break_enabled {
            self.next_long = None;
            return;
        }
        let Some(short_due) = self.next_short else {
            self.next_long = None;
            return;
        };
        let cycles_before_long = self.settings.long_break_frequency.saturating_sub(1);
        if self.cycle_micros >= cycles_before_long {
            self.next_long = Some(short_due);
        } else {
            let remaining = cycles_before_long - self.cycle_micros;
            self.next_long = Some(short_due + self.settings.short_interval * remaining);
        }
    }

    pub fn update_settings(&mut self, settings: ScheduleSettings, now: Instant) {
        self.settings = settings;
        let max_before_long = self.settings.long_break_frequency.saturating_sub(1);
        if self.settings.long_break_enabled {
            self.cycle_micros = self.cycle_micros.min(max_before_long);
        }
        if self.running {
            // Applying new intervals starts a fresh work interval for both break types.
            // An active break keeps its current end time; the new intervals apply afterward.
            self.next_short = Some(now + self.settings.short_interval);
            self.sync_long_deadline();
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
        self.cycle_micros = 0;
        self.active = None;
        self.postponed = None;
        self.next_short = Some(now + self.settings.short_interval);
        self.sync_long_deadline();
    }

    pub fn stop(&mut self) {
        self.running = false;
        self.paused = false;
        self.paused_at = None;
        self.cycle_micros = 0;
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

    /// Resumes from an idle pause and resets the work interval from `now`.
    #[allow(dead_code)]
    pub fn reset_work_cycle(&mut self, now: Instant) {
        if !self.running {
            return;
        }
        self.paused = false;
        self.paused_at = None;
        self.cycle_micros = 0;
        self.postponed = None;
        self.next_short = Some(now + self.settings.short_interval);
        self.sync_long_deadline();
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
        self.begin_break(kind, message, now);
        Some(SchedulerEvent::Started)
    }

    pub fn trigger_upcoming_now(
        &mut self,
        message: String,
        now: Instant,
    ) -> Option<SchedulerEvent> {
        if !self.running || self.active.is_some() || self.paused {
            return None;
        }
        let kind = if let Some((postponed_kind, _, _)) = self.postponed.take() {
            postponed_kind
        } else {
            self.next_break_kind(now).unwrap_or(BreakKind::Short)
        };
        self.next_short = Some(now + self.settings.short_interval);
        self.sync_long_deadline();
        self.begin_break(kind, message, now);
        Some(SchedulerEvent::Started)
    }

    pub fn skip_upcoming(&mut self, now: Instant) {
        if !self.running || self.active.is_some() {
            return;
        }
        let kind = if let Some((postponed_kind, _, _)) = self.postponed.take() {
            postponed_kind
        } else {
            self.next_break_kind(now).unwrap_or(BreakKind::Short)
        };
        self.stats.skipped = self.stats.skipped.saturating_add(1);
        match kind {
            BreakKind::Short => {
                self.cycle_micros = self.cycle_micros.saturating_add(1);
            }
            BreakKind::Long => {
                self.cycle_micros = 0;
            }
        }
        self.next_short = Some(now + self.settings.short_interval);
        self.sync_long_deadline();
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
                match kind {
                    BreakKind::Short => {
                        self.stats.short_completed = self.stats.short_completed.saturating_add(1);
                        self.cycle_micros = self.cycle_micros.saturating_add(1);
                    }
                    BreakKind::Long => {
                        self.stats.long_completed = self.stats.long_completed.saturating_add(1);
                        self.cycle_micros = 0;
                    }
                }
                self.stats.break_seconds =
                    self.stats.break_seconds.saturating_add(duration.as_secs());
                // Short breaks restart the short work interval after the break. A long break
                // resets both work clocks so the coincident short reminder is not replayed.
                self.next_short = Some(now + self.settings.short_interval);
                self.sync_long_deadline();
                return Some(SchedulerEvent::Completed);
            }
            return None;
        }

        if let Some((kind, due, message)) = self.postponed.clone() {
            if now >= due {
                self.postponed = None;
                self.begin_break(kind, message, now);
                return Some(SchedulerEvent::Started);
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
            self.begin_break(BreakKind::Long, long_message, now);
            return Some(SchedulerEvent::Started);
        }

        if short_due {
            self.next_short = self
                .next_short
                .map(|due| due + self.settings.short_interval);
            self.begin_break(BreakKind::Short, short_message, now);
            return Some(SchedulerEvent::Started);
        }

        None
    }

    pub fn skip_current(&mut self) {
        if let Some(active) = self.active.take() {
            self.stats.skipped = self.stats.skipped.saturating_add(1);
            match active.kind {
                BreakKind::Short => {
                    self.cycle_micros = self.cycle_micros.saturating_add(1);
                }
                BreakKind::Long => {
                    self.cycle_micros = 0;
                }
            }
            self.sync_long_deadline();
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

    pub fn delay_next_by(&mut self, delay: Duration, now: Instant) {
        if !self.running || self.paused || self.active.is_some() {
            return;
        }
        if let Some((_, due, _)) = self.postponed.as_mut() {
            let base = if *due > now { *due } else { now };
            *due = base + delay;
            return;
        }
        if let Some(short_due) = self.next_short.as_mut() {
            let base = if *short_due > now { *short_due } else { now };
            *short_due = base + delay;
        }
        if let Some(long_due) = self.next_long.as_mut() {
            if let Some(short_due) = self.next_short {
                if *long_due < short_due {
                    let base = if *long_due > now { *long_due } else { now };
                    *long_due = base + delay;
                }
            }
        }
    }

    pub fn next_break_progress(&self, now: Instant) -> f32 {
        if !self.running || self.paused || self.active.is_some() {
            return 0.0;
        }
        let Some(remaining) = self.next_break_in(now) else {
            return 0.0;
        };
        let total = if let Some((kind, _, _)) = self.postponed.as_ref() {
            match kind {
                BreakKind::Short => self.settings.short_postpone_duration,
                BreakKind::Long => self.settings.long_postpone_duration,
            }
        } else {
            self.settings.short_interval
        };
        let total_secs = total.as_secs_f32().max(1.0);
        let remaining_secs = remaining.as_secs_f32().min(total_secs);
        ((total_secs - remaining_secs) / total_secs).clamp(0.0, 1.0)
    }

    pub fn settings(&self) -> &ScheduleSettings {
        &self.settings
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
        let Some(long) = self.next_long else {
            return Some(BreakKind::Short);
        };
        if long <= short || now >= long {
            Some(BreakKind::Long)
        } else {
            Some(BreakKind::Short)
        }
    }

    fn begin_break(&mut self, kind: BreakKind, message: String, now: Instant) {
        let duration = match kind {
            BreakKind::Short => self.settings.short_duration,
            BreakKind::Long => self.settings.long_duration,
        };
        self.active = Some(ActiveBreak {
            kind,
            ends_at: now + duration,
            duration,
            message,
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
            long_break_enabled: true,
            long_break_frequency: 2,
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
        assert!(matches!(event, Some(SchedulerEvent::Started)));
        assert_eq!(
            scheduler.active_break().map(|active| active.kind),
            Some(BreakKind::Long)
        );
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
        assert!(matches!(event, Some(SchedulerEvent::Started)));
        assert_eq!(
            scheduler.active_break().map(|active| active.kind),
            Some(BreakKind::Short)
        );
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
            Some(SchedulerEvent::Completed)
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

    #[test]
    fn cadence_cycles_reset_after_long_break() {
        let now = Instant::now();
        let mut scheduler = Scheduler::new(settings()); // frequency = 2 (1 short, 1 long)
        scheduler.start(now);
        assert_eq!(scheduler.cycle_micros(), 0);
        assert_eq!(scheduler.next_break_kind(now), Some(BreakKind::Short));

        // Short break fires and completes -> next scheduled break is Long without drift.
        assert!(matches!(
            scheduler.tick(now + Duration::from_secs(20), "A".into(), "B".into()),
            Some(SchedulerEvent::Started)
        ));
        assert!(matches!(
            scheduler.tick(now + Duration::from_secs(22), "A".into(), "B".into()),
            Some(SchedulerEvent::Completed)
        ));
        assert_eq!(scheduler.cycle_micros(), 1);
        assert_eq!(
            scheduler.next_break_kind(now + Duration::from_secs(22)),
            Some(BreakKind::Long)
        );
        assert_eq!(
            scheduler.next_break_in(now + Duration::from_secs(22)),
            Some(Duration::from_secs(20))
        );

        // Long break fires and completes -> cycle counter resets back to Micro 1.
        assert!(matches!(
            scheduler.tick(now + Duration::from_secs(42), "A".into(), "B".into()),
            Some(SchedulerEvent::Started)
        ));
        assert_eq!(
            scheduler.active_break().map(|b| b.kind),
            Some(BreakKind::Long)
        );
        assert!(matches!(
            scheduler.tick(now + Duration::from_secs(47), "A".into(), "B".into()),
            Some(SchedulerEvent::Completed)
        ));
        assert_eq!(scheduler.cycle_micros(), 0);
        assert_eq!(
            scheduler.next_break_kind(now + Duration::from_secs(47)),
            Some(BreakKind::Short)
        );
    }

    #[test]
    fn smart_idle_reset_restarts_work_cycle() {
        let now = Instant::now();
        let mut scheduler = Scheduler::new(settings());
        scheduler.start(now);
        scheduler.pause(now + Duration::from_secs(12));
        let resume_at = now + Duration::from_secs(200);
        scheduler.reset_work_cycle(resume_at);
        assert!(!scheduler.is_paused());
        assert_eq!(scheduler.cycle_micros(), 0);
        assert_eq!(
            scheduler.next_break_in(resume_at),
            Some(Duration::from_secs(20))
        );
    }
}
