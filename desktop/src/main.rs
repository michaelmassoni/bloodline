//! Bloodline for the Linux desktop.

mod calendar;
mod canvas;
mod dialogs;
mod render;
mod sidebar;
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

const APP_ID: &str = "io.github.michaelmassoni.Bloodline";

fn main() -> glib::ExitCode {
    // Automated checks run as a separate instance, so they never touch a window in use.
    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    if std::env::var_os("BLOODLINE_SCREENSHOT").is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(flags)
        .build();
    // One window per process; files opened later go to it.
    let ui: Rc<RefCell<Option<Rc<window::Ui>>>> = Rc::default();

    // GTK is only initialised once the application starts up.
    app.connect_startup(|_| {
        gtk::Window::set_default_icon_name(APP_ID);
        // The installed app finds its own icons in the system icon theme; when run from the source
        // checkout, look in the repository too.
        let dev_icons = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/data/icons/hicolor/symbolic/apps"
        );
        if let Some(display) = gtk::gdk::Display::default()
            && std::path::Path::new(dev_icons).exists()
        {
            gtk::IconTheme::for_display(&display).add_search_path(dev_icons);
        }
    });

    let about = gio::SimpleAction::new("about", None);
    about.connect_activate(|_, _| {
        let dialog = adw::AboutDialog::builder()
            .application_name("Bloodline")
            .application_icon(APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .license_type(gtk::License::Gpl30)
            .website("https://github.com/michaelmassoni/bloodline")
            .comments("A family tree kept in a file you own")
            .build();
        if let Some(w) = gio::Application::default()
            .and_downcast::<adw::Application>()
            .and_then(|a| a.active_window())
        {
            dialog.present(Some(&w));
        }
    });
    app.add_action(&about);

    let get_ui = {
        let ui = ui.clone();
        move |app: &adw::Application| -> Rc<window::Ui> {
            ui.borrow_mut()
                .get_or_insert_with(|| window::Ui::new(app))
                .clone()
        }
    };

    let g = get_ui.clone();
    app.connect_activate(move |app| {
        let fresh = app.active_window().is_none();
        let ui = g(app);
        ui.window.present();
        if fresh {
            if let Ok(path) = std::env::var("BLOODLINE_OPEN") {
                ui.open_path(std::path::Path::new(&path));
            } else {
                ui.open_last();
            }
            if let Ok(script) = std::env::var("BLOODLINE_ACTIONS") {
                ui.run_script(&script);
            }
            if let Ok(path) = std::env::var("BLOODLINE_SCREENSHOT") {
                ui.screenshot_and_quit(path.into());
            }
        }
    });
    app.connect_open(move |app, files, _| {
        let ui = get_ui(app);
        ui.window.present();
        if let Some(path) = files.first().and_then(|f| f.path()) {
            ui.open_path(&path);
        }
    });
    app.run()
}

/// `BLOODLINE_PROFILE=1` prints timings of expensive steps to stderr.
pub fn profiling() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BLOODLINE_PROFILE").is_some())
}

/// Times `f` and prints it when profiling.
pub fn timed<R>(what: &str, f: impl FnOnce() -> R) -> R {
    if !profiling() {
        return f();
    }
    let start = std::time::Instant::now();
    let r = f();
    eprintln!(
        "[profile] {what}: {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    r
}
