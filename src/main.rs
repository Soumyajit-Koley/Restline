#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod platform;
mod scheduler;

use scheduler::{BreakKind, ScheduleSettings, Scheduler, SchedulerEvent};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

slint::include_modules!();

const DEFAULT_PROMPTS: &[(&str, bool)] = &[
    ("Look at something 20 feet away and blink slowly.", true),
    ("Drink a sip of water and drop your shoulders.", true),
    ("Close your eyes gently and take three slow breaths.", true),
    ("Roll your neck slowly and unclench your jaw.", true),
    (
        "Stand up and stretch your wrists away from the keyboard.",
        false,
    ),
];
const MAX_PROMPTS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PromptEntry {
    text: String,
    enabled: bool,
}

enum AddPromptOutcome {
    Added(PromptItem),
    Reenabled(usize, PromptItem),
    AlreadyEnabled,
    Ignored,
}

fn config_file_path(filename: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("Restline").join(filename))
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
            Some(PathBuf::from(dir).join("restline").join(filename))
        } else {
            std::env::var_os("HOME").map(|home| {
                PathBuf::from(home)
                    .join(".config")
                    .join("restline")
                    .join(filename)
            })
        }
    }
}

fn default_messages_path() -> Option<PathBuf> {
    config_file_path("messages.tsv")
}

fn encode_schedule_settings(cfg: &ScheduleSettings) -> String {
    let short_mins = (cfg.short_interval.as_secs() / 60).clamp(1, 180);
    let short_secs = cfg.short_duration.as_secs().clamp(5, 300);
    let long_enabled = u8::from(cfg.long_break_enabled);
    let freq = cfg.long_break_frequency.clamp(1, 10);
    let long_mins = (cfg.long_duration.as_secs() / 60).clamp(1, 60);
    format!(
        "short_interval_mins={short_mins}\n\
         short_duration_secs={short_secs}\n\
         long_break_enabled={long_enabled}\n\
         long_break_frequency={freq}\n\
         long_duration_mins={long_mins}\n"
    )
}

fn decode_schedule_settings(content: &str) -> ScheduleSettings {
    let mut cfg = ScheduleSettings::default();
    let mut short_mins = (cfg.short_interval.as_secs() / 60).clamp(1, 180);
    let mut short_secs = cfg.short_duration.as_secs().clamp(5, 300);
    let mut long_enabled = cfg.long_break_enabled;
    let mut freq = cfg.long_break_frequency.clamp(1, 10);
    let mut long_mins = (cfg.long_duration.as_secs() / 60).clamp(1, 60);

    for line in content.lines() {
        if let Some((key, val)) = line.split_once('=') {
            let trimmed = val.trim();
            match key.trim() {
                "short_interval_mins" => {
                    if let Ok(v) = trimmed.parse::<u64>() {
                        short_mins = v.clamp(1, 180);
                    }
                }
                "short_duration_secs" => {
                    if let Ok(v) = trimmed.parse::<u64>() {
                        short_secs = v.clamp(5, 300);
                    }
                }
                "long_break_enabled" => {
                    long_enabled = trimmed != "0" && !trimmed.eq_ignore_ascii_case("false");
                }
                "long_break_frequency" => {
                    if let Ok(v) = trimmed.parse::<u32>() {
                        freq = v.clamp(1, 10);
                    }
                }
                "long_duration_mins" => {
                    if let Ok(v) = trimmed.parse::<u64>() {
                        long_mins = v.clamp(1, 60);
                    }
                }
                _ => {}
            }
        }
    }

    cfg.short_interval = Duration::from_secs(short_mins * 60);
    cfg.short_duration = Duration::from_secs(short_secs);
    cfg.long_break_enabled = long_enabled;
    cfg.long_break_frequency = freq;
    cfg.long_interval = Duration::from_secs(short_mins * 60 * u64::from(freq));
    cfg.long_duration = Duration::from_secs(long_mins * 60);
    cfg
}

fn load_schedule_settings_from(path: Option<&PathBuf>) -> ScheduleSettings {
    if let Some(file) = path {
        if let Ok(content) = fs::read_to_string(file) {
            return decode_schedule_settings(&content);
        }
    }
    ScheduleSettings::default()
}

fn save_schedule_settings_to(path: Option<&PathBuf>, cfg: &ScheduleSettings) {
    if let Some(file) = path {
        if let Some(parent) = file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(file, encode_schedule_settings(cfg));
    }
}

fn escape_prompt_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '\t' => escaped.push_str("\\t"),
            '\r' => escaped.push_str("\\r"),
            '\n' => escaped.push_str("\\n"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn unescape_prompt_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('n') => out.push('\n'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn encode_prompts(prompts: &[PromptEntry]) -> String {
    let mut out = String::new();
    for entry in prompts {
        let flag = if entry.enabled { '1' } else { '0' };
        out.push(flag);
        out.push('\t');
        out.push_str(&escape_prompt_text(&entry.text));
        out.push('\n');
    }
    out
}

fn decode_prompts(content: &str) -> Vec<PromptEntry> {
    let mut prompts = Vec::new();
    for line in content.lines() {
        if let Some((flag, raw_text)) = line.split_once('\t') {
            let enabled = flag != "0";
            let text = unescape_prompt_text(raw_text);
            let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !normalized.is_empty() && prompts.len() < MAX_PROMPTS {
                prompts.push(PromptEntry {
                    text: normalized,
                    enabled,
                });
            }
        }
    }
    prompts
}

#[derive(Clone)]
struct MessageLists {
    prompts: Vec<PromptEntry>,
    next_index: usize,
    storage_path: Option<PathBuf>,
}

impl Default for MessageLists {
    fn default() -> Self {
        Self::with_defaults(None)
    }
}

impl MessageLists {
    fn with_defaults(storage_path: Option<PathBuf>) -> Self {
        Self {
            prompts: DEFAULT_PROMPTS
                .iter()
                .map(|(text, enabled)| PromptEntry {
                    text: (*text).to_string(),
                    enabled: *enabled,
                })
                .collect(),
            next_index: 0,
            storage_path,
        }
    }

    fn load_default() -> Self {
        Self::load_from(default_messages_path())
    }

    fn load_from(storage_path: Option<PathBuf>) -> Self {
        if let Some(path) = &storage_path {
            if path.exists() {
                if let Ok(content) = fs::read_to_string(path) {
                    return Self {
                        prompts: decode_prompts(&content),
                        next_index: 0,
                        storage_path,
                    };
                }
            }
        }
        Self::with_defaults(storage_path)
    }

    fn save(&self) {
        if let Some(path) = &self.storage_path {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(path, encode_prompts(&self.prompts));
        }
    }

    fn enabled_count(&self) -> usize {
        self.prompts
            .iter()
            .filter(|entry| entry.enabled && !entry.text.trim().is_empty())
            .count()
    }

    fn clamp_cursor(&mut self) {
        let count = self.enabled_count();
        self.next_index = if count == 0 {
            0
        } else {
            self.next_index % count
        };
    }

    fn peek(&self, kind: BreakKind) -> String {
        let enabled: Vec<&str> = self
            .prompts
            .iter()
            .filter(|entry| entry.enabled && !entry.text.trim().is_empty())
            .map(|entry| entry.text.as_str())
            .collect();
        if enabled.is_empty() {
            return match kind {
                BreakKind::Short => "Look away from the screen.".to_string(),
                BreakKind::Long => "Take a moment away from the screen.".to_string(),
            };
        }
        enabled[self.next_index % enabled.len()].to_string()
    }

    fn advance(&mut self) {
        let count = self.enabled_count();
        if count == 0 {
            self.next_index = 0;
        } else {
            self.next_index = (self.next_index + 1) % count;
        }
    }

    fn next_prompt(&mut self, kind: BreakKind) -> String {
        let message = self.peek(kind);
        self.advance();
        message
    }

    fn summary(&self) -> String {
        let total = self.prompts.len();
        let enabled = self.prompts.iter().filter(|entry| entry.enabled).count();
        format!("ACTIVE LIBRARY ({} OF {} ENABLED)", enabled, total)
    }

    fn to_ui_items(&self) -> Vec<PromptItem> {
        self.prompts
            .iter()
            .map(|entry| PromptItem {
                text: entry.text.clone().into(),
                enabled: entry.enabled,
            })
            .collect()
    }

    fn add_prompt(&mut self, text: &str) -> AddPromptOutcome {
        let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.is_empty() {
            return AddPromptOutcome::Ignored;
        }
        if let Some((idx, existing)) = self
            .prompts
            .iter_mut()
            .enumerate()
            .find(|(_, entry)| entry.text.eq_ignore_ascii_case(&normalized))
        {
            if !existing.enabled {
                existing.enabled = true;
                let item = PromptItem {
                    text: existing.text.clone().into(),
                    enabled: true,
                };
                self.clamp_cursor();
                self.save();
                return AddPromptOutcome::Reenabled(idx, item);
            }
            return AddPromptOutcome::AlreadyEnabled;
        }
        if self.prompts.len() >= MAX_PROMPTS {
            return AddPromptOutcome::Ignored;
        }
        let entry = PromptEntry {
            text: normalized,
            enabled: true,
        };
        let item = PromptItem {
            text: entry.text.clone().into(),
            enabled: true,
        };
        self.prompts.insert(0, entry);
        self.next_index = 0;
        self.save();
        AddPromptOutcome::Added(item)
    }

    fn toggle_prompt(&mut self, index: usize) -> Option<PromptItem> {
        let item = {
            let entry = self.prompts.get_mut(index)?;
            entry.enabled = !entry.enabled;
            PromptItem {
                text: entry.text.clone().into(),
                enabled: entry.enabled,
            }
        };
        self.clamp_cursor();
        self.save();
        Some(item)
    }

    fn delete_prompt(&mut self, index: usize) -> bool {
        if index < self.prompts.len() {
            self.prompts.remove(index);
            self.clamp_cursor();
            self.save();
            true
        } else {
            false
        }
    }
}

fn format_clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn format_short_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}s", seconds)
    }
}

fn format_screen_time(total_seconds: u64) -> String {
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    if hours > 0 {
        format!("{}h {}m", hours, minutes)
    } else {
        format!("{}m", minutes)
    }
}

fn set_dashboard_snapshot(
    ui: &MainWindow,
    scheduler: &Scheduler,
    active_screen_seconds: u64,
    idle_enabled: bool,
) {
    let now = Instant::now();
    let cfg = scheduler.settings();
    let stats = scheduler.stats();

    ui.set_is_running(scheduler.is_running());
    ui.set_is_paused(scheduler.is_paused());
    ui.set_completed_count(stats.completed.to_string().into());
    ui.set_skipped_count(stats.skipped.to_string().into());
    ui.set_break_time(format_short_duration(Duration::from_secs(stats.break_seconds)).into());
    ui.set_rest_breakdown(
        format!(
            "{} micro · {} long",
            stats.short_completed, stats.long_completed
        )
        .into(),
    );

    let total_attempts = stats.completed + stats.skipped;
    let adherence = if total_attempts == 0 {
        100
    } else {
        ((stats.completed as u64 * 100) / total_attempts as u64).min(100)
    };
    ui.set_adherence_text(format!("{}% adherence", adherence).into());
    ui.set_active_screen_time(format_screen_time(active_screen_seconds).into());
    let idle_label = if idle_enabled {
        "Idle auto-reset on"
    } else {
        "Idle auto-reset off"
    };
    ui.set_idle_status_label(idle_label.into());

    let short_mins = (cfg.short_interval.as_secs() / 60).max(1);
    let short_secs = cfg.short_duration.as_secs().max(1);
    let long_mins = (cfg.long_duration.as_secs() / 60).max(1);
    let strict_label = if ui.get_strict_mode_enabled() {
        "Strict Mode enabled"
    } else {
        "Flexible Skip enabled"
    };
    let state_word = if scheduler.is_paused() {
        "paused"
    } else if scheduler.is_running() {
        "running"
    } else {
        "stopped"
    };
    ui.set_overview_subtitle(
        format!(
            "{}-{}-{} cadence {} · {}",
            short_mins, short_mins, short_secs, state_word, strict_label
        )
        .into(),
    );
    let long_step = if cfg.long_break_enabled {
        format!("Long ({}m)", long_mins)
    } else {
        "Long (Off)".to_string()
    };
    ui.set_long_step_label(long_step.into());

    let freq = cfg.long_break_frequency.clamp(1, 10);
    let cadence_text = if !cfg.long_break_enabled {
        "Long breaks disabled".to_string()
    } else if freq == 1 {
        "Long break every interval".to_string()
    } else {
        format!("Long break every {} interval", format_ordinal(freq))
    };
    ui.set_cadence_summary(cadence_text.into());

    let next_kind = scheduler.next_break_kind(now).unwrap_or(BreakKind::Short);
    let micro_in_cycle = scheduler.cycle_micros();
    let cycles_before_long = freq.saturating_sub(1);
    let cycle_step = if !cfg.long_break_enabled {
        (micro_in_cycle % 3) as i32
    } else if (scheduler.is_running() && next_kind == BreakKind::Long)
        || cycles_before_long == 0
        || micro_in_cycle >= cycles_before_long
    {
        cycles_before_long as i32
    } else {
        micro_in_cycle.min(cycles_before_long) as i32
    };
    ui.set_cycle_step(cycle_step);

    if scheduler.is_paused() {
        ui.set_status_text("PAUSED".into());
        ui.set_hero_eyebrow("SCHEDULER PAUSED".into());
        ui.set_countdown_text("PAUSED".into());
        ui.set_next_break_label("Timer paused · Resume when ready".into());
        ui.set_work_progress(0.0);
    } else if !scheduler.is_running() {
        ui.set_status_text("STOPPED".into());
        ui.set_hero_eyebrow("NEXT MICRO BREAK".into());
        ui.set_countdown_text("--:--".into());
        ui.set_next_break_label("Start the scheduler to begin".into());
        ui.set_work_progress(0.0);
    } else if let Some(active) = scheduler.active_break() {
        let remaining = scheduler
            .active_remaining(now)
            .unwrap_or_else(|| active.ends_at.saturating_duration_since(now));
        ui.set_status_text("ACTIVE BREAK".into());
        ui.set_hero_eyebrow(break_eyebrow(active.kind).into());
        ui.set_countdown_text(format_clock(remaining).into());
        ui.set_next_break_label(format!("{} in progress", active.kind.label()).into());
        ui.set_work_progress(1.0);
    } else if let Some(remaining) = scheduler.next_break_in(now) {
        let remaining_cycles = cycles_before_long.saturating_sub(micro_in_cycle);
        ui.set_status_text("RUNNING".into());
        ui.set_hero_eyebrow(match next_kind {
            BreakKind::Short => "NEXT MICRO BREAK".into(),
            BreakKind::Long => "NEXT LONG BREAK".into(),
        });
        ui.set_countdown_text(format_clock(remaining).into());
        let next_detail = if !cfg.long_break_enabled {
            format!("{}s break · Long breaks disabled", short_secs)
        } else if next_kind == BreakKind::Long {
            format!("{}m long break next", long_mins)
        } else {
            let unit = if remaining_cycles == 1 {
                "cycle"
            } else {
                "cycles"
            };
            format!(
                "{}s break · Long break after {} more {}",
                short_secs, remaining_cycles, unit
            )
        };
        ui.set_next_break_label(next_detail.into());
        ui.set_work_progress(scheduler.next_break_progress(now));
    }
}

fn break_eyebrow(kind: BreakKind) -> &'static str {
    match kind {
        BreakKind::Short => "REST YOUR EYES",
        BreakKind::Long => "LONG BREAK",
    }
}

fn format_ordinal(n: u32) -> String {
    let suffix = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{}{}", n, suffix)
}

fn format_break_footer(strict_mode: bool, allow_skip: bool) -> String {
    let mode = if !allow_skip {
        "Strict Mode Active · Skip Locked"
    } else if strict_mode {
        "Strict Mode Active"
    } else {
        "Flexible Skip Enabled"
    };
    #[cfg(windows)]
    {
        format!("{} · Local Time {}", mode, platform::local_time_label())
    }
    #[cfg(not(windows))]
    {
        mode.to_string()
    }
}

#[cfg(windows)]
const SMART_IDLE_RESET_SECS: u64 = 3 * 60;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PausePreset {
    None,
    FifteenMinutes,
    OneHour,
    Today,
}

impl PausePreset {
    fn as_i32(self) -> i32 {
        match self {
            Self::None => 0,
            Self::FifteenMinutes => 1,
            Self::OneHour => 2,
            Self::Today => 3,
        }
    }
}

const PREBREAK_WARNING_SECS: u64 = 15;

fn position_popover_bottom_right(popover: &TrayPopoverWindow) {
    #[cfg(windows)]
    if let Some((right, bottom)) = platform::primary_work_area_bottom_right() {
        let scale = popover.window().scale_factor();
        let w = (280.0 * scale).round() as i32;
        let h = (336.0 * scale).round() as i32;
        let margin = (12.0 * scale).round() as i32;
        popover.window().set_position(slint::PhysicalPosition::new(
            right - w - margin,
            bottom - h - margin,
        ));
    }
    #[cfg(not(windows))]
    let _ = popover;
}

fn show_tray_popover(
    popover: &TrayPopoverWindow,
    popover_open: &Rc<RefCell<bool>>,
    scheduler: &Scheduler,
    pause_preset: PausePreset,
) {
    apply_tray_popover(popover, scheduler, pause_preset);
    position_popover_bottom_right(popover);
    popover.set_is_shown(false);
    popover.show().ok();
    *popover_open.borrow_mut() = true;
    let weak = popover.as_weak();
    Timer::single_shot(Duration::from_millis(16), move || {
        if let Some(window) = weak.upgrade() {
            window.set_is_shown(true);
        }
    });
}

fn hide_tray_popover(popover: &TrayPopoverWindow, popover_open: &Rc<RefCell<bool>>) {
    if !*popover_open.borrow() {
        return;
    }
    popover.set_is_shown(false);
    *popover_open.borrow_mut() = false;
    let weak = popover.as_weak();
    let open_flag = popover_open.clone();
    Timer::single_shot(Duration::from_millis(180), move || {
        if !*open_flag.borrow() {
            if let Some(window) = weak.upgrade() {
                window.hide().ok();
            }
        }
    });
}

fn apply_tray_popover(
    popover: &TrayPopoverWindow,
    scheduler: &Scheduler,
    pause_preset: PausePreset,
) {
    let now = Instant::now();
    let cfg = scheduler.settings();
    let stats = scheduler.stats();
    let freq = cfg.long_break_frequency.max(1);
    let current_step = (stats.short_completed % freq) + 1;

    popover.set_is_running(scheduler.is_running());
    popover.set_is_paused(scheduler.is_paused());
    popover.set_active_pause_pill(if scheduler.is_paused() {
        pause_preset.as_i32()
    } else {
        0
    });
    popover.set_cycle_label(
        if cfg.long_break_enabled {
            format!("Cycle {}/{}", current_step, freq)
        } else {
            format!("Micro #{}", stats.short_completed + 1)
        }
        .into(),
    );

    if scheduler.is_paused() {
        popover.set_status_badge("PAUSED".into());
        popover.set_next_label("Scheduler paused".into());
        popover.set_countdown_text("PAUSED".into());
        popover.set_work_progress(0.0);
    } else if !scheduler.is_running() {
        popover.set_status_badge("STOPPED".into());
        popover.set_next_label("Scheduler stopped".into());
        popover.set_countdown_text("--:--".into());
        popover.set_work_progress(0.0);
    } else if let Some(active) = scheduler.active_break() {
        let remaining = scheduler
            .active_remaining(now)
            .unwrap_or_else(|| active.ends_at.saturating_duration_since(now));
        popover.set_status_badge("BREAK".into());
        popover.set_next_label(active.kind.label().into());
        popover.set_countdown_text(format_clock(remaining).into());
        popover.set_work_progress(1.0);
    } else if let Some(remaining) = scheduler.next_break_in(now) {
        let kind = scheduler.next_break_kind(now).unwrap_or(BreakKind::Short);
        popover.set_status_badge("ACTIVE".into());
        popover.set_next_label(
            match kind {
                BreakKind::Short => "Next micro break",
                BreakKind::Long => "Next long break",
            }
            .into(),
        );
        popover.set_countdown_text(format_clock(remaining).into());
        popover.set_work_progress(scheduler.next_break_progress(now));
    }
}

fn pause_today_duration() -> Duration {
    #[cfg(windows)]
    {
        Duration::from_secs(platform::seconds_until_midnight())
    }
    #[cfg(not(windows))]
    {
        Duration::from_secs(12 * 3600)
    }
}

fn position_nudge_bottom_right(nudge_window: &PreBreakNudgeWindow) {
    #[cfg(windows)]
    if let Some((right, bottom)) = platform::primary_work_area_bottom_right() {
        let scale = nudge_window.window().scale_factor();
        let w = (380.0 * scale).round() as i32;
        let h = (136.0 * scale).round() as i32;
        let margin = (16.0 * scale).round() as i32;
        nudge_window
            .window()
            .set_position(slint::PhysicalPosition::new(
                right - w - margin,
                bottom - h - margin,
            ));
    }
    #[cfg(not(windows))]
    let _ = nudge_window;
}

fn show_nudge_window(nudge_window: &PreBreakNudgeWindow, nudge_open: &Rc<RefCell<bool>>) {
    position_nudge_bottom_right(nudge_window);
    nudge_window.set_is_shown(false);
    nudge_window.show().ok();
    *nudge_open.borrow_mut() = true;
    let weak = nudge_window.as_weak();
    Timer::single_shot(Duration::from_millis(16), move || {
        if let Some(window) = weak.upgrade() {
            window.set_is_shown(true);
        }
    });
}

fn hide_nudge_window(nudge_window: &PreBreakNudgeWindow, nudge_open: &Rc<RefCell<bool>>) {
    if *nudge_open.borrow() {
        nudge_window.set_is_shown(false);
        nudge_window.hide().ok();
        *nudge_open.borrow_mut() = false;
    }
}

fn apply_nudge_window(
    nudge_window: &PreBreakNudgeWindow,
    kind: BreakKind,
    remaining: Duration,
    settings: &ScheduleSettings,
) {
    let secs = (remaining.as_millis().div_ceil(1000) as u64).clamp(1, PREBREAK_WARNING_SECS);
    let title = match kind {
        BreakKind::Short => format!("Eye break in {}s", secs),
        BreakKind::Long => format!("Long break in {}s", secs),
    };
    let subtitle = match kind {
        BreakKind::Short => format!(
            "{}s micro break · Wrap up your current line.",
            settings.short_duration.as_secs()
        ),
        BreakKind::Long => format!(
            "{}m long break · Wrap up your current task.",
            (settings.long_duration.as_secs() / 60).max(1)
        ),
    };
    let progress = (secs as f32 / PREBREAK_WARNING_SECS as f32).clamp(0.0, 1.0);
    nudge_window.set_title_text(title.into());
    nudge_window.set_countdown_text(format!("0:{:02}", secs).into());
    nudge_window.set_subtitle_text(subtitle.into());
    nudge_window.set_nudge_progress(progress);
}

fn reset_break_overlay_state(break_window: &BreakWindow) {
    break_window.set_progress(0.0);
    break_window.set_hold_progress(0.0);
    break_window.set_esc_held(false);
}

fn open_break_overlay(
    window: &BreakWindow,
    message: String,
    kind: BreakKind,
    duration: Duration,
    strict_mode: bool,
    allow_skip: bool,
    allow_postpone: bool,
) {
    reset_break_overlay_state(window);
    window.set_message(message.into());
    window.set_break_kind(break_eyebrow(kind).into());
    window.set_countdown(format_clock(duration).into());
    window.set_strict_mode(strict_mode);
    window.set_show_skip(allow_skip);
    window.set_show_postpone(allow_postpone);
    window.set_footer_status(format_break_footer(strict_mode, allow_skip).into());
    window.window().set_fullscreen(true);
    window.show().ok();
}

fn apply_break_window(
    break_window: &BreakWindow,
    scheduler: &Scheduler,
    strict_mode: bool,
    allow_skip: bool,
    allow_postpone: bool,
) {
    if let Some(active) = scheduler.active_break() {
        let now = Instant::now();
        let remaining = scheduler
            .active_remaining(now)
            .unwrap_or_else(|| active.ends_at.saturating_duration_since(now));
        let total_secs = active.duration.as_secs_f32().max(1.0);
        let remaining_secs = remaining.as_secs_f32().min(total_secs);
        let progress = ((total_secs - remaining_secs) / total_secs).clamp(0.0, 1.0);
        break_window.set_message(active.message.clone().into());
        break_window.set_countdown(format_clock(remaining).into());
        break_window.set_progress(progress);
        break_window.set_strict_mode(strict_mode);
        break_window.set_show_skip(allow_skip);
        break_window.set_show_postpone(allow_postpone);
        break_window.set_break_kind(break_eyebrow(active.kind).into());
        break_window.set_footer_status(format_break_footer(strict_mode, allow_skip).into());
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let instance = single_instance::SingleInstance::new("Restline.Windows11.Singleton")?;
    if !instance.is_single() {
        #[cfg(windows)]
        platform::focus_existing_window();
        return Ok(());
    }

    #[cfg(windows)]
    {
        use slint::winit_030::winit::platform::windows::{
            CornerPreference, WindowAttributesExtWindows,
        };
        slint::BackendSelector::new()
            .with_winit_window_attributes_hook(|attrs| {
                attrs
                    .with_transparent(false)
                    .with_corner_preference(CornerPreference::Round)
            })
            .select()?;
    }

    let ui = MainWindow::new()?;
    let tray = RestlineTray::new()?;
    let break_window = BreakWindow::new()?;
    let nudge_window = PreBreakNudgeWindow::new()?;
    let popover_window = TrayPopoverWindow::new()?;

    {
        use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
        let ui_weak = ui.as_weak();
        ui.window().on_winit_window_event(move |win, event| {
            if matches!(event, winit::event::WindowEvent::Resized(_))
                && let Some(ui) = ui_weak.upgrade()
                && let Some(is_max) = win.with_winit_window(|w| w.is_maximized())
            {
                ui.set_is_maximized(is_max);
                #[cfg(windows)]
                {
                    use winit::platform::windows::{CornerPreference, WindowExtWindows};
                    win.with_winit_window(|w| {
                        w.set_corner_preference(if is_max {
                            CornerPreference::DoNotRound
                        } else {
                            CornerPreference::Round
                        });
                    });
                }
            }
            EventResult::Propagate
        });
    }

    #[cfg(windows)]
    {
        use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
        use winit::platform::windows::{CornerPreference, WindowExtWindows};
        break_window.window().on_winit_window_event(|win, event| {
            if matches!(event, winit::event::WindowEvent::Resized(_)) {
                win.with_winit_window(|w| w.set_corner_preference(CornerPreference::DoNotRound));
            }
            EventResult::Propagate
        });
    }

    let schedule_path = config_file_path("schedule.tsv");
    let initial_settings = load_schedule_settings_from(schedule_path.as_ref());
    let settings = Rc::new(RefCell::new(initial_settings.clone()));
    let scheduler = Rc::new(RefCell::new(Scheduler::new(initial_settings.clone())));
    let messages = Rc::new(RefCell::new(MessageLists::load_default()));
    let strict_mode_enabled = Rc::new(RefCell::new(true));
    let idle_detection = Rc::new(RefCell::new(true));
    let last_idle_state = Rc::new(RefCell::new(false));
    let fullscreen_pause_enabled = Rc::new(RefCell::new(true));
    let last_fullscreen_paused = Rc::new(RefCell::new(false));
    let break_window_open = Rc::new(RefCell::new(false));
    let prebreak_nudge_enabled = Rc::new(RefCell::new(true));
    let nudge_window_open = Rc::new(RefCell::new(false));
    let popover_open = Rc::new(RefCell::new(false));
    let pause_preset = Rc::new(RefCell::new(PausePreset::None));
    let pause_until: Rc<RefCell<Option<Instant>>> = Rc::new(RefCell::new(None));
    let preview_break: Rc<RefCell<Option<(Instant, Duration, String)>>> =
        Rc::new(RefCell::new(None));
    let active_screen_seconds = Rc::new(RefCell::new(0_u64));

    let startup_registered = {
        #[cfg(windows)]
        {
            platform::is_windows_startup_enabled()
        }
        #[cfg(not(windows))]
        {
            false
        }
    };
    let start_minimized = std::env::args().any(|arg| arg == "--minimized");
    if start_minimized {
        scheduler.borrow_mut().start(Instant::now());
    }

    let prompt_model = Rc::new(VecModel::from(messages.borrow().to_ui_items()));
    ui.set_prompt_items(ModelRc::from(prompt_model.clone()));
    ui.set_prompts_summary(messages.borrow().summary().into());
    ui.set_micro_interval_mins(
        (initial_settings.short_interval.as_secs() / 60).clamp(1, 180) as i32,
    );
    ui.set_micro_duration_secs(initial_settings.short_duration.as_secs().clamp(5, 300) as i32);
    ui.set_long_breaks_enabled(initial_settings.long_break_enabled);
    ui.set_long_frequency_cycles(initial_settings.long_break_frequency.clamp(1, 10) as i32);
    ui.set_long_duration_mins((initial_settings.long_duration.as_secs() / 60).clamp(1, 60) as i32);
    ui.set_strict_mode_enabled(true);
    ui.set_prebreak_nudge_enabled(true);
    ui.set_idle_detection_enabled(true);
    ui.set_fullscreen_pause_enabled(true);
    ui.set_windows_startup_enabled(startup_registered);
    set_dashboard_snapshot(
        &ui,
        &scheduler.borrow(),
        *active_screen_seconds.borrow(),
        *idle_detection.borrow(),
    );

    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        ui.on_start_requested(move || {
            *pause_until.borrow_mut() = None;
            *pause_preset.borrow_mut() = PausePreset::None;
            scheduler.borrow_mut().start(Instant::now());
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let last_idle_state = last_idle_state.clone();
        let last_fullscreen_paused = last_fullscreen_paused.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        ui.on_pause_resume_requested(move || {
            let now = Instant::now();
            *pause_until.borrow_mut() = None;
            *pause_preset.borrow_mut() = PausePreset::None;
            *last_idle_state.borrow_mut() = false;
            *last_fullscreen_paused.borrow_mut() = false;
            let mut scheduler_mut = scheduler.borrow_mut();
            if scheduler_mut.is_paused() {
                scheduler_mut.resume(now);
            } else {
                scheduler_mut.pause(now);
            }
            drop(scheduler_mut);
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let last_idle_state = last_idle_state.clone();
        let last_fullscreen_paused = last_fullscreen_paused.clone();
        let nudge_window_open = nudge_window_open.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let nudge_weak = nudge_window.as_weak();
        let ui_weak = ui.as_weak();
        ui.on_pause_1h_requested(move || {
            let now = Instant::now();
            *pause_until.borrow_mut() = Some(now + Duration::from_secs(60 * 60));
            *pause_preset.borrow_mut() = PausePreset::OneHour;
            *last_idle_state.borrow_mut() = false;
            *last_fullscreen_paused.borrow_mut() = false;
            scheduler.borrow_mut().pause(now);
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        ui.on_delay_5m_requested(move || {
            scheduler
                .borrow_mut()
                .delay_next_by(Duration::from_secs(5 * 60), Instant::now());
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let preview_break = preview_break.clone();
        let break_window_open = break_window_open.clone();
        let nudge_window_open = nudge_window_open.clone();
        let last_idle_state = last_idle_state.clone();
        let last_fullscreen_paused = last_fullscreen_paused.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let break_weak = break_window.as_weak();
        let nudge_weak = nudge_window.as_weak();
        let ui_weak = ui.as_weak();
        ui.on_stop_requested(move || {
            *pause_until.borrow_mut() = None;
            *pause_preset.borrow_mut() = PausePreset::None;
            *preview_break.borrow_mut() = None;
            scheduler.borrow_mut().stop();
            *last_idle_state.borrow_mut() = false;
            *last_fullscreen_paused.borrow_mut() = false;
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            if let Some(window) = break_weak.upgrade() {
                reset_break_overlay_state(&window);
                window.hide().ok();
            }
            *break_window_open.borrow_mut() = false;
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let settings = settings.clone();
        let messages = messages.clone();
        let strict_mode_enabled = strict_mode_enabled.clone();
        let break_window_open = break_window_open.clone();
        let nudge_window_open = nudge_window_open.clone();
        let last_idle_state = last_idle_state.clone();
        let last_fullscreen_paused = last_fullscreen_paused.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let break_weak = break_window.as_weak();
        let nudge_weak = nudge_window.as_weak();
        ui.on_take_break_requested(move || {
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            let now = Instant::now();
            let kind = scheduler
                .borrow()
                .next_break_kind(now)
                .unwrap_or(BreakKind::Short);
            let message = messages.borrow().peek(kind);
            if scheduler
                .borrow_mut()
                .trigger_upcoming_now(message, now)
                .is_some()
            {
                messages.borrow_mut().advance();
                if let (Some(active), Some(window)) =
                    (scheduler.borrow().active_break(), break_weak.upgrade())
                {
                    let (allow_skip, allow_postpone) = {
                        let cfg = settings.borrow();
                        match active.kind {
                            BreakKind::Short => (cfg.allow_skip_short, cfg.allow_postpone_short),
                            BreakKind::Long => (cfg.allow_skip_long, cfg.allow_postpone_long),
                        }
                    };
                    *break_window_open.borrow_mut() = true;
                    *last_idle_state.borrow_mut() = false;
                    *last_fullscreen_paused.borrow_mut() = false;
                    open_break_overlay(
                        &window,
                        active.message.clone(),
                        active.kind,
                        active.duration,
                        *strict_mode_enabled.borrow(),
                        allow_skip,
                        allow_postpone,
                    );
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let settings = settings.clone();
        let messages = messages.clone();
        let preview_break = preview_break.clone();
        let break_window_open = break_window_open.clone();
        let nudge_window_open = nudge_window_open.clone();
        let strict_mode_enabled = strict_mode_enabled.clone();
        let break_weak = break_window.as_weak();
        let nudge_weak = nudge_window.as_weak();
        ui.on_preview_overlay_requested(move || {
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            let now = Instant::now();
            let duration = settings.borrow().short_duration;
            let message = messages.borrow_mut().next_prompt(BreakKind::Short);
            *preview_break.borrow_mut() = Some((now + duration, duration, message.clone()));
            *break_window_open.borrow_mut() = true;
            if let Some(window) = break_weak.upgrade() {
                open_break_overlay(
                    &window,
                    message,
                    BreakKind::Short,
                    duration,
                    *strict_mode_enabled.borrow(),
                    true,
                    false,
                );
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_minimize_requested(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.window().set_minimized(true);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_maximize_requested(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let is_max = ui.window().is_maximized();
                ui.window().set_maximized(!is_max);
                ui.set_is_maximized(!is_max);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_drag_window(move |dx, dy| {
            if let Some(ui) = ui_weak.upgrade() {
                if !ui.window().is_maximized() {
                    let scale = ui.window().scale_factor();
                    let pos = ui.window().position();
                    ui.window().set_position(slint::PhysicalPosition::new(
                        pos.x + (dx * scale).round() as i32,
                        pos.y + (dy * scale).round() as i32,
                    ));
                }
            }
        });
    }
    {
        let settings = settings.clone();
        let scheduler = scheduler.clone();
        let schedule_path = schedule_path.clone();
        let nudge_window_open = nudge_window_open.clone();
        let popover_open = popover_open.clone();
        let pause_preset = pause_preset.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let nudge_weak = nudge_window.as_weak();
        let popover_weak = popover_window.as_weak();
        ui.on_schedule_changed(
            move |micro_interval_mins,
                  micro_duration_secs,
                  long_enabled,
                  long_frequency,
                  long_duration_mins| {
                let short_mins = (micro_interval_mins.max(1) as u64).clamp(1, 180);
                let short_secs = (micro_duration_secs.max(5) as u64).clamp(5, 300);
                let freq = (long_frequency.max(1) as u32).clamp(1, 10);
                let long_mins = (long_duration_mins.max(1) as u64).clamp(1, 60);

                let mut new_settings = settings.borrow().clone();
                new_settings.short_interval = Duration::from_secs(short_mins * 60);
                new_settings.short_duration = Duration::from_secs(short_secs);
                new_settings.long_break_enabled = long_enabled;
                new_settings.long_break_frequency = freq;
                new_settings.long_interval = Duration::from_secs(short_mins * 60 * u64::from(freq));
                new_settings.long_duration = Duration::from_secs(long_mins * 60);
                *settings.borrow_mut() = new_settings.clone();
                save_schedule_settings_to(schedule_path.as_ref(), &new_settings);

                let now = Instant::now();
                scheduler.borrow_mut().update_settings(new_settings, now);
                if let Some(nudge) = nudge_weak.upgrade() {
                    hide_nudge_window(&nudge, &nudge_window_open);
                }
                if *popover_open.borrow() {
                    if let Some(popover) = popover_weak.upgrade() {
                        apply_tray_popover(&popover, &scheduler.borrow(), *pause_preset.borrow());
                    }
                }
                if let Some(ui) = ui_weak.upgrade() {
                    set_dashboard_snapshot(
                        &ui,
                        &scheduler.borrow(),
                        *active_screen_seconds.borrow(),
                        *idle_detection.borrow(),
                    );
                }
            },
        );
    }
    {
        let messages = messages.clone();
        let prompt_model = prompt_model.clone();
        let ui_weak = ui.as_weak();
        ui.on_add_prompt(move |text| {
            let mut msgs = messages.borrow_mut();
            match msgs.add_prompt(text.as_str()) {
                AddPromptOutcome::Added(item) => {
                    prompt_model.insert(0, item);
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_new_prompt_text("".into());
                        ui.set_prompts_summary(msgs.summary().into());
                    }
                }
                AddPromptOutcome::Reenabled(idx, item) => {
                    prompt_model.set_row_data(idx, item);
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_new_prompt_text("".into());
                        ui.set_prompts_summary(msgs.summary().into());
                    }
                }
                AddPromptOutcome::AlreadyEnabled => {
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_new_prompt_text("".into());
                    }
                }
                AddPromptOutcome::Ignored => {}
            }
        });
    }
    {
        let messages = messages.clone();
        let prompt_model = prompt_model.clone();
        let ui_weak = ui.as_weak();
        ui.on_toggle_prompt(move |index| {
            if index < 0 {
                return;
            }
            let idx = index as usize;
            let mut msgs = messages.borrow_mut();
            if let Some(updated) = msgs.toggle_prompt(idx) {
                prompt_model.set_row_data(idx, updated);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_prompts_summary(msgs.summary().into());
                }
            }
        });
    }
    {
        let messages = messages.clone();
        let prompt_model = prompt_model.clone();
        let ui_weak = ui.as_weak();
        ui.on_delete_prompt(move |index| {
            if index < 0 {
                return;
            }
            let idx = index as usize;
            let mut msgs = messages.borrow_mut();
            if msgs.delete_prompt(idx) {
                prompt_model.remove(idx);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_prompts_summary(msgs.summary().into());
                }
            }
        });
    }
    {
        let strict_mode_enabled = strict_mode_enabled.clone();
        let scheduler = scheduler.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let break_weak = break_window.as_weak();
        let ui_weak = ui.as_weak();
        ui.on_strict_mode_toggled(move |enabled| {
            *strict_mode_enabled.borrow_mut() = enabled;
            if let Some(window) = break_weak.upgrade() {
                window.set_strict_mode(enabled);
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let idle_enabled = idle_detection.clone();
        let last_idle = last_idle_state.clone();
        let last_fullscreen = last_fullscreen_paused.clone();
        let scheduler = scheduler.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let ui_weak = ui.as_weak();
        ui.on_idle_reset_toggled(move |enabled| {
            *idle_enabled.borrow_mut() = enabled;
            if !enabled && *last_idle.borrow() {
                *last_idle.borrow_mut() = false;
                if !*last_fullscreen.borrow() {
                    scheduler.borrow_mut().resume(Instant::now());
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    enabled,
                );
            }
        });
    }
    {
        let fullscreen_enabled = fullscreen_pause_enabled.clone();
        let last_fullscreen = last_fullscreen_paused.clone();
        let last_idle = last_idle_state.clone();
        let scheduler = scheduler.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        ui.on_fullscreen_pause_toggled(move |enabled| {
            *fullscreen_enabled.borrow_mut() = enabled;
            if !enabled && *last_fullscreen.borrow() {
                *last_fullscreen.borrow_mut() = false;
                if !*last_idle.borrow() {
                    scheduler.borrow_mut().resume(Instant::now());
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_windows_startup_toggled(move |enabled| {
            #[cfg(windows)]
            {
                let applied = platform::set_windows_startup_enabled(enabled);
                if !applied {
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_windows_startup_enabled(platform::is_windows_startup_enabled());
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = enabled;
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_windows_startup_enabled(false);
                }
            }
        });
    }
    // Close requests are intentionally intercepted: the user chooses whether to hide or exit.
    {
        let ui_weak = ui.as_weak();
        ui.window().on_close_requested(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_close_dialog_visible(true);
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_confirm_minimize(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_close_dialog_visible(false);
                ui.window().hide().ok();
            }
        });
    }
    ui.on_confirm_exit(|| {
        let _ = slint::quit_event_loop();
    });

    {
        let scheduler = scheduler.clone();
        let popover_open = popover_open.clone();
        let pause_preset = pause_preset.clone();
        let popover_weak = popover_window.as_weak();
        tray.on_open_popover(move || {
            if let Some(popover) = popover_weak.upgrade() {
                if *popover_open.borrow() {
                    hide_tray_popover(&popover, &popover_open);
                } else {
                    show_tray_popover(
                        &popover,
                        &popover_open,
                        &scheduler.borrow(),
                        *pause_preset.borrow(),
                    );
                }
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        tray.on_open_dashboard(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.show().ok();
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let last_idle_state = last_idle_state.clone();
        let last_fullscreen_paused = last_fullscreen_paused.clone();
        let break_window_open = break_window_open.clone();
        let break_weak = break_window.as_weak();
        tray.on_toggle_scheduler(move || {
            *pause_until.borrow_mut() = None;
            *pause_preset.borrow_mut() = PausePreset::None;
            *last_idle_state.borrow_mut() = false;
            *last_fullscreen_paused.borrow_mut() = false;
            let mut scheduler = scheduler.borrow_mut();
            if scheduler.is_running() {
                scheduler.stop();
                if let Some(window) = break_weak.upgrade() {
                    reset_break_overlay_state(&window);
                    window.hide().ok();
                }
                *break_window_open.borrow_mut() = false;
            } else {
                scheduler.start(Instant::now());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        tray.on_show_next_break(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_active_tab(0);
                ui.show().ok();
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let last_idle_state = last_idle_state.clone();
        let last_fullscreen_paused = last_fullscreen_paused.clone();
        let popover_open = popover_open.clone();
        let popover_weak = popover_window.as_weak();
        tray.on_toggle_pause(move || {
            let now = Instant::now();
            *pause_until.borrow_mut() = None;
            *pause_preset.borrow_mut() = PausePreset::None;
            *last_idle_state.borrow_mut() = false;
            *last_fullscreen_paused.borrow_mut() = false;
            let mut scheduler_mut = scheduler.borrow_mut();
            if !scheduler_mut.is_running() {
                scheduler_mut.start(now);
            } else if scheduler_mut.is_paused() {
                scheduler_mut.resume(now);
            } else {
                scheduler_mut.pause(now);
            }
            if *popover_open.borrow() {
                if let Some(popover) = popover_weak.upgrade() {
                    apply_tray_popover(&popover, &scheduler_mut, *pause_preset.borrow());
                }
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let messages = messages.clone();
        tray.on_take_break(move || {
            let now = Instant::now();
            let kind = BreakKind::Short;
            let message = messages.borrow().peek(kind);
            let mut scheduler = scheduler.borrow_mut();
            if !scheduler.is_running() {
                scheduler.start(now);
            }
            if !scheduler.is_paused() && scheduler.trigger_now(kind, message, now).is_some() {
                messages.borrow_mut().advance();
            }
        });
    }
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    {
        let scheduler = scheduler.clone();
        let preview_break = preview_break.clone();
        let break_window_open = break_window_open.clone();
        let ui_weak = ui.as_weak();
        let break_weak = break_window.as_weak();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        break_window.on_skip_requested(move || {
            let was_preview = preview_break.borrow_mut().take().is_some();
            if !was_preview {
                scheduler.borrow_mut().skip_current();
            }
            if let Some(window) = break_weak.upgrade() {
                reset_break_overlay_state(&window);
                window.hide().ok();
            }
            *break_window_open.borrow_mut() = false;
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let preview_break = preview_break.clone();
        let break_window_open = break_window_open.clone();
        let break_weak = break_window.as_weak();
        break_window.on_postpone_requested(move || {
            if preview_break.borrow_mut().take().is_none() {
                scheduler.borrow_mut().postpone_current(Instant::now());
            }
            if let Some(window) = break_weak.upgrade() {
                reset_break_overlay_state(&window);
                window.hide().ok();
            }
            *break_window_open.borrow_mut() = false;
        });
    }
    {
        let prebreak_nudge_enabled = prebreak_nudge_enabled.clone();
        let nudge_window_open = nudge_window_open.clone();
        let nudge_weak = nudge_window.as_weak();
        ui.on_prebreak_nudge_toggled(move |enabled| {
            *prebreak_nudge_enabled.borrow_mut() = enabled;
            if !enabled {
                if let Some(nudge) = nudge_weak.upgrade() {
                    hide_nudge_window(&nudge, &nudge_window_open);
                }
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let settings = settings.clone();
        let messages = messages.clone();
        let strict_mode_enabled = strict_mode_enabled.clone();
        let break_window_open = break_window_open.clone();
        let nudge_window_open = nudge_window_open.clone();
        let last_idle_state = last_idle_state.clone();
        let last_fullscreen_paused = last_fullscreen_paused.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let break_weak = break_window.as_weak();
        let nudge_weak = nudge_window.as_weak();
        nudge_window.on_start_now_requested(move || {
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            let now = Instant::now();
            let next_kind = scheduler
                .borrow()
                .next_break_kind(now)
                .unwrap_or(BreakKind::Short);
            let message = messages.borrow().peek(next_kind);
            let started = scheduler
                .borrow_mut()
                .trigger_upcoming_now(message, now)
                .is_some();
            if started {
                messages.borrow_mut().advance();
                if let (Some(active), Some(window)) =
                    (scheduler.borrow().active_break(), break_weak.upgrade())
                {
                    let (allow_skip, allow_postpone) = {
                        let cfg = settings.borrow();
                        match active.kind {
                            BreakKind::Short => (cfg.allow_skip_short, cfg.allow_postpone_short),
                            BreakKind::Long => (cfg.allow_skip_long, cfg.allow_postpone_long),
                        }
                    };
                    *break_window_open.borrow_mut() = true;
                    *last_idle_state.borrow_mut() = false;
                    *last_fullscreen_paused.borrow_mut() = false;
                    open_break_overlay(
                        &window,
                        active.message.clone(),
                        active.kind,
                        active.duration,
                        *strict_mode_enabled.borrow(),
                        allow_skip,
                        allow_postpone,
                    );
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let nudge_window_open = nudge_window_open.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let nudge_weak = nudge_window.as_weak();
        nudge_window.on_delay_2m_requested(move || {
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            scheduler
                .borrow_mut()
                .delay_next_by(Duration::from_secs(2 * 60), Instant::now());
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let nudge_window_open = nudge_window_open.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let nudge_weak = nudge_window.as_weak();
        nudge_window.on_skip_nudge_requested(move || {
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            scheduler.borrow_mut().skip_upcoming(Instant::now());
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let nudge_window_open = nudge_window_open.clone();
        nudge_window.window().on_close_requested(move || {
            *nudge_window_open.borrow_mut() = false;
            slint::CloseRequestResponse::HideWindow
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let nudge_window_open = nudge_window_open.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let nudge_weak = nudge_window.as_weak();
        let popover_weak = popover_window.as_weak();
        popover_window.on_pause_15m_requested(move || {
            let now = Instant::now();
            let mut sched = scheduler.borrow_mut();
            if sched.is_paused() && *pause_preset.borrow() == PausePreset::FifteenMinutes {
                *pause_until.borrow_mut() = None;
                *pause_preset.borrow_mut() = PausePreset::None;
                sched.resume(now);
            } else {
                if !sched.is_running() {
                    sched.start(now);
                }
                *pause_until.borrow_mut() = Some(now + Duration::from_secs(15 * 60));
                *pause_preset.borrow_mut() = PausePreset::FifteenMinutes;
                sched.pause(now);
                if let Some(nudge) = nudge_weak.upgrade() {
                    hide_nudge_window(&nudge, &nudge_window_open);
                }
            }
            if let Some(popover) = popover_weak.upgrade() {
                apply_tray_popover(&popover, &sched, *pause_preset.borrow());
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &sched,
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let nudge_window_open = nudge_window_open.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let nudge_weak = nudge_window.as_weak();
        let popover_weak = popover_window.as_weak();
        popover_window.on_pause_1h_requested(move || {
            let now = Instant::now();
            let mut sched = scheduler.borrow_mut();
            if sched.is_paused() && *pause_preset.borrow() == PausePreset::OneHour {
                *pause_until.borrow_mut() = None;
                *pause_preset.borrow_mut() = PausePreset::None;
                sched.resume(now);
            } else {
                if !sched.is_running() {
                    sched.start(now);
                }
                *pause_until.borrow_mut() = Some(now + Duration::from_secs(60 * 60));
                *pause_preset.borrow_mut() = PausePreset::OneHour;
                sched.pause(now);
                if let Some(nudge) = nudge_weak.upgrade() {
                    hide_nudge_window(&nudge, &nudge_window_open);
                }
            }
            if let Some(popover) = popover_weak.upgrade() {
                apply_tray_popover(&popover, &sched, *pause_preset.borrow());
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &sched,
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let nudge_window_open = nudge_window_open.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let nudge_weak = nudge_window.as_weak();
        let popover_weak = popover_window.as_weak();
        popover_window.on_pause_today_requested(move || {
            let now = Instant::now();
            let mut sched = scheduler.borrow_mut();
            if sched.is_paused() && *pause_preset.borrow() == PausePreset::Today {
                *pause_until.borrow_mut() = None;
                *pause_preset.borrow_mut() = PausePreset::None;
                sched.resume(now);
            } else {
                if !sched.is_running() {
                    sched.start(now);
                }
                *pause_until.borrow_mut() = Some(now + pause_today_duration());
                *pause_preset.borrow_mut() = PausePreset::Today;
                sched.pause(now);
                if let Some(nudge) = nudge_weak.upgrade() {
                    hide_nudge_window(&nudge, &nudge_window_open);
                }
            }
            if let Some(popover) = popover_weak.upgrade() {
                apply_tray_popover(&popover, &sched, *pause_preset.borrow());
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &sched,
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let settings = settings.clone();
        let messages = messages.clone();
        let strict_mode_enabled = strict_mode_enabled.clone();
        let pause_until = pause_until.clone();
        let pause_preset = pause_preset.clone();
        let break_window_open = break_window_open.clone();
        let nudge_window_open = nudge_window_open.clone();
        let popover_open = popover_open.clone();
        let last_idle_state = last_idle_state.clone();
        let last_fullscreen_paused = last_fullscreen_paused.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let break_weak = break_window.as_weak();
        let nudge_weak = nudge_window.as_weak();
        let popover_weak = popover_window.as_weak();
        popover_window.on_take_break_requested(move || {
            let now = Instant::now();
            if let Some(popover) = popover_weak.upgrade() {
                hide_tray_popover(&popover, &popover_open);
            }
            if scheduler.borrow().is_paused() {
                *pause_until.borrow_mut() = None;
                *pause_preset.borrow_mut() = PausePreset::None;
                *last_idle_state.borrow_mut() = false;
                *last_fullscreen_paused.borrow_mut() = false;
                scheduler.borrow_mut().resume(now);
                if let Some(ui) = ui_weak.upgrade() {
                    set_dashboard_snapshot(
                        &ui,
                        &scheduler.borrow(),
                        *active_screen_seconds.borrow(),
                        *idle_detection.borrow(),
                    );
                }
                return;
            }
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            if !scheduler.borrow().is_running() {
                scheduler.borrow_mut().start(now);
            }
            let next_kind = scheduler
                .borrow()
                .next_break_kind(now)
                .unwrap_or(BreakKind::Short);
            let message = messages.borrow().peek(next_kind);
            if scheduler
                .borrow_mut()
                .trigger_upcoming_now(message, now)
                .is_some()
            {
                messages.borrow_mut().advance();
                if let (Some(active), Some(window)) =
                    (scheduler.borrow().active_break(), break_weak.upgrade())
                {
                    let (allow_skip, allow_postpone) = {
                        let cfg = settings.borrow();
                        match active.kind {
                            BreakKind::Short => (cfg.allow_skip_short, cfg.allow_postpone_short),
                            BreakKind::Long => (cfg.allow_skip_long, cfg.allow_postpone_long),
                        }
                    };
                    *break_window_open.borrow_mut() = true;
                    *last_idle_state.borrow_mut() = false;
                    *last_fullscreen_paused.borrow_mut() = false;
                    open_break_overlay(
                        &window,
                        active.message.clone(),
                        active.kind,
                        active.duration,
                        *strict_mode_enabled.borrow(),
                        allow_skip,
                        allow_postpone,
                    );
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let pause_preset = pause_preset.clone();
        let nudge_window_open = nudge_window_open.clone();
        let active_screen_seconds = active_screen_seconds.clone();
        let idle_detection = idle_detection.clone();
        let ui_weak = ui.as_weak();
        let nudge_weak = nudge_window.as_weak();
        let popover_weak = popover_window.as_weak();
        popover_window.on_postpone_5m_requested(move || {
            let now = Instant::now();
            scheduler
                .borrow_mut()
                .delay_next_by(Duration::from_secs(5 * 60), now);
            if let Some(nudge) = nudge_weak.upgrade() {
                hide_nudge_window(&nudge, &nudge_window_open);
            }
            if let Some(popover) = popover_weak.upgrade() {
                apply_tray_popover(&popover, &scheduler.borrow(), *pause_preset.borrow());
            }
            if let Some(ui) = ui_weak.upgrade() {
                set_dashboard_snapshot(
                    &ui,
                    &scheduler.borrow(),
                    *active_screen_seconds.borrow(),
                    *idle_detection.borrow(),
                );
            }
        });
    }
    {
        let popover_open = popover_open.clone();
        let ui_weak = ui.as_weak();
        let popover_weak = popover_window.as_weak();
        popover_window.on_open_restline_requested(move || {
            if let Some(popover) = popover_weak.upgrade() {
                hide_tray_popover(&popover, &popover_open);
            }
            if let Some(ui) = ui_weak.upgrade() {
                ui.show().ok();
            }
        });
    }
    {
        let popover_open = popover_open.clone();
        let popover_weak = popover_window.as_weak();
        popover_window.on_close_popover_requested(move || {
            if let Some(popover) = popover_weak.upgrade() {
                hide_tray_popover(&popover, &popover_open);
            }
        });
    }
    popover_window.on_quit_requested(|| {
        let _ = slint::quit_event_loop();
    });
    {
        let popover_open = popover_open.clone();
        popover_window.window().on_close_requested(move || {
            *popover_open.borrow_mut() = false;
            slint::CloseRequestResponse::HideWindow
        });
    }
    break_window.window().on_close_requested(|| {
        // The window-manager close command is not treated as an implicit skip.
        // Only explicitly enabled Skip/Postpone controls can dismiss a flexible break.
        slint::CloseRequestResponse::KeepWindowShown
    });

    // A one-second tick keeps the scheduler accurate without busy polling.
    let tick_scheduler = scheduler.clone();
    let tick_messages = messages.clone();
    let tick_break_window = break_window.as_weak();
    let tick_break_open = break_window_open.clone();
    let tick_settings = settings.clone();
    let tick_strict_mode = strict_mode_enabled.clone();
    let tick_ui = ui.as_weak();
    let tick_pause_until = pause_until.clone();
    let tick_preview = preview_break.clone();
    let tick_nudge_window = nudge_window.as_weak();
    let tick_nudge_open = nudge_window_open.clone();
    let tick_nudge_enabled = prebreak_nudge_enabled.clone();
    let tick_popover_window = popover_window.as_weak();
    let tick_popover_open = popover_open.clone();
    let tick_pause_preset = pause_preset.clone();
    let tick_screen_seconds = active_screen_seconds.clone();
    let tick_idle_enabled = idle_detection.clone();
    let tick_last_idle = last_idle_state.clone();
    #[cfg(windows)]
    let tick_fullscreen_enabled = fullscreen_pause_enabled.clone();
    let tick_last_fullscreen = last_fullscreen_paused.clone();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        let now = Instant::now();
        let mut scheduler = tick_scheduler.borrow_mut();

        if let Some(until) = *tick_pause_until.borrow() {
            if now >= until {
                *tick_pause_until.borrow_mut() = None;
                *tick_pause_preset.borrow_mut() = PausePreset::None;
                *tick_last_idle.borrow_mut() = false;
                *tick_last_fullscreen.borrow_mut() = false;
                if scheduler.is_paused() {
                    scheduler.resume(now);
                }
            }
        }

        // Smart Idle Reset pauses after 3 minutes of inactivity and starts a fresh cycle on return.
        #[cfg(windows)]
        if *tick_idle_enabled.borrow()
            && scheduler.is_running()
            && scheduler.active_break().is_none()
        {
            if let Some(idle) = platform::idle_seconds() {
                let should_pause = idle >= SMART_IDLE_RESET_SECS;
                let was_idle = *tick_last_idle.borrow();
                if should_pause && !was_idle && !scheduler.is_paused() {
                    // Do not claim ownership of a pause initiated manually by the user.
                    scheduler.pause(now);
                    *tick_last_idle.borrow_mut() = true;
                } else if !should_pause && was_idle {
                    *tick_last_idle.borrow_mut() = false;
                    if !*tick_last_fullscreen.borrow() {
                        scheduler.reset_work_cycle(now);
                    }
                }
            }
        }

        // Auto-pause while a non-Restline full-screen window covers the primary monitor.
        #[cfg(windows)]
        if *tick_fullscreen_enabled.borrow()
            && scheduler.is_running()
            && scheduler.active_break().is_none()
        {
            let fullscreen_active = platform::is_fullscreen_app_active();
            let was_fullscreen = *tick_last_fullscreen.borrow();
            if fullscreen_active && !was_fullscreen {
                if !scheduler.is_paused() {
                    scheduler.pause(now);
                    *tick_last_fullscreen.borrow_mut() = true;
                }
            } else if !fullscreen_active && was_fullscreen {
                *tick_last_fullscreen.borrow_mut() = false;
                if !*tick_last_idle.borrow() && scheduler.is_paused() {
                    scheduler.resume(now);
                }
            }
        }

        if scheduler.is_running() && !scheduler.is_paused() && scheduler.active_break().is_none() {
            let mut screen_secs = tick_screen_seconds.borrow_mut();
            *screen_secs = screen_secs.saturating_add(1);
        }

        let short_message = tick_messages.borrow().peek(BreakKind::Short);
        let long_message = tick_messages.borrow().peek(BreakKind::Long);
        let event = scheduler.tick(now, short_message, long_message);
        if matches!(event, Some(SchedulerEvent::Started)) {
            tick_messages.borrow_mut().advance();
        }
        let (allow_skip, allow_postpone) = match scheduler.active_break().map(|active| active.kind)
        {
            Some(BreakKind::Short) => {
                let settings = tick_settings.borrow();
                (settings.allow_skip_short, settings.allow_postpone_short)
            }
            Some(BreakKind::Long) => {
                let settings = tick_settings.borrow();
                (settings.allow_skip_long, settings.allow_postpone_long)
            }
            None => (false, false),
        };

        let break_completed = matches!(&event, Some(SchedulerEvent::Completed));
        // Check scheduler state rather than only the tick event: this also opens
        // manually requested breaks started from the dashboard or tray menu.
        if scheduler.active_break().is_some() {
            *tick_preview.borrow_mut() = None;
        }
        let strict_mode = *tick_strict_mode.borrow();
        if scheduler.active_break().is_some() && !*tick_break_open.borrow() {
            *tick_break_open.borrow_mut() = true;
            if let (Some(active), Some(window)) =
                (scheduler.active_break(), tick_break_window.upgrade())
            {
                *tick_last_idle.borrow_mut() = false;
                *tick_last_fullscreen.borrow_mut() = false;
                open_break_overlay(
                    &window,
                    active.message.clone(),
                    active.kind,
                    active.duration,
                    strict_mode,
                    allow_skip,
                    allow_postpone,
                );
            }
        }
        if scheduler.active_break().is_some() {
            if let Some(window) = tick_break_window.upgrade() {
                apply_break_window(&window, &scheduler, strict_mode, allow_skip, allow_postpone);
            }
        } else if let Some((ends_at, total_duration, message)) = tick_preview.borrow().clone() {
            if now >= ends_at {
                *tick_preview.borrow_mut() = None;
                if let Some(window) = tick_break_window.upgrade() {
                    reset_break_overlay_state(&window);
                    window.hide().ok();
                }
                *tick_break_open.borrow_mut() = false;
            } else if let Some(window) = tick_break_window.upgrade() {
                let remaining = ends_at.saturating_duration_since(now);
                let total_secs = total_duration.as_secs_f32().max(1.0);
                let remaining_secs = remaining.as_secs_f32().min(total_secs);
                let progress = ((total_secs - remaining_secs) / total_secs).clamp(0.0, 1.0);
                window.set_message(message.into());
                window.set_countdown(format_clock(remaining).into());
                window.set_progress(progress);
            }
        }
        if break_completed {
            if *tick_break_open.borrow() {
                if let Some(window) = tick_break_window.upgrade() {
                    reset_break_overlay_state(&window);
                    window.hide().ok();
                }
                *tick_break_open.borrow_mut() = false;
            }
        }
        let show_nudge = *tick_nudge_enabled.borrow()
            && scheduler.is_running()
            && !scheduler.is_paused()
            && scheduler.active_break().is_none()
            && tick_preview.borrow().is_none();
        if show_nudge {
            if let Some(remaining) = scheduler.next_break_in(now) {
                let remaining_secs = remaining.as_millis().div_ceil(1000) as u64;
                if remaining > Duration::ZERO && remaining_secs <= PREBREAK_WARNING_SECS {
                    let kind = scheduler.next_break_kind(now).unwrap_or(BreakKind::Short);
                    if let Some(nudge) = tick_nudge_window.upgrade() {
                        apply_nudge_window(&nudge, kind, remaining, &tick_settings.borrow());
                        if !*tick_nudge_open.borrow() {
                            show_nudge_window(&nudge, &tick_nudge_open);
                        }
                    }
                } else if let Some(nudge) = tick_nudge_window.upgrade() {
                    hide_nudge_window(&nudge, &tick_nudge_open);
                }
            } else if let Some(nudge) = tick_nudge_window.upgrade() {
                hide_nudge_window(&nudge, &tick_nudge_open);
            }
        } else if let Some(nudge) = tick_nudge_window.upgrade() {
            hide_nudge_window(&nudge, &tick_nudge_open);
        }
        if let Some(ui) = tick_ui.upgrade() {
            set_dashboard_snapshot(
                &ui,
                &scheduler,
                *tick_screen_seconds.borrow(),
                *tick_idle_enabled.borrow(),
            );
        }
        if *tick_popover_open.borrow() {
            if let Some(popover) = tick_popover_window.upgrade() {
                apply_tray_popover(&popover, &scheduler, *tick_pause_preset.borrow());
            }
        }
    });

    let _tray_keepalive = tray;
    if !start_minimized {
        ui.show()?;
    }
    _tray_keepalive.show()?;
    slint::run_event_loop()?;
    timer.stop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_messages_path(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("restline_{name}_{nanos}.tsv"))
    }

    #[test]
    fn add_toggle_delete_and_rotate_custom_messages() {
        let path = temp_messages_path("library");
        let mut lists = MessageLists::load_from(Some(path.clone()));
        assert_eq!(lists.prompts.len(), DEFAULT_PROMPTS.len());

        // Add custom prompt -> inserted at front, enabled, and chosen first.
        match lists.add_prompt("  Stretch\tyour   arms\n") {
            AddPromptOutcome::Added(item) => {
                assert_eq!(item.text.as_str(), "Stretch your arms");
                assert!(item.enabled);
            }
            _ => panic!("expected Added outcome"),
        }
        assert_eq!(lists.prompts[0].text, "Stretch your arms");
        assert_eq!(lists.peek(BreakKind::Short), "Stretch your arms");

        // Duplicate while already enabled does not add a second copy.
        assert!(matches!(
            lists.add_prompt("stretch your arms"),
            AddPromptOutcome::AlreadyEnabled
        ));
        assert_eq!(lists.prompts.len(), DEFAULT_PROMPTS.len() + 1);

        // Toggle custom prompt off -> duplicate re-enables it cleanly.
        let toggled = lists.toggle_prompt(0).expect("row 0 exists");
        assert!(!toggled.enabled);
        assert!(matches!(
            lists.add_prompt("Stretch your arms"),
            AddPromptOutcome::Reenabled(0, _)
        ));

        // Round-robin rotation walks through every enabled prompt in order.
        let expected: Vec<String> = lists
            .prompts
            .iter()
            .filter(|entry| entry.enabled)
            .map(|entry| entry.text.clone())
            .collect();
        let rotated: Vec<String> = (0..expected.len())
            .map(|_| lists.next_prompt(BreakKind::Short))
            .collect();
        assert_eq!(rotated, expected);
        assert_eq!(lists.peek(BreakKind::Short), expected[0]);

        // Reloading from disk preserves custom additions and edits.
        let reloaded = MessageLists::load_from(Some(path.clone()));
        assert_eq!(reloaded.prompts, lists.prompts);

        // Deleting every prompt persists an empty list and falls back gracefully.
        for _ in 0..lists.prompts.len() {
            assert!(lists.delete_prompt(0));
        }
        assert_eq!(lists.summary(), "ACTIVE LIBRARY (0 OF 0 ENABLED)");
        assert_eq!(lists.peek(BreakKind::Short), "Look away from the screen.");
        assert_eq!(
            lists.peek(BreakKind::Long),
            "Take a moment away from the screen."
        );
        let reloaded_empty = MessageLists::load_from(Some(path.clone()));
        assert!(reloaded_empty.prompts.is_empty());

        let _ = fs::remove_file(path);
    }

    #[test]
    fn schedule_settings_round_trip_on_disk() {
        let path = temp_messages_path("schedule");
        let mut custom = ScheduleSettings::default();
        custom.short_interval = Duration::from_secs(45 * 60);
        custom.short_duration = Duration::from_secs(30);
        custom.long_break_enabled = true;
        custom.long_break_frequency = 2;
        custom.long_interval = Duration::from_secs(90 * 60);
        custom.long_duration = Duration::from_secs(10 * 60);

        save_schedule_settings_to(Some(&path), &custom);
        let loaded = load_schedule_settings_from(Some(&path));
        assert_eq!(loaded.short_interval, Duration::from_secs(45 * 60));
        assert_eq!(loaded.short_duration, Duration::from_secs(30));
        assert!(loaded.long_break_enabled);
        assert_eq!(loaded.long_break_frequency, 2);
        assert_eq!(loaded.long_interval, Duration::from_secs(90 * 60));
        assert_eq!(loaded.long_duration, Duration::from_secs(10 * 60));

        let _ = fs::remove_file(path);
    }
}
