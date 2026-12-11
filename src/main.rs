// MovUI: mockup of a "move files" app (design in README.md). Nothing is
// actually moved; START just runs a timer that advances fake progress.
use gpui::{
    App, Bounds, Context, Div, Stateful, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, relative, rgb, size,
};
use std::time::Duration;

const SOURCES: [&str; 3] = ["/home/abc", "/home/abc/Pictures", "/media/usb"];
const DESTS: [&str; 3] = ["/mnt/nas", "/home/abc/backup", "/media/ssd"];
// Fake items inside the source, with how much progress each makes per second.
const ITEMS: [(&str, f32); 4] = [
    ("123", 0.10),
    ("1/bc", 0.04),
    ("photos/", 0.07),
    ("report.pdf", 0.25),
];

struct MovUi {
    src: Option<usize>, // None = not chosen yet
    dst: Option<usize>,
    elapsed: Option<f32>,     // seconds since START; None = no task has run
    ticker: Option<Task<()>>, // the running timer; dropping it stops it
}

impl MovUi {
    fn item_progress(&self, rate: f32) -> f32 {
        (self.elapsed.unwrap_or(0.0) * rate).min(1.0)
    }

    fn running(&self) -> bool {
        self.ticker.is_some()
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.elapsed = Some(0.0);
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let done = this.update(cx, |this, cx| {
                    *this.elapsed.get_or_insert(0.0) += 0.05;
                    let done = ITEMS
                        .iter()
                        .all(|&(_, rate)| this.item_progress(rate) >= 1.0);
                    if done {
                        this.ticker = None;
                    }
                    cx.notify();
                    done
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        }));
    }

    fn stop(&mut self) {
        self.ticker = None;
        self.elapsed = None;
    }
}

fn button(id: &'static str, label: String) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(0x2d313a))
        .hover(|s| s.bg(rgb(0x3a3f4a)))
        .child(label)
}

fn bar(p: f32) -> Div {
    div().h_2().flex_1().rounded_full().bg(rgb(0x2d313a)).child(
        div()
            .h_full()
            .w(relative(p))
            .rounded_full()
            .bg(rgb(0x5b8def)),
    )
}

impl Render for MovUi {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // "Choose Source -> Choose Destination", or the chosen paths.
        // Clicking either side cycles through the fake options.
        let src_label = match self.src {
            None => "Choose Source".to_string(),
            Some(i) => format!("Source: {}", SOURCES[i]),
        };
        let dst_label = match self.dst {
            None => "Choose Destination".to_string(),
            Some(i) => format!("Destination: {}", DESTS[i]),
        };
        let paths = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                button("src", src_label).on_click(cx.listener(|this, _, _, cx| {
                    if !this.running() {
                        this.src = Some(this.src.map_or(0, |i| (i + 1) % SOURCES.len()));
                        cx.notify();
                    }
                })),
            )
            .child("→")
            .child(
                button("dst", dst_label).on_click(cx.listener(|this, _, _, cx| {
                    if !this.running() {
                        this.dst = Some(this.dst.map_or(0, |i| (i + 1) % DESTS.len()));
                        cx.notify();
                    }
                })),
            );

        // [START] once source and dest are set, [STOP] while running.
        let action = match (self.src, self.dst) {
            (Some(_), Some(_)) if self.running() => Some(button("stop", "STOP".into()).on_click(
                cx.listener(|this, _, _, cx| {
                    this.stop();
                    cx.notify();
                }),
            )),
            (Some(_), Some(_)) => Some(
                button("start", "START".into())
                    .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
            ),
            _ => None,
        };

        // One row per item: path, bar, percentage. Only after a task has started.
        let src = SOURCES[self.src.unwrap_or(0)];
        let rows = self.elapsed.map(|_| {
            ITEMS.map(|(name, rate)| {
                let p = self.item_progress(rate);
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w_48().child(format!("{src}/{name}")))
                    .child(bar(p))
                    .child(
                        div()
                            .w_10()
                            .text_right()
                            .child(format!("{:.0}%", p * 100.0)),
                    )
            })
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .p_4()
            .bg(rgb(0x16181d))
            .text_color(rgb(0xe6e8ee))
            .text_sm()
            .child(paths)
            .children(action)
            .children(rows.into_iter().flatten())
    }
}

fn app_run() {
    gpui_platform::application().run(|cx: &mut App| {
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("MovUI".into()),
                ..Default::default()
            }),
            // Without this gpui opens a 1536×1095 window.
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(560.), px(260.)),
                cx,
            ))),
            ..Default::default()
        };
        cx.open_window(options, |_, cx| {
            cx.new(|_| MovUi {
                src: None,
                dst: None,
                elapsed: None,
                ticker: None,
            })
        })
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}

fn main() {
    app_run();
}
