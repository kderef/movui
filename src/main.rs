// MovUI: moves everything inside a source folder into a destination folder.
mod icons;
mod logger;
mod mover;
mod tray;

use std::path::PathBuf;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, Div, Entity, PathPromptOptions, QuitMode, Stateful, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, relative, rgb, size,
};
use icons::icon;
use mover::{Job, Status};
use tray::TrayCmd;

const PANEL: u32 = 0x1f2229;
const BUTTON: u32 = 0x2d313a;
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
}

struct MovUi {
    src: Option<PathBuf>,
    dst: Option<PathBuf>,
    job: Option<Arc<Job>>,
    running: bool,
    /// When the current job started, and how long it took once finished.
    started: Option<Instant>,
    took: Option<Duration>,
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

        // Every 100 ms: handle tray clicks, and while a job runs refresh the
        // progress and the elapsed/remaining timer.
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
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            src: None,
            dst: None,
            job: None,
            running: false,
            started: None,
            took: None,
            errors: Vec::new(),
            panel: Panel::None,
            tray,
            in_tray: false,
        }
    }

    fn error(&mut self, what: impl Into<String>, err: impl ToString) {
        let (what, err) = (what.into(), err.to_string());
        log::error!("{what}: {err}");
        self.errors.push((what, err));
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
                        *(if is_src { &mut this.src } else { &mut this.dst }) = Some(path);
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
        let (Some(src), Some(dst)) = (&self.src, &self.dst) else {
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
                    self.errors
                        .push((item.path.display().to_string(), e.clone()));
                }
            }
            let failed = items
                .iter()
                .filter(|i| matches!(i.status, Status::Failed(_)))
                .count();
            log::info!("Finished: {} items, {failed} failed", items.len());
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

fn button(id: &'static str, icon_name: &'static str, label: impl Into<String>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1p5()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(BUTTON))
        .hover(|s| s.opacity(0.85))
        .cursor_pointer()
        .child(icon(icon_name, TEXT))
        .child(label.into())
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
    div().h_2().flex_1().rounded_full().bg(rgb(BUTTON)).child(
        div()
            .h_full()
            .w(relative(p.clamp(0.0, 1.0)))
            .rounded_full()
            .bg(rgb(color)),
    )
}

impl Render for MovUi {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Header: Logs, Open log file, To tray, Errors (top-right).
        let n_err = self.errors.len();
        let header =
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_base()
                        .child(icon("folder-input", BLUE))
                        .child("MovUI"),
                )
                .child(button("logs", "scroll-text", "Logs").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.panel = if this.panel == Panel::Logs {
                            Panel::None
                        } else {
                            Panel::Logs
                        };
                        cx.notify();
                    },
                )))
                .child(
                    button("open-log", "file-text", "Open log file")
                        .on_click(|_, _, cx| cx.open_with_system(&logger::log_path())),
                )
                .when(self.tray.is_some(), |d| {
                    d.child(button("to-tray", "arrow-down-to-line", "To tray").on_click(
                        cx.listener(|this, _, window, _| {
                            log::info!("Minimized to tray");
                            this.in_tray = true;
                            window.remove_window();
                        }),
                    ))
                })
                .child(
                    button(
                        "errors",
                        if n_err == 0 {
                            "circle-check"
                        } else {
                            "triangle-alert"
                        },
                        if n_err == 0 {
                            "No errors".into()
                        } else {
                            format!("{n_err} error{}", if n_err == 1 { "" } else { "s" })
                        },
                    )
                    .when(n_err > 0, |b| b.bg(rgb(RED)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.panel = if this.panel == Panel::Errors {
                            Panel::None
                        } else {
                            Panel::Errors
                        };
                        cx.notify();
                    })),
                );

        // Source -> Destination (folder pickers), then START / STOP.
        let label = |p: &Option<PathBuf>, empty: &str, prefix: &str| match p {
            None => empty.to_string(),
            Some(p) => format!("{prefix}: {}", p.display()),
        };
        let locked = self.running;
        let paths = div()
            .flex()
            .justify_center()
            .items_center()
            .gap_2()
            .child(
                button("src", "folder", label(&self.src, "Choose Source", "Source"))
                    .when(locked, |b| b.opacity(0.5))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !locked {
                            this.pick_folder(true, cx)
                        }
                    })),
            )
            .child(icon("arrow-right", MUTED))
            .child(
                button(
                    "dst",
                    "folder-input",
                    label(&self.dst, "Choose Destination", "Destination"),
                )
                .when(locked, |b| b.opacity(0.5))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !locked {
                        this.pick_folder(false, cx)
                    }
                })),
            );
        let action = match (&self.src, &self.dst) {
            _ if self.running => Some(
                button("stop", "square", "STOP").on_click(cx.listener(|this, _, _, _| this.stop())),
            ),
            (Some(_), Some(_)) => Some(
                button("start", "play", "START")
                    .bg(rgb(BLUE))
                    .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
            ),
            _ => None,
        };

        // Overall progress + one row per item.
        let progress = self.job.as_ref().map(|job| {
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
            let rows = items.iter().map(|item| {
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
                    .gap_2()
                    .child(icon(if item.is_dir { "folder" } else { "file" }, MUTED))
                    .child(div().w_48().overflow_hidden().child(name))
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
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(format!(
                            "Overall: {:.0}% · {} / {} MB · {finished} / {} items",
                            overall * 100.0,
                            done / 1_000_000,
                            total / 1_000_000,
                            items.len()
                        ))
                        .child(div().flex_1())
                        .child(icon("timer", MUTED))
                        .child(
                            div()
                                .text_color(rgb(MUTED))
                                .child(self.timer_text(done, total)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .child(bar(overall, if self.running { BLUE } else { GREEN })),
                )
                .child(
                    div()
                        .id("items")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(rows),
                )
        });

        // Errors / Logs panel, floating under the header.
        let panel_lines: Option<(&str, &str, Vec<String>)> = match self.panel {
            Panel::None => None,
            Panel::Errors => Some((
                "triangle-alert",
                "Failed tasks",
                self.errors
                    .iter()
                    .map(|(what, e)| format!("{what} — {e}"))
                    .collect(),
            )),
            Panel::Logs => Some(("scroll-text", "Logs", logger::lines())),
        };
        let panel = panel_lines.map(|(title_icon, title, lines)| {
            div()
                .absolute()
                .top(px(52.))
                .right(px(16.))
                .w(px(520.))
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .rounded_lg()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(BUTTON))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon(title_icon, TEXT))
                        .child(div().flex_1().child(title))
                        .when(self.panel == Panel::Errors && n_err > 0, |d| {
                            d.child(button("clear", "trash", "Clear").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.errors.clear();
                                    cx.notify();
                                },
                            )))
                        }),
                )
                .child(
                    div()
                        .id("panel-lines")
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .text_xs()
                        .when(lines.is_empty(), |d| {
                            d.text_color(rgb(MUTED)).child("Nothing here.")
                        })
                        .children(lines.into_iter().map(|l| div().child(l))),
                )
        });

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(0x16181d))
            .text_color(rgb(TEXT))
            .text_sm()
            .child(header)
            .child(paths)
            .child(div().flex().justify_center().children(action))
            .children(progress)
            .children(panel)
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
            size(px(760.), px(480.)),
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
