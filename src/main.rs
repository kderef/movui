// MovUI: moves everything inside a source folder into a destination folder.
mod config;
mod icons;
mod logger;
mod mover;
mod tray;

use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use config::Config;
use gpui::{
    App, Bounds, Context, Div, Entity, FontWeight, PathPromptOptions, QuitMode, SharedString,
    Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, relative,
    rgb, size,
};
use icons::icon;
use mover::{Job, Status};
use tray::TrayCmd;

const BG: u32 = 0x16181d;
const PANEL: u32 = 0x1f2229;
const BORDER: u32 = 0x2f333d;
const BUTTON: u32 = 0x2d313a;
const BUTTON_HOVER: u32 = 0x3a3f4a;
const WHITE: u32 = 0xffffff;
const BLUE: u32 = 0x5b8def;
const GREEN: u32 = 0x4cc38a;
const RED: u32 = 0xe5484d;
const MUTED: u32 = 0x8b91a0;
const TEXT: u32 = 0xe6e8ee;

#[derive(PartialEq)]
enum Panel {
    None,
    Errors,
    Logs,
    Config,
}

struct MovUi {
    /// Source, destination and repeat interval; saved to the config file on change.
    config: Config,
    job: Option<Arc<Job>>,
    running: bool,
    /// When the current job started, and how long it took once finished.
    started: Option<Instant>,
    took: Option<Duration>,
    /// When "repeat after completion" will start the next run.
    next_run: Option<Instant>,
    /// Everything that went wrong: (what, error). Shown in the Errors panel.
    errors: Vec<(String, String)>,
    panel: Panel,
    tray: Option<ksni::blocking::Handle<tray::Tray>>,
    in_tray: bool,
}

impl MovUi {
    fn new(cx: &mut Context<Self>) -> Self {
        let (tx, rx) = mpsc::channel();
        let tray = tray::spawn(tx);

        // Every 100 ms: handle tray clicks, refresh progress and timers while a
        // job runs, and start the next run when the repeat countdown ends.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let alive = this.update(cx, |this, cx| {
                    while let Ok(cmd) = rx.try_recv() {
                        match cmd {
                            TrayCmd::Show => this.show_window(cx),
                            TrayCmd::Quit => cx.quit(),
                        }
                    }
                    if this.running {
                        this.poll_job();
                        cx.notify();
                    } else if let Some(at) = this.next_run {
                        if Instant::now() >= at {
                            log::info!("Repeat: starting the next run");
                            this.start(cx);
                        }
                        cx.notify(); // keep the countdown ticking
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut this = Self {
            config: Config::default(),
            job: None,
            running: false,
            started: None,
            took: None,
            next_run: None,
            errors: Vec::new(),
            panel: Panel::None,
            tray,
            in_tray: false,
        };
        match Config::load() {
            Ok(config) => {
                log::info!("Loaded config from {}", config::path().display());
                this.config = config;
            }
            Err(e) => this.error(format!("Loading {}", config::path().display()), e),
        }
        this
    }

    fn save_config(&mut self) {
        match self.config.save() {
            Ok(()) => log::info!("Saved config to {}", config::path().display()),
            Err(e) => self.error(format!("Saving {}", config::path().display()), e),
        }
    }

    fn toggle_panel(&mut self, panel: Panel) {
        self.panel = if self.panel == panel {
            Panel::None
        } else {
            panel
        };
    }

    /// Cycles "repeat after completion" through Off, 1, 5, 15, 30 and 60 minutes.
    fn cycle_repeat(&mut self) {
        let choices = config::REPEAT_CHOICES;
        let i = choices
            .iter()
            .position(|&m| m == self.config.repeat_minutes)
            .unwrap_or(0);
        self.config.repeat_minutes = choices[(i + 1) % choices.len()];
        log::info!("Repeat set to {} min (0 = off)", self.config.repeat_minutes);
        self.save_config();
        // If we're waiting for the next run, restart the countdown with the new interval.
        if self.next_run.is_some() || (!self.running && self.job.is_some()) {
            self.schedule_next_run();
        }
    }

    fn schedule_next_run(&mut self) {
        let minutes = self.config.repeat_minutes;
        self.next_run = (minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes * 60));
        if minutes > 0 {
            log::info!("Next run in {minutes} min");
        }
    }

    fn error(&mut self, what: impl Into<String>, err: impl ToString) {
        let (what, err) = (what.into(), err.to_string());
        log::error!("{what}: {err}");
        self.add_error(what, err);
    }

    /// Adds to the Errors list, skipping exact repeats (e.g. the same conflict on every repeat run).
    fn add_error(&mut self, what: String, err: String) {
        if !self.errors.contains(&(what.clone(), err.clone())) {
            self.errors.push((what, err));
        }
    }

    fn pick_folder(&mut self, is_src: bool, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = rx.await;
            this.update(cx, |this, cx| {
                match picked {
                    Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                        let path = paths.remove(0);
                        log::info!(
                            "{} set to {}",
                            if is_src { "Source" } else { "Destination" },
                            path.display()
                        );
                        let config = &mut this.config;
                        *(if is_src {
                            &mut config.source
                        } else {
                            &mut config.destination
                        }) = Some(path);
                        this.save_config();
                    }
                    Ok(Err(e)) => this.error("Opening the folder picker", e),
                    _ => {} // cancelled
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.next_run = None;
        let (Some(src), Some(dst)) = (&self.config.source, &self.config.destination) else {
            return;
        };
        if dst.starts_with(src) {
            return self.error("Start", "destination is the source or inside it");
        }
        match Job::start(src, dst) {
            Ok(job) => {
                log::info!("Started moving {} -> {}", src.display(), dst.display());
                self.job = Some(job);
                self.running = true;
                self.started = Some(Instant::now());
                self.took = None;
            }
            Err(e) => self.error(format!("Reading {}", src.display()), e),
        }
        cx.notify();
    }

    fn stop(&mut self) {
        if let Some(job) = &self.job {
            log::warn!("Stop requested");
            job.cancel.store(true, SeqCst);
        }
    }

    /// Called while running: updates the tray tooltip, and collects failures once the job ends.
    fn poll_job(&mut self) {
        let Some(job) = self.job.clone() else { return };
        let (done, total) = job.totals();
        let pct = if total == 0 { 100 } else { done * 100 / total };
        let finished = job.finished.load(SeqCst);
        let status = if finished {
            "Idle".to_string()
        } else {
            format!("Moving… {pct}%")
        };
        if let Some(tray) = &self.tray {
            tray.update(|t| t.status = status);
        }
        if finished {
            self.running = false;
            self.took = self.started.map(|t| t.elapsed());
            let items = job.items.lock().unwrap();
            for item in items.iter() {
                if let Status::Failed(e) = &item.status {
                    self.add_error(item.path.display().to_string(), e.clone());
                }
            }
            let failed = items
                .iter()
                .filter(|i| matches!(i.status, Status::Failed(_)))
                .count();
            log::info!("Finished: {} items, {failed} failed", items.len());
            drop(items);
            // Repeat after completion, unless the user pressed STOP.
            if !job.cancel.load(SeqCst) {
                self.schedule_next_run();
            }
        }
    }

    /// "Elapsed 0:42 · ~1:10 left" while running, "Took 1:52" once finished.
    fn timer_text(&self, done: u64, total: u64) -> String {
        if let Some(took) = self.took {
            return format!("Took {}", fmt_duration(took));
        }
        let elapsed = self.started.map_or(Duration::ZERO, |t| t.elapsed());
        let mut text = format!("Elapsed {}", fmt_duration(elapsed));
        // Estimate from the average speed so far.
        if done > 0 && done < total {
            let left = elapsed.mul_f64((total - done) as f64 / done as f64);
            text += &format!(" · ~{} left", fmt_duration(left));
        }
        text
    }

    fn show_window(&mut self, cx: &mut Context<Self>) {
        if self.in_tray {
            self.in_tray = false;
            open_window(cx.entity(), cx);
        }
    }
}

// ---------------------------------------------------------------------------
// Building blocks
// ---------------------------------------------------------------------------

/// Hover text for icon-only buttons.
struct Tooltip(SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(BUTTON))
            .border_1()
            .border_color(rgb(BORDER))
            .text_xs()
            .text_color(rgb(TEXT))
            .child(self.0.clone())
    }
}

fn with_tooltip(el: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    el.tooltip(move |_, cx| cx.new(|_| Tooltip(text.clone())).into())
}

/// Big, colored button for the main action (START / STOP).
fn primary_button(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    color: u32,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .h_11()
        .px_8()
        .rounded_lg()
        .bg(rgb(color))
        .hover(|s| s.opacity(0.9))
        .cursor_pointer()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(WHITE))
        .child(icon(icon_name, WHITE).size_5())
        .child(label)
}

/// Normal button with icon and label.
fn button(id: &'static str, icon_name: &'static str, label: impl Into<String>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .px_3()
        .h_8()
        .rounded_md()
        .bg(rgb(BUTTON))
        .border_1()
        .border_color(rgb(BORDER))
        .hover(|s| s.bg(rgb(BUTTON_HOVER)))
        .cursor_pointer()
        .child(icon(icon_name, TEXT))
        .child(label.into())
}

/// Small icon-only button with a tooltip. `active` highlights it (e.g. its panel is open).
fn icon_button(
    id: &'static str,
    icon_name: &'static str,
    tip: &'static str,
    active: bool,
) -> Stateful<Div> {
    let el = div()
        .id(id)
        .size_8()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_md()
        .when(active, |d| d.bg(rgb(BUTTON_HOVER)))
        .hover(|s| s.bg(rgb(BUTTON_HOVER)))
        .cursor_pointer()
        .child(icon(icon_name, if active { TEXT } else { MUTED }));
    with_tooltip(el, tip)
}

/// Icon buttons that belong together, on one shared background.
fn group() -> Div {
    div()
        .flex()
        .items_center()
        .gap_0p5()
        .p_0p5()
        .rounded_lg()
        .bg(rgb(BG))
        .border_1()
        .border_color(rgb(BORDER))
}

/// A bordered section of the window.
fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_xl()
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(BORDER))
}

/// Small uppercase label above a section, e.g. "SOURCE".
fn caption(icon_name: &'static str, text: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(MUTED))
        .child(icon(icon_name, MUTED))
        .child(text)
}

/// 4.2 s -> "4.2s", 75 s -> "1:15", 3725 s -> "1:02:05"
fn fmt_duration(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{:.1}s", d.as_secs_f32())
    } else if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn bar(p: f32, color: u32) -> Div {
    div().h_1p5().flex_1().rounded_full().bg(rgb(BUTTON)).child(
        div()
            .h_full()
            .w(relative(p.clamp(0.0, 1.0)))
            .rounded_full()
            .bg(rgb(color)),
    )
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

impl MovUi {
    /// Top bar: app name, the tool buttons (grouped), and the error status.
    fn header(&self, cx: &mut Context<Self>) -> Div {
        let n_err = self.errors.len();
        let tools = group()
            .child(
                icon_button(
                    "config",
                    "settings",
                    "Config file",
                    self.panel == Panel::Config,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_panel(Panel::Config);
                    cx.notify();
                })),
            )
            .child(
                icon_button(
                    "logs",
                    "scroll-text",
                    "Show logs",
                    self.panel == Panel::Logs,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_panel(Panel::Logs);
                    cx.notify();
                })),
            )
            .child(
                icon_button("open-log", "file-text", "Open log file", false)
                    .on_click(|_, _, cx| cx.open_with_system(&logger::log_path())),
            )
            .when(self.tray.is_some(), |d| {
                d.child(
                    icon_button("to-tray", "arrow-down-to-line", "Minimize to tray", false)
                        .on_click(cx.listener(|this, _, window, _| {
                            log::info!("Minimized to tray");
                            this.in_tray = true;
                            window.remove_window();
                        })),
                )
            });

        // Errors: a quiet check mark when fine, a red badge with the count otherwise.
        let errors = if n_err == 0 {
            icon_button(
                "errors",
                "circle-check",
                "No errors",
                self.panel == Panel::Errors,
            )
        } else {
            with_tooltip(
                div()
                    .id("errors")
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .h_8()
                    .px_2p5()
                    .rounded_md()
                    .bg(rgb(RED))
                    .hover(|s| s.opacity(0.9))
                    .cursor_pointer()
                    .text_color(rgb(WHITE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon("triangle-alert", WHITE))
                    .child(n_err.to_string()),
                format!(
                    "{n_err} failed task{} — click to view",
                    if n_err == 1 { "" } else { "s" }
                ),
            )
        }
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_panel(Panel::Errors);
            cx.notify();
        }));

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(56.))
            .px_4()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(icon("folder-input", BLUE).size_5())
            .child(
                div()
                    .flex_1()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("MovUI"),
            )
            .child(tools)
            .child(errors)
    }

    /// One of the two "Source" / "Destination" cards.
    fn location(&self, is_src: bool, cx: &mut Context<Self>) -> Div {
        let (path, title, title_icon) = if is_src {
            (self.config.source.clone(), "SOURCE", "folder")
        } else {
            (
                self.config.destination.clone(),
                "DESTINATION",
                "folder-input",
            )
        };
        let locked = self.running;
        let pick = button(
            if is_src { "pick-src" } else { "pick-dst" },
            "folder",
            if path.is_some() {
                "Change…"
            } else {
                "Choose…"
            },
        )
        .when(locked, |b| b.opacity(0.4).cursor_default())
        .on_click(cx.listener(move |this, _, _, cx| {
            if !locked {
                this.pick_folder(is_src, cx)
            }
        }));
        let open = path.clone().map(|path| {
            icon_button(
                if is_src { "open-src" } else { "open-dst" },
                "folder-open",
                "Open folder",
                false,
            )
            .on_click(move |_, _, cx| cx.open_with_system(&path))
        });

        card()
            .flex_1()
            .min_w_0()
            .child(caption(title_icon, title))
            .child(match &path {
                Some(p) => div()
                    .text_base()
                    .truncate()
                    .text_ellipsis_start()
                    .child(p.display().to_string()),
                None => div().text_base().text_color(rgb(MUTED)).child("Not chosen"),
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(pick)
                    .children(open),
            )
    }

    /// START / STOP (the main action) plus the repeat setting.
    fn actions(&self, cx: &mut Context<Self>) -> Div {
        let ready = self.config.source.is_some() && self.config.destination.is_some();
        let main = if self.running {
            primary_button("stop", "square", "STOP", RED)
                .on_click(cx.listener(|this, _, _, _| this.stop()))
        } else if ready {
            primary_button("start", "play", "START", BLUE)
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
        } else {
            with_tooltip(
                primary_button("start", "play", "START", BUTTON)
                    .opacity(0.5)
                    .cursor_default(),
                "Choose a source and destination first",
            )
        };

        let repeat_label = match (self.config.repeat_minutes, self.next_run) {
            (0, _) => "Repeat: off".to_string(),
            (m, Some(at)) => {
                let left = at.saturating_duration_since(Instant::now()).as_secs();
                format!("Every {m} min · next in {}:{:02}", left / 60, left % 60)
            }
            (m, None) => format!("Every {m} min"),
        };
        let repeat = with_tooltip(
            button("repeat", "refresh-cw", repeat_label)
                .when(self.config.repeat_minutes == 0, |b| {
                    b.text_color(rgb(MUTED))
                }),
            "Run again after completion — click to change the interval",
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.cycle_repeat();
            cx.notify();
        }));

        div()
            .flex()
            .items_center()
            .gap_3()
            .child(main)
            .child(repeat)
    }

    /// Overall progress, timer, and one row per item.
    fn progress(&self, job: &Job) -> Div {
        let (done, total) = job.totals();
        let items = job.items.lock().unwrap();
        let finished = items
            .iter()
            .filter(|i| !matches!(i.status, Status::Queued | Status::Moving))
            .count();
        let overall = if total == 0 {
            1.0
        } else {
            done as f32 / total as f32
        };
        let color = if self.running { BLUE } else { GREEN };

        let summary = div()
            .flex()
            .items_end()
            .gap_4()
            .child(
                div()
                    .text_3xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(color))
                    .child(format!("{:.0}%", overall * 100.0)),
            )
            .child(div().flex_1().pb_1().text_color(rgb(MUTED)).child(format!(
                "{} / {} MB  ·  {finished} / {} items",
                done / 1_000_000,
                total / 1_000_000,
                items.len()
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .pb_1()
                    .text_color(rgb(MUTED))
                    .child(icon("timer", MUTED))
                    .child(self.timer_text(done, total)),
            );

        let rows = items.iter().enumerate().map(|(i, item)| {
            let p = if item.bytes == 0 {
                0.0
            } else {
                item.done as f32 / item.bytes as f32
            };
            let (status_icon, text, color) = match &item.status {
                Status::Queued => ("clock", "queued".to_string(), MUTED),
                Status::Moving => ("loader", format!("{:.0}%", p * 100.0), BLUE),
                Status::Done => ("circle-check", "done".to_string(), GREEN),
                Status::Failed(_) => ("circle-x", "failed".to_string(), RED),
                Status::Cancelled => ("ban", "cancelled".to_string(), MUTED),
            };
            let p = if matches!(item.status, Status::Done | Status::Failed(_)) {
                1.0
            } else {
                p
            };
            let name = item
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .when(i > 0, |d| d.border_t_1().border_color(rgb(BORDER)))
                .child(icon(if item.is_dir { "folder" } else { "file" }, MUTED))
                .child(div().w_48().truncate().child(name))
                .child(bar(p, color))
                .child(
                    div()
                        .w_24()
                        .flex()
                        .justify_end()
                        .items_center()
                        .gap_1()
                        .text_color(rgb(color))
                        .child(icon(status_icon, color))
                        .child(text),
                )
        });

        card()
            .flex_1()
            .min_h_0()
            .p_0()
            .gap_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(caption("timer", "PROGRESS"))
                    .child(summary)
                    .child(div().flex().h_2().child(bar(overall, color).h_2())),
            )
            .child(
                div()
                    .id("items")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(rows),
            )
    }

    /// The Errors / Logs / Config popover under the header.
    fn panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let lines_list = |lines: Vec<String>| {
            div()
                .id("panel-lines")
                .max_h(px(260.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1()
                .text_xs()
                .when(lines.is_empty(), |d| {
                    d.text_color(rgb(MUTED)).child("Nothing here.")
                })
                .children(lines.into_iter().map(|l| div().child(l)))
                .into_any_element()
        };
        let (title_icon, title, body) = match self.panel {
            Panel::None => return None,
            Panel::Config => {
                let path = config::path();
                let body =
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .px_2()
                                .py_1p5()
                                .rounded_md()
                                .bg(rgb(BG))
                                .text_xs()
                                .child(path.display().to_string()),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    button("open-config", "file-text", "Open config file")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if !config::path().exists() {
                                                this.save_config(); // create it so there is something to open
                                            }
                                            cx.open_with_system(&config::path());
                                        })),
                                )
                                .child(
                                    button("open-config-dir", "folder-open", "Open folder")
                                        .on_click(move |_, _, cx| {
                                            if let Some(dir) = path.parent() {
                                                cx.open_with_system(dir)
                                            }
                                        }),
                                ),
                        )
                        .into_any_element();
                ("settings", "Config file", body)
            }
            Panel::Errors => (
                "triangle-alert",
                "Failed tasks",
                lines_list(
                    self.errors
                        .iter()
                        .map(|(what, e)| format!("{what} — {e}"))
                        .collect(),
                ),
            ),
            Panel::Logs => ("scroll-text", "Logs", lines_list(logger::lines())),
        };
        let clear = (self.panel == Panel::Errors && !self.errors.is_empty()).then(|| {
            icon_button("clear", "trash", "Clear the list", false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.errors.clear();
                    cx.notify();
                },
            ))
        });
        let close = icon_button("close-panel", "circle-x", "Close", false).on_click(cx.listener(
            |this, _, _, cx| {
                this.panel = Panel::None;
                cx.notify();
            },
        ));

        Some(
            card()
                .absolute()
                .top(px(60.))
                .right(px(16.))
                .w(px(540.))
                .shadow_lg()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon(title_icon, TEXT))
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .children(clear)
                        .child(close),
                )
                .child(body),
        )
    }
}

impl Render for MovUi {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let route = div()
            .flex()
            .items_center()
            .gap_3()
            .child(self.location(true, cx))
            .child(icon("arrow-right", MUTED).size_6())
            .child(self.location(false, cx));
        let progress = self.job.clone().map(|job| self.progress(&job));

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_sm()
            .child(self.header(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_4()
                    .child(route)
                    .child(self.actions(cx))
                    .children(progress),
            )
            .children(self.panel(cx))
    }
}

fn open_window(view: Entity<MovUi>, cx: &mut App) {
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("MovUI".into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(840.), px(640.)),
            cx,
        ))),
        ..Default::default()
    };
    cx.open_window(options, move |_, _| view)
        .detach_and_log_err(cx);
}

fn main() {
    logger::init();
    log::info!("MovUI started, logging to {}", logger::log_path().display());

    gpui_platform::application()
        .with_assets(icons::Assets)
        .run(|cx: &mut App| {
            // Closing the window quits, unless it was closed by "To tray".
            cx.set_quit_mode(QuitMode::Explicit);
            let view = cx.new(MovUi::new);
            let v = view.clone();
            cx.on_window_closed(move |cx, _| {
                if !v.read(cx).in_tray {
                    if let Some(job) = &v.read(cx).job {
                        job.cancel.store(true, SeqCst);
                    }
                    log::info!("Quit");
                    cx.quit();
                }
            })
            .detach();
            open_window(view, cx);
        });
}
