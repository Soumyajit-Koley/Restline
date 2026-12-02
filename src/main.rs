#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod platform;
mod scheduler;

use scheduler::{BreakKind, ScheduleSettings, Scheduler, SchedulerEvent};
use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

slint::include_modules!();

const DEFAULT_SHORT_MESSAGES: &[&str] = &[
    "Look at an object at least 20 feet away.",
    "Blink slowly and relax your eyes.",
    "Let your eyes rest for a moment.",
];

const DEFAULT_LONG_MESSAGES: &[&str] = &[
    "Drink a glass of water.",
    "Stand up and stretch gently.",
    "Relax your shoulders and neck.",
    "Take a short walk away from the screen.",
];

#[derive(Clone)]
struct MessageLists {
    short: Vec<String>,
    long: Vec<String>,
}

impl Default for MessageLists {
    fn default() -> Self {
        Self {
            short: DEFAULT_SHORT_MESSAGES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            long: DEFAULT_LONG_MESSAGES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        }
    }
}

impl MessageLists {
    fn choose(&self, kind: BreakKind) -> String {
        let messages = match kind {
            BreakKind::Short => &self.short,
            BreakKind::Long => &self.long,
        };
        let enabled: Vec<&String> = messages
            .iter()
            .filter(|message| !message.trim().is_empty())
            .collect();
        if enabled.is_empty() {
            return match kind {
                BreakKind::Short => "Look away from the screen.".to_string(),
                BreakKind::Long => "Take a moment away from the screen.".to_string(),
            };
        }
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as usize;
        enabled[seed % enabled.len()].to_string()
    }

    fn replace_short(&mut self, text: &str) {
        self.short = parse_message_lines(text);
    }

    fn replace_long(&mut self, text: &str) {
        self.long = parse_message_lines(text);
    }
}

fn parse_message_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(100)
        .map(ToOwned::to_owned)
        .collect()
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

fn parse_positive_u64(value: &str, fallback: u64, max: u64) -> u64 {
    value
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && *n <= max)
        .unwrap_or(fallback)
}

fn set_dashboard_snapshot(ui: &MainWindow, scheduler: &Scheduler) {
    let now = Instant::now();
    ui.set_is_running(scheduler.is_running());
    ui.set_is_paused(scheduler.is_paused());
    ui.set_completed_count(scheduler.stats().completed.to_string().into());
    ui.set_skipped_count(scheduler.stats().skipped.to_string().into());
    ui.set_break_time(
        format_short_duration(Duration::from_secs(scheduler.stats().break_seconds)).into(),
    );
    if scheduler.is_paused() {
        ui.set_status_text("Paused".into());
        ui.set_countdown_text("PAUSED".into());
        ui.set_next_break_label("The schedule is paused".into());
    } else if !scheduler.is_running() {
        ui.set_status_text("Stopped".into());
        ui.set_countdown_text("--:--".into());
        ui.set_next_break_label("Start the scheduler to begin".into());
    } else if let Some(active) = scheduler.active_break() {
        let remaining = scheduler
            .active_remaining(now)
            .unwrap_or_else(|| active.ends_at.saturating_duration_since(now));
        ui.set_status_text("Break in progress".into());
        ui.set_countdown_text(format_clock(remaining).into());
        ui.set_next_break_label(active.kind.label().into());
    } else if let Some(remaining) = scheduler.next_break_in(now) {
        let kind = scheduler.next_break_kind(now).unwrap_or(BreakKind::Short);
        ui.set_status_text("Running".into());
        ui.set_countdown_text(format_clock(remaining).into());
        ui.set_next_break_label(format!("Next: {}", kind.label()).into());
    }
}

fn apply_break_window(
    break_window: &BreakWindow,
    scheduler: &Scheduler,
    allow_skip: bool,
    allow_postpone: bool,
) {
    if let Some(active) = scheduler.active_break() {
        let now = Instant::now();
        let remaining = scheduler
            .active_remaining(now)
            .unwrap_or_else(|| active.ends_at.saturating_duration_since(now));
        let ratio = if active.duration.is_zero() {
            0.0
        } else {
            (remaining.as_secs_f32() / active.duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        break_window.set_message(active.message.clone().into());
        break_window.set_countdown(format_clock(remaining).into());
        break_window.set_progress(1.0 - ratio);
        break_window.set_show_skip(allow_skip);
        break_window.set_show_postpone(allow_postpone);
        break_window.set_break_kind(active.kind.label().into());
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let instance = single_instance::SingleInstance::new("Restline.Windows11.Singleton")?;
    if !instance.is_single() {
        #[cfg(windows)]
        platform::focus_existing_window();
        return Ok(());
    }

    let ui = MainWindow::new()?;
    let tray = RestlineTray::new()?;
    let break_window = BreakWindow::new()?;

    let settings = Rc::new(RefCell::new(ScheduleSettings::default()));
    let scheduler = Rc::new(RefCell::new(Scheduler::new(settings.borrow().clone())));
    let messages = Rc::new(RefCell::new(MessageLists::default()));
    let idle_detection = Rc::new(RefCell::new(false));
    let idle_threshold_seconds = Rc::new(RefCell::new(5 * 60_u64));
    let last_idle_state = Rc::new(RefCell::new(false));
    let break_window_open = Rc::new(RefCell::new(false));

    ui.set_short_messages_text(messages.borrow().short.join("\n").into());
    ui.set_long_messages_text(messages.borrow().long.join("\n").into());
    ui.set_short_interval_input("20".into());
    ui.set_short_duration_input("20".into());
    ui.set_long_interval_input("60".into());
    ui.set_long_duration_input("5".into());
    ui.set_short_postpone_input("5".into());
    ui.set_long_postpone_input("5".into());
    ui.set_idle_threshold_input("5".into());

    {
        let scheduler = scheduler.clone();
        let ui_weak = ui.as_weak();
        ui.on_start_requested(move || {
            scheduler.borrow_mut().start(Instant::now());
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_status_text("Running".into());
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        ui.on_pause_resume_requested(move || {
            let now = Instant::now();
            let mut scheduler = scheduler.borrow_mut();
            if scheduler.is_paused() {
                scheduler.resume(now);
            } else {
                scheduler.pause(now);
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let break_window_open = break_window_open.clone();
        let last_idle_state = last_idle_state.clone();
        let break_weak = break_window.as_weak();
        ui.on_stop_requested(move || {
            scheduler.borrow_mut().stop();
            *last_idle_state.borrow_mut() = false;
            if let Some(window) = break_weak.upgrade() {
                window.hide().ok();
            }
            *break_window_open.borrow_mut() = false;
        });
    }
    {
        let scheduler = scheduler.clone();
        let messages = messages.clone();
        ui.on_take_break_requested(move || {
            let kind = BreakKind::Short;
            let message = messages.borrow().choose(kind);
            let _ = scheduler
                .borrow_mut()
                .trigger_now(kind, message, Instant::now());
        });
    }
    {
        let messages = messages.clone();
        ui.on_short_messages_edited(move |text| messages.borrow_mut().replace_short(text.as_str()));
    }
    {
        let messages = messages.clone();
        ui.on_long_messages_edited(move |text| messages.borrow_mut().replace_long(text.as_str()));
    }
    {
        let settings = settings.clone();
        let scheduler = scheduler.clone();
        let idle_threshold = idle_threshold_seconds.clone();
        let idle_enabled = idle_detection.clone();
        let last_idle = last_idle_state.clone();
        let ui_weak = ui.as_weak();
        ui.on_apply_settings(
            move |short_interval,
                  short_duration,
                  long_interval,
                  long_duration,
                  short_postpone,
                  long_postpone,
                  idle_enabled_value,
                  idle_minutes,
                  allow_skip_short,
                  allow_postpone_short,
                  allow_skip_long,
                  allow_postpone_long| {
                let mut new_settings = settings.borrow().clone();
                new_settings.short_interval = Duration::from_secs(
                    parse_positive_u64(short_interval.as_str(), 20, 24 * 60) * 60,
                );
                new_settings.short_duration =
                    Duration::from_secs(parse_positive_u64(short_duration.as_str(), 20, 60 * 60));
                new_settings.long_interval = Duration::from_secs(
                    parse_positive_u64(long_interval.as_str(), 60, 24 * 60) * 60,
                );
                new_settings.long_duration =
                    Duration::from_secs(parse_positive_u64(long_duration.as_str(), 5, 180) * 60);
                new_settings.short_postpone_duration =
                    Duration::from_secs(parse_positive_u64(short_postpone.as_str(), 5, 180) * 60);
                new_settings.long_postpone_duration =
                    Duration::from_secs(parse_positive_u64(long_postpone.as_str(), 5, 180) * 60);
                new_settings.allow_skip_short = allow_skip_short;
                new_settings.allow_postpone_short = allow_postpone_short;
                new_settings.allow_skip_long = allow_skip_long;
                new_settings.allow_postpone_long = allow_postpone_long;
                *settings.borrow_mut() = new_settings.clone();
                *idle_enabled.borrow_mut() = idle_enabled_value;
                *idle_threshold.borrow_mut() =
                    parse_positive_u64(idle_minutes.as_str(), 5, 240) * 60;
                let now = Instant::now();
                if !idle_enabled_value && *last_idle.borrow() {
                    scheduler.borrow_mut().resume(now);
                    *last_idle.borrow_mut() = false;
                }
                scheduler.borrow_mut().update_settings(new_settings, now);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_settings_status(
                        "Settings applied for this session. They reset when the app closes.".into(),
                    );
                }
            },
        );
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
        let window = ui.window();
        ui.on_confirm_minimize(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_close_dialog_visible(false);
            }
            window.hide().ok();
        });
    }
    ui.on_confirm_exit(|| {
        let _ = slint::quit_event_loop();
    });

    {
        let ui_weak = ui.as_weak();
        tray.on_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.show().ok();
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
        let break_window_open = break_window_open.clone();
        let break_weak = break_window.as_weak();
        tray.on_toggle_scheduler(move || {
            let mut scheduler = scheduler.borrow_mut();
            if scheduler.is_running() {
                scheduler.stop();
                if let Some(window) = break_weak.upgrade() {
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
        tray.on_toggle_pause(move || {
            let now = Instant::now();
            let mut scheduler = scheduler.borrow_mut();
            if !scheduler.is_running() {
                scheduler.start(now);
            } else if scheduler.is_paused() {
                scheduler.resume(now);
            } else {
                scheduler.pause(now);
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let messages = messages.clone();
        tray.on_take_break(move || {
            let now = Instant::now();
            let kind = BreakKind::Short;
            let message = messages.borrow().choose(kind);
            let mut scheduler = scheduler.borrow_mut();
            if !scheduler.is_running() {
                scheduler.start(now);
            }
            if !scheduler.is_paused() {
                let _ = scheduler.trigger_now(kind, message, now);
            }
        });
    }
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    {
        let scheduler = scheduler.clone();
        let break_window_open = break_window_open.clone();
        let ui_weak = ui.as_weak();
        let break_weak = break_window.as_weak();
        break_window.on_skip_requested(move || {
            scheduler.borrow_mut().skip_current();
            if let Some(window) = break_weak.upgrade() {
                window.hide().ok();
            }
            *break_window_open.borrow_mut() = false;
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_status_text("Break skipped".into());
            }
        });
    }
    {
        let scheduler = scheduler.clone();
        let break_window_open = break_window_open.clone();
        let break_weak = break_window.as_weak();
        break_window.on_postpone_requested(move || {
            scheduler.borrow_mut().postpone_current(Instant::now());
            if let Some(window) = break_weak.upgrade() {
                window.hide().ok();
            }
            *break_window_open.borrow_mut() = false;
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
    let tick_ui = ui.as_weak();
    let tick_idle_enabled = idle_detection.clone();
    let tick_idle_threshold = idle_threshold_seconds.clone();
    let tick_last_idle = last_idle_state.clone();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        let now = Instant::now();
        let mut scheduler = tick_scheduler.borrow_mut();

        // Idle detection is opt-in. It uses GetLastInputInfo at a one-second cadence.
        #[cfg(windows)]
        if *tick_idle_enabled.borrow()
            && scheduler.is_running()
            && scheduler.active_break().is_none()
        {
            if let Some(idle) = platform::idle_seconds() {
                let should_pause = idle >= *tick_idle_threshold.borrow();
                let was_idle = *tick_last_idle.borrow();
                if should_pause && !was_idle && !scheduler.is_paused() {
                    // Do not claim ownership of a pause initiated manually by the user.
                    scheduler.pause(now);
                    *tick_last_idle.borrow_mut() = true;
                } else if !should_pause && was_idle {
                    scheduler.resume(now);
                    *tick_last_idle.borrow_mut() = false;
                }
            }
        }

        let short_message = tick_messages.borrow().choose(BreakKind::Short);
        let long_message = tick_messages.borrow().choose(BreakKind::Long);
        let event = scheduler.tick(now, short_message, long_message);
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

        let break_completed = matches!(&event, Some(SchedulerEvent::Completed(_)));
        // Check scheduler state rather than only the tick event: this also opens
        // manually requested breaks started from the dashboard or tray menu.
        if scheduler.active_break().is_some() && !*tick_break_open.borrow() {
            *tick_break_open.borrow_mut() = true;
            if let (Some(active), Some(window)) =
                (scheduler.active_break(), tick_break_window.upgrade())
            {
                *tick_last_idle.borrow_mut() = false;
                window.set_message(active.message.clone().into());
                window.set_break_kind(active.kind.label().into());
                window.set_countdown(format_clock(active.duration).into());
                window.set_progress(0.0);
                window.set_show_skip(allow_skip);
                window.set_show_postpone(allow_postpone);
                window.window().set_fullscreen(true);
                window.show().ok();
            }
        }
        if scheduler.active_break().is_some() {
            if let Some(window) = tick_break_window.upgrade() {
                apply_break_window(&window, &scheduler, allow_skip, allow_postpone);
            }
        }
        if break_completed {
            if *tick_break_open.borrow() {
                if let Some(window) = tick_break_window.upgrade() {
                    window.hide().ok();
                }
                *tick_break_open.borrow_mut() = false;
            }
        }
        if let Some(ui) = tick_ui.upgrade() {
            set_dashboard_snapshot(&ui, &scheduler);
        }
    });

    let _tray_keepalive = tray;
    ui.show()?;
    _tray_keepalive.show()?;
    slint::run_event_loop()?;
    timer.stop();
    Ok(())
}
