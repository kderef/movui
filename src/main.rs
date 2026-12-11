// Small GTK4 + libadwaita demo, packaged for Windows by package-windows.sh.
#![windows_subsystem = "windows"]

use adw::prelude::*;

const APP_ID: &str = "com.example.AdwGtkDemo";

fn main() -> gtk::glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}

fn build_ui(app: &adw::Application) {
    let toasts = adw::ToastOverlay::new();

    let dark = adw::SwitchRow::builder()
        .title("Dark Style")
        .subtitle("Use the dark Adwaita palette")
        .build();
    dark.connect_active_notify(|row| {
        adw::StyleManager::default().set_color_scheme(if row.is_active() {
            adw::ColorScheme::ForceDark
        } else {
            adw::ColorScheme::ForceLight
        });
    });

    let name = adw::EntryRow::builder().title("Your name").build();

    let prefs = adw::PreferencesGroup::builder().title("Preferences").build();
    prefs.add(&dark);
    prefs.add(&name);

    let button = gtk::Button::builder()
        .label("Click Me")
        .halign(gtk::Align::Center)
        .css_classes(["suggested-action", "pill"])
        .build();
    let toasts_c = toasts.clone();
    button.connect_clicked(move |_| {
        let who = name.text();
        let msg = if who.is_empty() { "Hello!".to_string() } else { format!("Hello, {who}!") };
        toasts_c.add_toast(adw::Toast::new(&msg));
    });

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&prefs);
    content.append(&button);

    let clamp = adw::Clamp::builder().maximum_size(600).child(&content).build();
    toasts.set_child(Some(&clamp));

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&toasts));

    adw::ApplicationWindow::builder()
        .application(app)
        .title("Adwaita Demo")
        .default_width(460)
        .default_height(420)
        .content(&view)
        .build()
        .present();
}
