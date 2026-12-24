//! weather-gui-gtk: the native System look on Linux (GTK 4 + libadwaita).
//!
//! Started by `weather-gui` when the System theme is selected; it is a
//! separate program so the retro app still runs where GTK 4 is missing.
//! Exit code 3 means "GTK could not start here".

#![allow(dead_code)]

#[path = "app_core.rs"]
mod app_core;
#[path = "draw.rs"]
mod draw;
#[path = "events.rs"]
mod events;
#[path = "glossary.rs"]
mod glossary;
#[path = "native/gtk.rs"]
mod gtk_ui;
#[path = "icons.rs"]
mod icons;
#[path = "locate.rs"]
mod locate;
#[path = "map.rs"]
mod map;
#[path = "mem.rs"]
mod mem;
#[path = "native/mod.rs"]
mod native;
#[path = "notify.rs"]
mod notify;
#[path = "preview.rs"]
mod preview;
#[path = "scene.rs"]
mod scene;
#[path = "settings.rs"]
mod settings;
#[path = "theme.rs"]
mod theme;
#[path = "updates.rs"]
mod updates;
#[path = "views.rs"]
mod views;

fn main() {
    mem::tune();
    weather::update::init();
    let mut initial: Option<String> = None;
    for a in std::env::args().skip(1) {
        let q = initial.get_or_insert_with(String::new);
        if !q.is_empty() {
            q.push(' ');
        }
        q.push_str(&a);
    }
    std::process::exit(gtk_ui::run(initial));
}
