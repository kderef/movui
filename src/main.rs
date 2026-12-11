// MovUI: mockup of a "move files" app. Nothing is actually moved;
// Start just ticks a fake progress value from 0 to 1.
use gpui::{
    App, Bounds, Context, Div, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, relative, rgb, size,
};
use std::time::Duration;

const SOURCES: [&str; 3] = ["~/Downloads", "~/Pictures", "/media/usb"];
const DESTS: [&str; 3] = ["/mnt/nas", "~/Documents", "/media/ssd"];
// Each item owns a slice [from, to] of the overall progress.
const ITEMS: [(&str, f32, f32); 4] = [
    ("📁 holiday-photos/", 0.0, 0.3),
    ("📄 report.pdf", 0.3, 0.35),
    ("📁 music/", 0.35, 0.55),
    ("📄 ubuntu.iso", 0.55, 1.0),
];

struct MovUi {
    src: usize,
    dst: usize,
    progress: Option<f32>, // None = not started
}

impl MovUi {
    fn start(&mut self, cx: &mut Context<Self>) {
        self.progress = Some(0.0);
        // Tick every 50 ms until done (100% after ~10 s).
        cx.spawn(async move |this, cx| {
            while let Ok(false) = this.update(cx, |this, cx| {
                let p = this.progress.get_or_insert(0.0);
                *p = (*p + 0.005).min(1.0);
                cx.notify();
                *p >= 1.0
            }) {
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
        })
        .detach();
    }
}

fn button(id: &'static str, label: String) -> Stateful<Div> {
    div().id(id).px_3().py_1().rounded_md().bg(rgb(0x2d313a)).hover(|s| s.bg(rgb(0x3a3f4a))).child(label)
}

fn bar(p: f32) -> Div {
    div().h_2().flex_1().rounded_full().bg(rgb(0x2d313a))
        .child(div().h_full().w(relative(p)).rounded_full().bg(rgb(0x5b8def)))
}

impl Render for MovUi {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.progress.unwrap_or(0.0);
        let label = match self.progress {
            None => "Start moving",
            Some(p) if p < 1.0 => "Moving…",
            _ => "Done",
        };

        // Clicking a path cycles through the fake options.
        let pickers = div().flex().items_center().gap_2()
            .child(button("src", format!("From: {}", SOURCES[self.src])).on_click(cx.listener(
                |this, _, _, cx| { this.src = (this.src + 1) % SOURCES.len(); cx.notify(); },
            )))
            .child("→")
            .child(button("dst", format!("To: {}", DESTS[self.dst])).on_click(cx.listener(
                |this, _, _, cx| { this.dst = (this.dst + 1) % DESTS.len(); cx.notify(); },
            )));

        let start = button("start", label.into()).on_click(cx.listener(|this, _, _, cx| {
            if this.progress.is_none() {
                this.start(cx);
            }
        }));

        let items = ITEMS.map(|(name, from, to)| {
            let item_p = ((p - from) / (to - from)).clamp(0.0, 1.0);
            div().flex().items_center().gap_2().child(div().w_40().child(name)).child(bar(item_p))
        });

        div().size_full().flex().flex_col().gap_3().p_4()
            .bg(rgb(0x16181d)).text_color(rgb(0xe6e8ee)).text_sm()
            .child(pickers)
            .child(div().flex().child(start))
            .children(items)
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("MovUI".into()), ..Default::default() }),
            // Without this gpui opens a 1536×1095 window.
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(480.), px(260.)), cx))),
            ..Default::default()
        };
        cx.open_window(options, |_, cx| cx.new(|_| MovUi { src: 0, dst: 0, progress: None }))
            .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}
