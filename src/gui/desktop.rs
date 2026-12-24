//! "Weather Desktop 2007" layout: a mid-2000s desktop weather app look with a
//! navy sidebar (logo, clock, connection status, glossy navigation buttons), a
//! header with the location and links, a large current-conditions block with a
//! wind compass, paged forecast columns, and a gold feature panel.
//!
//! It only re-arranges existing features; every control maps to something the
//! standard layout already offers.

use crate::app_core::{self, LocateFor};
use crate::draw::{self, text, Btn, Caption, Icon};
use crate::theme::{hex, mix, rgba, Theme};
use crate::views::{self, Tab};
use crate::{balloon, glossary, places_menu, theme_menu, welcome, App};
use eframe::egui::{
    self, Align2, Color32, Id, Key, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    ViewportCommand,
};
use std::f32::consts::PI;
use weather::api::at;
use weather::util;

const SIDEBAR_W: f32 = 232.0;
const HEADER_H: f32 = 86.0;

const NAVY: Color32 = Color32::from_rgb(0x1C, 0x3D, 0x96);
const LINK: Color32 = Color32::from_rgb(0x2B, 0x59, 0xC3);
const DEEP: Color32 = Color32::from_rgb(0x1B, 0x3A, 0x9A);

/// Draws the whole window in the desktop layout. Returns the area used for
/// notification pop-ups.
pub fn show(app: &mut App, ui: &mut Ui, full: Rect, maximized: bool, now: f64) -> Rect {
    let th = app.th_rc();
    let p = ui.painter().clone();
    let ctx = ui.ctx().clone();
    let r = if maximized { 0.0 } else { 8.0 };

    // ---- backdrop: white window, navy sidebar, header with a light swoosh
    p.rect_filled(full, draw::cr(r), Color32::WHITE);
    let sidebar = Rect::from_min_max(full.min, Pos2::new(full.left() + SIDEBAR_W, full.bottom()));
    draw::vgrad(
        &p,
        sidebar,
        [r, 0.0, 0.0, r],
        &[(0.0, hex(0x2A4FB0)), (0.5, NAVY), (1.0, hex(0x13307D))],
    );
    let header = Rect::from_min_max(
        Pos2::new(sidebar.right(), full.top()),
        Pos2::new(full.right(), full.top() + HEADER_H),
    );
    draw::vgrad(
        &p,
        header,
        [0.0, r, 0.0, 0.0],
        &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xF2F7FE))],
    );
    p.rect_filled(
        Rect::from_min_size(header.min, Vec2::new(header.width(), 6.0)),
        draw::cr(0.0),
        NAVY,
    );
    let sx = header.right() - 330.0;
    let swoosh = vec![
        Pos2::new(sx, header.top() + 6.0),
        Pos2::new(header.right() - r, header.top() + 6.0),
        Pos2::new(header.right(), header.bottom()),
        Pos2::new(sx + 34.0, header.bottom()),
    ];
    p.add(Shape::convex_polygon(swoosh, hex(0xE3EEFB), Stroke::NONE));
    p.line_segment(
        [
            Pos2::new(sx, header.top() + 6.0),
            Pos2::new(sx + 34.0, header.bottom()),
        ],
        Stroke::new(3.0_f32, hex(0x2E62C9)),
    );
    p.line_segment(
        [header.left_bottom(), header.right_bottom()],
        Stroke::new(3.0_f32, hex(0x2E62C9)),
    );
    if !maximized {
        p.rect_stroke(
            full,
            draw::cr(r),
            Stroke::new(1.0_f32, NAVY),
            StrokeKind::Inside,
        );
    }

    // ---- window controls
    let drag_right = window_controls(app, ui, &p, full, header, maximized);
    let drag = Rect::from_min_max(
        Pos2::new(header.left() + 300.0, header.top()),
        Pos2::new(drag_right, header.top() + 26.0),
    );
    let resp = ui.interact(drag, Id::new("desk-drag"), Sense::click_and_drag());
    if resp.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if resp.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    // The sidebar's top strip is also a drag handle.
    let side_drag = Rect::from_min_size(
        sidebar.min + Vec2::new(if app.mac_platform { 70.0 } else { 0.0 }, 0.0),
        Vec2::new(SIDEBAR_W, 16.0),
    );
    if ui
        .interact(side_drag, Id::new("desk-drag-side"), Sense::drag())
        .drag_started()
    {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }

    sidebar_ui(app, ui, &p, sidebar, &th);
    header_ui(app, ui, &p, header, &th);

    let main = Rect::from_min_max(
        Pos2::new(sidebar.right() + 14.0, header.bottom() + 14.0),
        full.max - Vec2::new(14.0, 12.0),
    );
    main_ui(app, ui, main, &th, now);
    main
}

/// Round glossy buttons (Windows) or traffic lights (macOS). Returns the right
/// edge of the free title area for dragging.
fn window_controls(
    app: &App,
    ui: &mut Ui,
    p: &egui::Painter,
    full: Rect,
    header: Rect,
    maximized: bool,
) -> f32 {
    let ctx = ui.ctx().clone();
    let act = |kind: Caption| match kind {
        Caption::Close => ViewportCommand::Close,
        Caption::Min => ViewportCommand::Minimized(true),
        Caption::Max => ViewportCommand::Maximized(!maximized),
    };
    if app.mac_platform {
        let group = Rect::from_min_size(full.min + Vec2::new(6.0, 4.0), Vec2::new(64.0, 18.0));
        let hover = ui.rect_contains_pointer(group);
        for (i, kind) in [Caption::Close, Caption::Min, Caption::Max]
            .into_iter()
            .enumerate()
        {
            let rr = Rect::from_center_size(
                Pos2::new(full.left() + 16.0 + i as f32 * 20.0, full.top() + 13.0),
                Vec2::splat(13.0),
            );
            let resp = ui.interact(rr, Id::new(("desk-traffic", i)), Sense::click());
            draw::traffic_light(
                p,
                rr,
                kind,
                true,
                false,
                hover,
                resp.is_pointer_button_down_on(),
            );
            if resp.clicked() {
                ctx.send_viewport_cmd(act(kind));
            }
        }
        return header.right() - 8.0;
    }
    let mut x = header.right() - 16.0;
    for (i, (kind, col)) in [
        (Caption::Close, 0xD9342B),
        (Caption::Max, 0x2EA043),
        (Caption::Min, 0x2E6FD6),
    ]
    .into_iter()
    .enumerate()
    {
        let c = Pos2::new(x, header.top() + 20.0);
        let rr = Rect::from_center_size(c, Vec2::splat(20.0));
        let resp = ui.interact(rr, Id::new(("desk-cap", i)), Sense::click());
        let base = if resp.hovered() {
            mix(hex(col), Color32::WHITE, 0.2)
        } else {
            hex(col)
        };
        let base = if resp.is_pointer_button_down_on() {
            mix(base, Color32::BLACK, 0.25)
        } else {
            base
        };
        p.circle_filled(c, 10.0, Color32::WHITE);
        draw::glossy_disc(
            p,
            c,
            8.5,
            mix(base, Color32::BLACK, 0.2),
            mix(base, Color32::WHITE, 0.45),
        );
        let s = 3.5;
        let w = Stroke::new(2.0_f32, Color32::WHITE);
        match kind {
            Caption::Close => {
                p.line_segment([c + Vec2::new(-s, -s), c + Vec2::new(s, s)], w);
                p.line_segment([c + Vec2::new(s, -s), c + Vec2::new(-s, s)], w);
            }
            Caption::Min => {
                p.line_segment([c + Vec2::new(-s, 0.0), c + Vec2::new(s, 0.0)], w);
            }
            Caption::Max => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::splat(s * 2.0)),
                    0,
                    Stroke::new(1.5_f32, Color32::WHITE),
                    StrokeKind::Middle,
                );
            }
        }
        if resp.clicked() {
            ctx.send_viewport_cmd(act(kind));
        }
        x -= 24.0;
    }
    x - 6.0
}

// ----------------------------------------------------------------- sidebar

fn sidebar_ui(app: &mut App, ui: &mut Ui, p: &egui::Painter, side: Rect, th: &Theme) {
    // White logo / status panel, like the original's top-left block.
    let top = side.top() + if app.mac_platform { 26.0 } else { 16.0 };
    let panel = Rect::from_min_size(
        Pos2::new(side.left() + 12.0, top),
        Vec2::new(SIDEBAR_W - 24.0, 150.0),
    );
    p.rect_filled(
        panel.translate(Vec2::new(2.0, 3.0)),
        draw::cr(8.0),
        rgba(0x000000, 60),
    );
    p.rect_filled(panel, draw::cr(8.0), Color32::WHITE);
    draw::weather_icon(
        p,
        Pos2::new(panel.left() + 40.0, panel.top() + 40.0),
        58.0,
        Some(2.0),
        true,
    );
    text(
        p,
        Pos2::new(panel.left() + 78.0, panel.top() + 30.0),
        Align2::LEFT_CENTER,
        "Weather",
        25.0,
        NAVY,
        true,
        None,
    );
    text(
        p,
        Pos2::new(panel.left() + 80.0, panel.top() + 56.0),
        Align2::LEFT_CENTER,
        "Desktop",
        19.0,
        hex(0x2E62C9),
        true,
        None,
    );
    p.line_segment(
        [
            Pos2::new(panel.left() + 12.0, panel.top() + 82.0),
            Pos2::new(panel.right() - 12.0, panel.top() + 82.0),
        ],
        Stroke::new(1.0_f32, hex(0xD5E2F5)),
    );

    // Date/time and connection status.
    let (status, ok) = if app.core.is_locating() {
        ("Finding your location…", true)
    } else if app.core.loading_since.is_some() {
        ("Updating forecast…", true)
    } else if app.core.error.is_some() && app.core.data.is_none() {
        ("No connection", false)
    } else if app.core.data.is_some() {
        ("Live Internet Connection", true)
    } else {
        ("Not connected yet", false)
    };
    let sig = Pos2::new(panel.left() + 22.0, panel.top() + 108.0);
    connection_icon(p, sig, ok);
    let when = match &app.core.data {
        Some(d) => {
            let date = util::fmt_day(&d.f.current.time);
            format!(
                "{}  {}",
                date.split_whitespace()
                    .skip(1)
                    .collect::<Vec<_>>()
                    .join(" "),
                views::local_clock(d, app.core.clock12(), false)
            )
        }
        None => String::from("--"),
    };
    text(
        p,
        Pos2::new(panel.left() + 40.0, panel.top() + 101.0),
        Align2::LEFT_CENTER,
        &when,
        13.0,
        Color32::BLACK,
        true,
        None,
    );
    text(
        p,
        Pos2::new(panel.left() + 14.0, panel.top() + 128.0),
        Align2::LEFT_CENTER,
        status,
        12.5,
        if ok { Color32::BLACK } else { hex(0xB3261E) },
        true,
        None,
    );

    // Navigation buttons.
    let n_alerts = app
        .core
        .data
        .as_ref()
        .map(|d| d.alert_list().len())
        .unwrap_or(0);
    let alerts = if n_alerts > 0 {
        format!("ALERTS ({n_alerts})")
    } else {
        "ALERTS".to_string()
    };
    let items = [
        (Tab::Overview, "OVERVIEW".to_string()),
        (Tab::Hourly, "HOURLY FORECAST".to_string()),
        (Tab::Daily, "DAILY FORECAST".to_string()),
        (Tab::Map, "RADAR & MAPS".to_string()),
        (Tab::Air, "AIR QUALITY".to_string()),
        (Tab::Alerts, alerts),
        (Tab::Events, "NATURAL EVENTS".to_string()),
    ];
    let mut y = panel.bottom() + 22.0;
    // Fit all buttons above the footer on short windows.
    let step = ((side.bottom() - 60.0 - y) / items.len() as f32).clamp(36.0, 46.0);
    for (tab, label) in items {
        let rr = Rect::from_min_size(
            Pos2::new(side.left() + 18.0, y),
            Vec2::new(SIDEBAR_W - 30.0, (step - 10.0).max(30.0)),
        );
        if nav_button(ui, p, rr, &label, app.tab == tab) {
            app.tab = tab;
        }
        y += step;
    }

    // Footer: update status / notices and data credit.
    let foot = side.bottom() - 16.0;
    let line = match (&app.core.notice, &app.core.data) {
        (Some((n, at)), _) if at.elapsed().as_secs() < 5 => n.clone(),
        (_, Some(d)) => {
            let age = ((util::now_unix() - d.fetched_unix) / 60.0).floor();
            if age < 1.0 {
                "Updated just now".to_string()
            } else {
                format!("Updated {age:.0} min ago")
            }
        }
        _ => String::new(),
    };
    text(
        p,
        Pos2::new(side.left() + 18.0, foot - 18.0),
        Align2::LEFT_CENTER,
        &draw::fit(p, &line, 12.0, true, SIDEBAR_W - 30.0),
        12.0,
        Color32::WHITE,
        true,
        None,
    );
    text(
        p,
        Pos2::new(side.left() + 18.0, foot),
        Align2::LEFT_CENTER,
        match &app.core.data {
            Some(d) if d.f.source == weather::api::Source::Nws => "Data: NWS · CAMS · NASA",
            _ => "Data: Open-Meteo · CAMS · NWS · NASA",
        },
        10.0,
        hex(0xB9CCF0),
        false,
        None,
    );
    let _ = th;
}

fn connection_icon(p: &egui::Painter, c: Pos2, ok: bool) {
    let col = if ok { hex(0x2EA043) } else { hex(0x9A9A9A) };
    let frame = Rect::from_center_size(c, Vec2::new(22.0, 16.0));
    p.rect_stroke(
        frame,
        draw::cr(2.0),
        Stroke::new(1.0_f32, hex(0x7A7A7A)),
        StrokeKind::Inside,
    );
    for (i, r) in [3.0, 6.0, 9.0].iter().enumerate() {
        let pts: Vec<Pos2> = (0..=8)
            .map(|k| {
                c + Vec2::new(0.0, 5.0) + Vec2::angled(PI * 1.25 + k as f32 / 8.0 * PI * 0.5) * *r
            })
            .collect();
        p.add(Shape::line(
            pts,
            Stroke::new(1.6_f32, if ok || i == 0 { col } else { hex(0xC8C8C8) }),
        ));
    }
    p.circle_filled(c + Vec2::new(0.0, 5.0), 1.5, col);
}

/// Glossy light-blue navigation button; selected ones turn orange-gold.
fn nav_button(ui: &mut Ui, p: &egui::Painter, r: Rect, label: &str, selected: bool) -> bool {
    let resp = ui.interact(r, Id::new(("desk-nav", label)), Sense::click());
    let hov = resp.hovered();
    p.rect_filled(r.expand(2.0), draw::cr(6.0), rgba(0xFFFFFF, 200));
    let stops: Vec<(f32, Color32)> = if selected {
        vec![
            (0.0, hex(0xFFE9A6)),
            (0.5, hex(0xFFD15A)),
            (0.5, hex(0xF8B735)),
            (1.0, hex(0xF29A1C)),
        ]
    } else if hov {
        vec![
            (0.0, hex(0xFFFFFF)),
            (0.5, hex(0xE8F1FF)),
            (0.5, hex(0xD3E4FB)),
            (1.0, hex(0xC1D7F6)),
        ]
    } else {
        vec![
            (0.0, hex(0xF6FAFF)),
            (0.5, hex(0xDEEAFB)),
            (0.5, hex(0xCADDF6)),
            (1.0, hex(0xB4CDF0)),
        ]
    };
    draw::rgrad(p, r, 5.0, &stops);
    p.rect_stroke(
        r,
        draw::cr(5.0),
        Stroke::new(
            1.0_f32,
            if selected {
                hex(0xC77A0A)
            } else {
                hex(0x8FB0DD)
            },
        ),
        StrokeKind::Inside,
    );
    let col = if selected {
        hex(0x5A2E00)
    } else {
        hex(0x1D3E93)
    };
    text(
        p,
        Pos2::new(r.left() + 14.0, r.center().y + 1.0),
        Align2::LEFT_CENTER,
        label,
        14.0,
        col,
        true,
        None,
    );
    if hov {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

// ------------------------------------------------------------------ header

/// Underlined blue text link with an orange square bullet. Returns clicked.
fn link(
    ui: &mut Ui,
    p: &egui::Painter,
    pos: Pos2,
    label: &str,
    size: f32,
    bullet: bool,
) -> (bool, Rect) {
    let x0 = if bullet { pos.x + 14.0 } else { pos.x };
    if bullet {
        p.rect_filled(
            Rect::from_center_size(Pos2::new(pos.x + 4.0, pos.y), Vec2::splat(7.0)),
            0,
            hex(0xF5A623),
        );
        p.rect_stroke(
            Rect::from_center_size(Pos2::new(pos.x + 4.0, pos.y), Vec2::splat(7.0)),
            0,
            Stroke::new(1.0_f32, hex(0xC77A0A)),
            StrokeKind::Inside,
        );
    }
    let tr = text(
        p,
        Pos2::new(x0, pos.y),
        Align2::LEFT_CENTER,
        label,
        size,
        LINK,
        false,
        None,
    );
    let resp = ui.interact(
        tr.expand(2.0),
        Id::new(("desk-link", label)),
        Sense::click(),
    );
    if resp.hovered() {
        p.line_segment(
            [tr.left_bottom(), tr.right_bottom()],
            Stroke::new(1.0_f32, LINK),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else {
        p.line_segment(
            [
                tr.left_bottom() + Vec2::new(0.0, 0.5),
                tr.right_bottom() + Vec2::new(0.0, 0.5),
            ],
            Stroke::new(1.0_f32, LINK.gamma_multiply(0.5)),
        );
    }
    (resp.clicked(), tr)
}

fn header_ui(app: &mut App, ui: &mut Ui, p: &egui::Painter, header: Rect, th: &Theme) {
    let ctx = ui.ctx().clone();
    let x = header.left() + 22.0;
    // Location heading with a green drop-down triangle opens the Places menu.
    let name = app
        .core
        .data
        .as_ref()
        .map(|d| d.loc.name.clone())
        .unwrap_or_else(|| "Choose a location".to_string());
    let name = draw::fit(p, &name, 23.0, false, header.width() - 420.0);
    let tri_c = Pos2::new(x + 8.0, header.top() + 32.0);
    p.add(Shape::convex_polygon(
        vec![
            tri_c + Vec2::new(-8.0, -6.0),
            tri_c + Vec2::new(8.0, -6.0),
            tri_c + Vec2::new(0.0, 7.0),
        ],
        hex(0x2EA043),
        Stroke::new(1.0_f32, hex(0x1E7A30)),
    ));
    let tr = text(
        p,
        Pos2::new(x + 24.0, header.top() + 32.0),
        Align2::LEFT_CENTER,
        &name,
        23.0,
        hex(0x3A5FC0),
        false,
        None,
    );
    let heading = Rect::from_min_max(
        Pos2::new(x - 2.0, tr.top() - 2.0),
        tr.max + Vec2::new(4.0, 2.0),
    );
    let hresp = ui.interact(heading, Id::new("desk-heading"), Sense::click());
    if hresp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if hresp.clicked() {
        app.places_menu = !app.places_menu;
        app.theme_menu = false;
    }
    glossary_zone_hint(heading);

    // Second row: links, or the search field while changing location.
    let ly = header.top() + 64.0;
    let mut field_rect =
        Rect::from_min_size(Pos2::new(x + 24.0, ly - 12.0), Vec2::new(260.0, 24.0));
    if app.desk_search {
        let resp = draw::text_field(
            ui,
            field_rect,
            th,
            &mut app.core.query,
            "City, ZIP code, or lat,lon",
        );
        if !resp.has_focus() && app.desk_search_focus {
            resp.request_focus();
            app.desk_search_focus = false;
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let go = Rect::from_min_size(
            Pos2::new(field_rect.right() + 6.0, field_rect.top()),
            Vec2::new(46.0, 24.0),
        );
        if draw::button(ui, go, Id::new("desk-go"), "Go", th, Btn::Go).clicked() || enter {
            let q = app.core.query.clone();
            app.core.fetch(app_core::Target::Query(q));
            app.desk_search = false;
        }
        let (cancel, _) = link(
            ui,
            p,
            Pos2::new(go.right() + 12.0, ly),
            "Cancel",
            12.5,
            false,
        );
        if cancel || ui.input(|i| i.key_pressed(Key::Escape)) {
            app.desk_search = false;
        }
    } else {
        let mut lx = x + 24.0;
        let (change, r1) = link(ui, p, Pos2::new(lx, ly), "Change Location", 11.5, true);
        if change {
            app.desk_search = true;
            app.desk_search_focus = true;
            app.core.query.clear();
            field_rect =
                Rect::from_min_size(Pos2::new(x + 24.0, ly - 12.0), Vec2::new(260.0, 24.0));
        }
        lx = r1.right() + 12.0;
        let (here, rh) = link(ui, p, Pos2::new(lx, ly), "My Location", 11.5, true);
        if here {
            app.core.locate(LocateFor::Weather);
        }
        crate::glossary::zone(rh, "my_location");
        lx = rh.right() + 12.0;
        if app.core.data.is_some() {
            let fav = if app.core.is_favorite() {
                "Remove Favorite"
            } else {
                "Save Favorite"
            };
            let (f, r2) = link(ui, p, Pos2::new(lx, ly), fav, 11.5, true);
            if f {
                app.core.toggle_favorite();
            }
            lx = r2.right() + 12.0;
            let (rf, r3) = link(ui, p, Pos2::new(lx, ly), "Refresh", 11.5, true);
            if rf {
                app.core.refresh();
            }
            lx = r3.right() + 12.0;
            let imp = app
                .core
                .settings
                .units
                .unwrap_or_else(|| app.core.data.as_ref().map(|d| d.imperial).unwrap_or(false));
            let (u, _) = link(
                ui,
                p,
                Pos2::new(lx, ly),
                if imp { "Show °C" } else { "Show °F" },
                11.5,
                true,
            );
            if u {
                app.core.settings.units = Some(!imp);
                app.core.settings.store(&mut app.core.cfg);
                app.core.save_cfg();
                app.core.refresh();
            }
        }
    }

    // Right side, inside the swoosh: settings and theme links.
    let rx = header.right() - 280.0;
    let prefs = if app.mac_platform {
        "Customize (Preferences)"
    } else {
        "Customize Desktop"
    };
    let (c, _) = link(
        ui,
        p,
        Pos2::new(rx, header.top() + 50.0),
        prefs,
        15.0,
        false,
    );
    if c {
        let cfg = app.core.cfg.clone();
        app.dialog.open_with(&app.core.settings, app.theme, &cfg, 0);
        app.places_menu = false;
        app.theme_menu = false;
    }
    let (t, tr2) = link(
        ui,
        p,
        Pos2::new(rx, header.top() + 72.0),
        &format!("Theme: {} ▾", app.th().name),
        12.0,
        false,
    );
    if t {
        app.theme_menu = !app.theme_menu;
        app.places_menu = false;
    }
    if app.theme_menu {
        theme_menu(app, &ctx, Pos2::new(tr2.left(), tr2.bottom() + 4.0), tr2);
    }
    if app.places_menu {
        places_menu(
            app,
            &ctx,
            Pos2::new(heading.left(), heading.bottom() + 4.0),
            heading,
        );
    }
    if let Some((msg, at)) = &app.core.error {
        if at.elapsed().as_secs() < 10 {
            balloon(
                &ctx,
                th,
                Pos2::new(field_rect.left() + 24.0, field_rect.bottom() + 4.0),
                msg,
            );
        }
    }
}

fn glossary_zone_hint(_r: Rect) {}

// -------------------------------------------------------------------- main

fn main_ui(app: &mut App, ui: &mut Ui, main: Rect, th: &Theme, now: f64) {
    let clock12 = app.core.clock12();
    if matches!(app.tab, Tab::Events | Tab::Map) {
        let events = app.tab == Tab::Events;
        let body = blue_panel(
            ui.painter(),
            main,
            if events {
                "Natural Events"
            } else {
                "Radar & Maps"
            },
        );
        if events {
            crate::events_tab(app, ui, body.shrink(10.0), th, now);
        } else {
            crate::map_tab(app, ui, body.shrink(1.0), th);
        }
        return;
    }
    let Some(d) = app.core.data.as_ref() else {
        let p = ui.painter_at(main);
        if app.core.loading_since.is_some() || app.core.is_locating() {
            let (head, body) = crate::loading_text(app);
            views::message(&p, main, th, head, body);
            let bar = Rect::from_center_size(
                Pos2::new(main.center().x, main.top() + 170.0),
                Vec2::new(260.0, 18.0),
            );
            draw::progress(&p, bar, th, now);
        } else {
            welcome(&p, main, th);
        }
        return;
    };
    if app.tab == Tab::Overview {
        overview(app, ui, main, th, clock12);
        return;
    }
    let title = match app.tab {
        Tab::Hourly => "Hourly Forecast",
        Tab::Daily => "Daily Forecast",
        Tab::Map => "Radar & Maps",
        Tab::Air => "Air Quality",
        _ => "Weather Alerts",
    };
    let body = blue_panel(ui.painter(), main, title);
    match app.tab {
        Tab::Hourly => views::hourly(ui, body.shrink(10.0), th, d, clock12),
        Tab::Daily => views::daily(ui, body.shrink(10.0), th, d, clock12),
        Tab::Air => views::air(ui, body.shrink(10.0), th, d),
        _ => views::alerts(ui, body.shrink(10.0), th, d, clock12),
    }
}

/// White panel with a blue gradient title bar; returns the body rect.
fn blue_panel(p: &egui::Painter, r: Rect, title: &str) -> Rect {
    p.rect_filled(
        r.translate(Vec2::new(0.0, 2.0)),
        draw::cr(7.0),
        rgba(0x000000, 25),
    );
    p.rect_filled(r, draw::cr(7.0), Color32::WHITE);
    let head = Rect::from_min_size(r.min, Vec2::new(r.width(), 36.0));
    draw::vgrad(
        p,
        head,
        [7.0, 7.0, 0.0, 0.0],
        &[
            (0.0, hex(0x5D8DE3)),
            (0.5, hex(0x3D74D6)),
            (1.0, hex(0x2156C0)),
        ],
    );
    let gl = Rect::from_min_max(
        head.min + Vec2::new(1.0, 1.0),
        Pos2::new(head.right() - 1.0, head.center().y),
    );
    draw::vgrad(
        p,
        gl,
        [6.0, 6.0, 0.0, 0.0],
        &[(0.0, rgba(0xFFFFFF, 90)), (1.0, rgba(0xFFFFFF, 10))],
    );
    text(
        p,
        Pos2::new(head.left() + 16.0, head.center().y),
        Align2::LEFT_CENTER,
        title,
        18.0,
        Color32::WHITE,
        true,
        Some(rgba(0x0B1F5C, 140)),
    );
    p.rect_stroke(
        r,
        draw::cr(7.0),
        Stroke::new(1.0_f32, hex(0x9DB8E6)),
        StrokeKind::Inside,
    );
    Rect::from_min_max(Pos2::new(r.left(), head.bottom()), r.max)
}

// ---------------------------------------------------------------- overview

fn fmt_temp(v: Option<f64>) -> String {
    views::temp(v)
}

fn overview(app: &mut App, ui: &mut Ui, main: Rect, th: &Theme, clock12: bool) {
    let Some(d) = app.core.data.as_ref() else {
        return;
    };
    let p = ui.painter_at(main);
    let f = &d.f;
    let c = &f.current;
    let imp = d.imperial;
    let unit = if imp { "F" } else { "C" };
    let wunit = if imp { "mph" } else { "km/h" };
    let is_day = c.is_day.unwrap_or(1.0) > 0.5;
    let gap = 14.0;
    let left_w = (main.width() * 0.6).floor();
    let left = Rect::from_min_size(main.min, Vec2::new(left_w, main.height()));
    let right = Rect::from_min_max(Pos2::new(left.right() + gap, main.top()), main.max);

    // ---- current conditions block
    let tr = text(
        &p,
        Pos2::new(left.left() + 2.0, left.top() - 2.0),
        Align2::LEFT_TOP,
        &format!("{}{unit}", fmt_temp(c.temperature_2m)),
        58.0,
        DEEP,
        true,
        None,
    );
    let cond = util::wmo(c.weather_code).0;
    let cr = text(
        &p,
        Pos2::new(left.left() + 4.0, tr.bottom() + 2.0),
        Align2::LEFT_TOP,
        cond,
        18.0,
        hex(0x3D6FD6),
        true,
        None,
    );
    glossary::term(&p, cr, glossary::wmo_key(c.weather_code), hex(0x3D6FD6));
    draw::weather_icon(
        &p,
        Pos2::new(left.left() + 74.0, left.top() + 156.0),
        104.0,
        c.weather_code,
        is_day,
    );

    let dx = left.left() + left_w * 0.5;
    let row = |y: f32, label: &str, value: String, key: &'static str, big: bool| {
        let size = if big { 15.0 } else { 13.5 };
        let lr = text(
            &p,
            Pos2::new(dx, y),
            Align2::LEFT_CENTER,
            label,
            size,
            Color32::BLACK,
            big,
            None,
        );
        glossary::term(&p, lr, key, Color32::BLACK);
        text(
            &p,
            Pos2::new(dx + if big { 104.0 } else { 90.0 }, y),
            Align2::LEFT_CENTER,
            &value,
            size,
            Color32::BLACK,
            big,
            None,
        );
    };
    row(
        left.top() + 12.0,
        "Feels Like",
        format!("{}{unit}", fmt_temp(c.apparent_temperature)),
        "feels",
        true,
    );
    row(
        left.top() + 33.0,
        "Humidity:",
        c.relative_humidity_2m
            .map(|h| format!("{h:.0}%"))
            .unwrap_or("--".into()),
        "humidity",
        false,
    );
    row(
        left.top() + 52.0,
        "UV Index:",
        c.uv_index
            .map(|u| format!("{u:.0} {}", util::uv_category(u)))
            .unwrap_or("--".into()),
        "uv",
        false,
    );
    let from = c
        .wind_direction_10m
        .map(|w| format!("From the {}", util::compass(w)))
        .unwrap_or_default();
    let wr = text(
        &p,
        Pos2::new(dx, left.top() + 80.0),
        Align2::LEFT_CENTER,
        &from,
        13.5,
        Color32::BLACK,
        false,
        None,
    );
    glossary::zone(wr, "wind");
    let cc = Pos2::new(dx + 70.0, left.top() + 158.0);
    compass(&p, cc, 52.0, c.wind_speed_10m, c.wind_direction_10m, wunit);
    glossary::zone(Rect::from_center_size(cc, Vec2::splat(110.0)), "wind");

    let (details, dr) = link(
        ui,
        &p,
        Pos2::new(left.left() + 24.0, left.top() + 226.0),
        "Current Weather Details",
        13.0,
        true,
    );
    if details {
        app.desk_panel = 0;
    }
    let _ = dr;

    // ---- forecast selector: orange strip, blue button band, header, columns
    let strip = Rect::from_min_size(
        Pos2::new(left.left(), left.top() + 246.0),
        Vec2::new(left_w, 26.0),
    );
    draw::vgrad(
        &p,
        strip,
        [6.0, 6.0, 0.0, 0.0],
        &[(0.0, hex(0xFFC24D)), (1.0, hex(0xF29A1C))],
    );
    text(
        &p,
        Pos2::new(strip.left() + 14.0, strip.center().y),
        Align2::LEFT_CENTER,
        "CHOOSE YOUR FORECAST",
        12.5,
        hex(0x3A2100),
        true,
        None,
    );
    let band = Rect::from_min_size(
        Pos2::new(left.left(), strip.bottom()),
        Vec2::new(left_w, 50.0),
    );
    draw::vgrad(
        &p,
        band,
        [0.0; 4],
        &[(0.0, hex(0x3A6FD8)), (1.0, hex(0x2558C2))],
    );
    let hours_view = app.desk_hours;
    let per_page = 3;
    let total = if hours_view {
        24
    } else {
        f.daily.time.len().saturating_sub(f.today_index())
    };
    let pages = total.div_ceil(per_page).max(1);
    if app.desk_page >= pages {
        app.desk_page = 0;
    }
    let arrow = |ui: &mut Ui, r: Rect, left_dir: bool, id: &str| -> bool {
        let resp = ui.interact(r, Id::new(id), Sense::click());
        draw::rgrad(
            &p,
            r,
            4.0,
            &[
                (0.0, hex(0xF4F8FF)),
                (
                    1.0,
                    if resp.hovered() {
                        hex(0xC9DDF8)
                    } else {
                        hex(0xB4CDF0)
                    },
                ),
            ],
        );
        p.rect_stroke(
            r,
            draw::cr(4.0),
            Stroke::new(1.0_f32, hex(0x1D3E93)),
            StrokeKind::Inside,
        );
        let cx = r.center();
        let s = 6.0;
        let pts = if left_dir {
            vec![
                cx + Vec2::new(-s * 0.7, 0.0),
                cx + Vec2::new(s * 0.6, -s),
                cx + Vec2::new(s * 0.6, s),
            ]
        } else {
            vec![
                cx + Vec2::new(s * 0.7, 0.0),
                cx + Vec2::new(-s * 0.6, -s),
                cx + Vec2::new(-s * 0.6, s),
            ]
        };
        p.add(Shape::convex_polygon(pts, hex(0x1D3E93), Stroke::NONE));
        resp.clicked()
    };
    if arrow(
        ui,
        Rect::from_min_size(band.min + Vec2::new(8.0, 9.0), Vec2::new(26.0, 32.0)),
        true,
        "desk-prev",
    ) {
        app.desk_page = (app.desk_page + pages - 1) % pages;
    }
    if arrow(
        ui,
        Rect::from_min_size(
            Pos2::new(band.right() - 34.0, band.top() + 9.0),
            Vec2::new(26.0, 32.0),
        ),
        false,
        "desk-next",
    ) {
        app.desk_page = (app.desk_page + 1) % pages;
    }
    let bw = 128.0;
    let bx = band.center().x - bw - 6.0;
    for (i, (label, hours)) in [("Next Hours", true), ("Next Days", false)]
        .into_iter()
        .enumerate()
    {
        let r = Rect::from_min_size(
            Pos2::new(bx + i as f32 * (bw + 12.0), band.top() + 9.0),
            Vec2::new(bw, 32.0),
        );
        let resp = ui.interact(r, Id::new(("desk-view", i)), Sense::click());
        let sel = app.desk_hours == hours;
        let s = if sel {
            vec![(0.0, hex(0xFFE9A6)), (1.0, hex(0xF5B02E))]
        } else if resp.hovered() {
            vec![(0.0, hex(0xFFFFFF)), (1.0, hex(0xD6E6FB))]
        } else {
            vec![(0.0, hex(0xF6FAFF)), (1.0, hex(0xC4D8F4))]
        };
        draw::rgrad(&p, r, 7.0, &s);
        p.rect_stroke(
            r,
            draw::cr(7.0),
            Stroke::new(1.0_f32, Color32::WHITE),
            StrokeKind::Inside,
        );
        text(
            &p,
            r.center(),
            Align2::CENTER_CENTER,
            label,
            13.5,
            hex(0x1D3E93),
            true,
            None,
        );
        if resp.clicked() && !sel {
            app.desk_hours = hours;
            app.desk_page = 0;
        }
    }
    let head = Rect::from_min_size(
        Pos2::new(left.left(), band.bottom() + 6.0),
        Vec2::new(left_w, 38.0),
    );
    draw::vgrad(
        &p,
        head,
        [0.0; 4],
        &[(0.0, hex(0x4F82DE)), (1.0, hex(0x2156C0))],
    );
    let title = if hours_view {
        "Hour-by-Hour Forecast"
    } else {
        "Extended Forecast"
    };
    text(
        &p,
        Pos2::new(head.left() + 16.0, head.center().y),
        Align2::LEFT_CENTER,
        title,
        19.0,
        Color32::WHITE,
        true,
        Some(rgba(0x0B1F5C, 140)),
    );
    let cards = Rect::from_min_max(
        Pos2::new(left.left(), head.bottom() + 6.0),
        Pos2::new(left.right(), left.bottom()),
    );
    forecast_columns(app, ui, &p, cards, th, per_page, pages, clock12);

    // ---- right column: gold feature panel, its tabs, and alerts box
    let gold_h = (right.height() * 0.5).clamp(250.0, 320.0);
    let gold = Rect::from_min_size(right.min, Vec2::new(right.width(), gold_h));
    gold_panel(app, ui, &p, gold, clock12);
    let tabs = Rect::from_min_size(
        Pos2::new(right.left(), gold.bottom() + 6.0),
        Vec2::new(right.width(), 30.0),
    );
    let names = ["RIGHT NOW", "SUN & MOON", "AIR QUALITY"];
    let tw = tabs.width() / names.len() as f32;
    for (i, n) in names.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(tabs.left() + i as f32 * tw, tabs.top()),
            Vec2::new(tw - 3.0, tabs.height()),
        );
        let resp = ui.interact(r, Id::new(("desk-ptab", i)), Sense::click());
        let sel = app.desk_panel == i;
        if sel {
            draw::rgrad(&p, r, 4.0, &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xEAF1FC))]);
            p.rect_stroke(
                r,
                draw::cr(4.0),
                Stroke::new(1.0_f32, hex(0x7FA0D8)),
                StrokeKind::Inside,
            );
        } else {
            draw::rgrad(
                &p,
                r,
                4.0,
                &[
                    (0.0, hex(0x7FA6EA)),
                    (
                        1.0,
                        if resp.hovered() {
                            hex(0x3D6FD6)
                        } else {
                            hex(0x2D5FC4)
                        },
                    ),
                ],
            );
        }
        text(
            &p,
            r.center(),
            Align2::CENTER_CENTER,
            n,
            12.0,
            if sel { hex(0x1D3E93) } else { Color32::WHITE },
            true,
            None,
        );
        if resp.clicked() {
            app.desk_panel = i;
        }
    }
    let alerts_box = Rect::from_min_max(Pos2::new(right.left(), tabs.bottom() + 12.0), right.max);
    if alerts_box.height() > 80.0 {
        if let Some(t) = alerts_panel(app, ui, &p, alerts_box, clock12) {
            app.tab = t;
        }
    }
}

/// Circular wind compass: blue ring, N/E/S/W, speed in the middle and a red
/// marker on the side the wind comes from.
fn compass(p: &egui::Painter, c: Pos2, r: f32, speed: Option<f64>, dir: Option<f64>, unit: &str) {
    p.circle_stroke(c, r + 6.0, Stroke::new(1.0_f32, hex(0xB0BDD0)));
    for (i, l) in ["N", "E", "S", "W"].iter().enumerate() {
        let a = -PI / 2.0 + i as f32 * PI / 2.0;
        text(
            p,
            c + Vec2::angled(a) * (r + 15.0),
            Align2::CENTER_CENTER,
            l,
            11.0,
            hex(0x555555),
            true,
            None,
        );
    }
    // Segmented ring
    for k in 0..24 {
        let a0 = k as f32 / 24.0 * 2.0 * PI;
        let a1 = a0 + 2.0 * PI / 24.0 * 0.8;
        let pts: Vec<Pos2> = (0..=4)
            .map(|i| c + Vec2::angled(a0 + (a1 - a0) * i as f32 / 4.0) * (r - 6.0))
            .collect();
        p.add(Shape::line(
            pts,
            Stroke::new(
                12.0_f32,
                if k % 2 == 0 {
                    hex(0x2B5FC4)
                } else {
                    hex(0x5A8CE0)
                },
            ),
        ));
    }
    draw::glossy_disc(p, c, r - 14.0, hex(0xD9E6F8), hex(0xFFFFFF));
    // Gold compass star
    for i in 0..4 {
        let a = -PI / 2.0 + i as f32 * PI / 2.0;
        let d = Vec2::angled(a);
        let n = Vec2::angled(a + PI / 2.0);
        p.add(Shape::convex_polygon(
            vec![c + d * (r - 2.0), c + n * 5.0, c - n * 5.0],
            hex(0xF5B32E),
            Stroke::new(0.5_f32, hex(0xB07800)),
        ));
    }
    p.circle_filled(c, r - 22.0, Color32::WHITE);
    let s = speed
        .map(|s| format!("{s:.0}"))
        .unwrap_or_else(|| "--".into());
    text(
        p,
        c + Vec2::new(0.0, -6.0),
        Align2::CENTER_CENTER,
        &s,
        20.0,
        DEEP,
        true,
        None,
    );
    text(
        p,
        c + Vec2::new(0.0, 11.0),
        Align2::CENTER_CENTER,
        unit,
        11.0,
        DEEP,
        false,
        None,
    );
    if let Some(w) = dir {
        // Meteorological direction: the marker sits where the wind comes from.
        let a = (w as f32).to_radians() - PI / 2.0;
        let d = Vec2::angled(a);
        let n = Vec2::angled(a + PI / 2.0);
        let tip = c + d * (r - 16.0);
        let base = c + d * (r + 2.0);
        p.add(Shape::convex_polygon(
            vec![tip, base + n * 7.0, base - n * 7.0],
            hex(0xD9342B),
            Stroke::new(1.0_f32, Color32::WHITE),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn forecast_columns(
    app: &mut App,
    ui: &mut Ui,
    p: &egui::Painter,
    area: Rect,
    _th: &Theme,
    per_page: usize,
    pages: usize,
    clock12: bool,
) {
    let Some(d) = app.core.data.as_ref() else {
        return;
    };
    let f = &d.f;
    let imp = d.imperial;
    let side_w = 24.0;
    let cols = Rect::from_min_max(
        area.min,
        Pos2::new(area.right() - side_w - 6.0, area.bottom()),
    );
    let gap = 8.0;
    let cw = (cols.width() - gap * (per_page as f32 - 1.0)) / per_page as f32;
    let start = app.desk_page * per_page;
    let rows_y = |r: Rect, k: usize| r.top() + 128.0 + k as f32 * 17.0;
    for k in 0..per_page {
        let r = Rect::from_min_size(
            Pos2::new(cols.left() + k as f32 * (cw + gap), cols.top()),
            Vec2::new(cw, cols.height()),
        );
        p.rect_filled(r, draw::cr(4.0), Color32::WHITE);
        p.rect_stroke(
            r,
            draw::cr(4.0),
            Stroke::new(1.0_f32, hex(0xB7CCEA)),
            StrokeKind::Inside,
        );
        let head = Rect::from_min_size(r.min + Vec2::splat(1.0), Vec2::new(r.width() - 2.0, 30.0));
        draw::vgrad(
            p,
            head,
            [3.0, 3.0, 0.0, 0.0],
            &[(0.0, hex(0xE4EEFB)), (1.0, hex(0xC9DBF4))],
        );
        let mut lines: Vec<(&str, String, &'static str)> = Vec::new();
        let (name, code, is_day) = if app.desk_hours {
            let i = f.hourly_start() + start + k;
            if i >= f.hourly.time.len() {
                continue;
            }
            lines.push(("Temp:", fmt_temp(at(&f.hourly.temperature_2m, i)), "temp"));
            lines.push((
                "Feels:",
                fmt_temp(at(&f.hourly.apparent_temperature, i)),
                "feels",
            ));
            lines.push((
                "Precip:",
                at(&f.hourly.precipitation_probability, i)
                    .map(|v| format!("{v:.0}%"))
                    .unwrap_or("--".into()),
                "pop",
            ));
            lines.push((
                "Wind:",
                at(&f.hourly.wind_speed_10m, i)
                    .map(|v| format!("{v:.0}{}", if imp { " mph" } else { " km/h" }))
                    .unwrap_or("--".into()),
                "wind",
            ));
            lines.push((
                "Humid:",
                at(&f.hourly.relative_humidity_2m, i)
                    .map(|v| format!("{v:.0}%"))
                    .unwrap_or("--".into()),
                "humidity",
            ));
            let label = if start + k == 0 {
                "Now".to_string()
            } else {
                util::fmt_hour(&f.hourly.time[i], clock12)
                    .trim()
                    .to_string()
            };
            (
                label,
                at(&f.hourly.weather_code, i),
                at(&f.hourly.is_day, i).unwrap_or(1.0) > 0.5,
            )
        } else {
            let i = f.today_index() + start + k;
            if i >= f.daily.time.len() {
                continue;
            }
            let dd = &f.daily;
            lines.push(("High:", fmt_temp(at(&dd.temperature_2m_max, i)), "hilo"));
            lines.push(("Low:", fmt_temp(at(&dd.temperature_2m_min, i)), "hilo"));
            lines.push((
                "Precip:",
                at(&dd.precipitation_probability_max, i)
                    .map(|v| format!("{v:.0}%"))
                    .unwrap_or("--".into()),
                "pop",
            ));
            let sun = |v: &Option<String>| {
                v.as_deref()
                    .map(|s| util::fmt_time(s, clock12).trim().to_string())
                    .unwrap_or("--".into())
            };
            lines.push(("Sunrise:", sun(dd.sunrise.get(i).unwrap_or(&None)), "sun"));
            lines.push(("Sunset:", sun(dd.sunset.get(i).unwrap_or(&None)), "sun"));
            let label = match start + k {
                0 => "Today".to_string(),
                1 => "Tomorrow".to_string(),
                _ => {
                    let day = util::fmt_day(&dd.time[i]);
                    let wd = day.split_whitespace().next().unwrap_or("");
                    match wd {
                        "Mon" => "Monday",
                        "Tue" => "Tuesday",
                        "Wed" => "Wednesday",
                        "Thu" => "Thursday",
                        "Fri" => "Friday",
                        "Sat" => "Saturday",
                        _ => "Sunday",
                    }
                    .to_string()
                }
            };
            (label, at(&dd.weather_code, i), true)
        };
        text(
            p,
            Pos2::new(head.left() + 10.0, head.center().y + 1.0),
            Align2::LEFT_CENTER,
            &draw::fit(p, &name, 16.0, false, cw - 16.0),
            16.0,
            hex(0x3F67B8),
            false,
            None,
        );
        let cond = util::wmo(code).0;
        let cr = text(
            p,
            Pos2::new(r.left() + 12.0, head.bottom() + 14.0),
            Align2::LEFT_CENTER,
            &draw::fit(p, cond, 12.5, true, cw - 20.0),
            12.5,
            hex(0x2A5DB8),
            true,
            None,
        );
        glossary::zone(cr, glossary::wmo_key(code));
        draw::weather_icon(
            p,
            Pos2::new(r.center().x, head.bottom() + 58.0),
            62.0,
            code,
            is_day,
        );
        for (j, (label, value, key)) in lines.iter().enumerate() {
            let y = rows_y(r, j);
            if y + 8.0 > r.bottom() {
                break;
            }
            let lr = text(
                p,
                Pos2::new(r.left() + 12.0, y),
                Align2::LEFT_CENTER,
                label,
                12.5,
                hex(0x333333),
                false,
                None,
            );
            glossary::zone(lr, key);
            let room = (r.right() - 12.0) - (lr.right() + 6.0);
            text(
                p,
                Pos2::new(r.right() - 12.0, y),
                Align2::RIGHT_CENTER,
                &draw::fit(p, value, 12.5, true, room),
                12.5,
                hex(0x111111),
                true,
                None,
            );
        }
    }
    // Vertical "next" tab on the right edge.
    let vt = Rect::from_min_max(Pos2::new(area.right() - side_w, area.top()), area.max);
    let resp = ui.interact(vt, Id::new("desk-vtab"), Sense::click());
    draw::vgrad(
        p,
        vt,
        [4.0; 4],
        &[
            (0.0, hex(0x5D8DE3)),
            (
                1.0,
                if resp.hovered() {
                    hex(0x3D74D6)
                } else {
                    hex(0x2156C0)
                },
            ),
        ],
    );
    let label = if app.desk_hours {
        format!("NEXT {per_page} HOURS")
    } else {
        format!("NEXT {per_page} DAYS")
    };
    let galley = p.layout_no_wrap(label, draw::font(11.0, true), hex(0xDDE8FA));
    let gw = galley.size().x;
    let origin = Pos2::new(
        vt.center().x - galley.size().y / 2.0,
        vt.center().y + gw / 2.0,
    );
    p.add(egui::epaint::TextShape::new(origin, galley, Color32::WHITE).with_angle(-PI / 2.0));
    for dy in [-1.0, 1.0] {
        let cy = if dy < 0.0 {
            vt.top() + 16.0
        } else {
            vt.bottom() - 16.0
        };
        let cx = vt.center().x;
        p.add(Shape::convex_polygon(
            vec![
                Pos2::new(cx + 4.0, cy),
                Pos2::new(cx - 3.0, cy - 5.0),
                Pos2::new(cx - 3.0, cy + 5.0),
            ],
            hex(0xF5A623),
            Stroke::NONE,
        ));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        app.desk_page = (app.desk_page + 1) % pages;
    }
}

/// Gold-framed feature panel showing details, sun & moon, or air quality.
fn gold_panel(app: &mut App, ui: &mut Ui, p: &egui::Painter, r: Rect, clock12: bool) {
    let Some(d) = app.core.data.as_ref() else {
        return;
    };
    let f = &d.f;
    let c = &f.current;
    let di = f.today_index();
    let imp = d.imperial;
    p.rect_filled(
        r.translate(Vec2::new(0.0, 2.0)),
        draw::cr(4.0),
        rgba(0x000000, 30),
    );
    draw::vgrad(
        p,
        r,
        [4.0; 4],
        &[(0.0, hex(0xF0CF5E)), (1.0, hex(0xDDAE2E))],
    );
    p.rect_stroke(
        r,
        draw::cr(4.0),
        Stroke::new(2.0_f32, hex(0xC9961C)),
        StrokeKind::Inside,
    );
    let titles = ["Right Now", "Sun & Moon", "Air Quality"];
    let tp = Pos2::new(r.left() + 16.0, r.top() + 22.0);
    p.add(Shape::convex_polygon(
        vec![
            tp + Vec2::new(-6.0, -7.0),
            tp + Vec2::new(6.0, 0.0),
            tp + Vec2::new(-6.0, 7.0),
        ],
        hex(0x1D3E93),
        Stroke::NONE,
    ));
    text(
        p,
        Pos2::new(r.left() + 28.0, r.top() + 22.0),
        Align2::LEFT_CENTER,
        titles[app.desk_panel.min(2)],
        18.0,
        hex(0x1D3E93),
        true,
        None,
    );
    let inner = Rect::from_min_max(
        Pos2::new(r.left() + 12.0, r.top() + 42.0),
        Pos2::new(r.right() - 12.0, r.bottom() - 34.0),
    );
    p.rect_filled(inner, draw::cr(3.0), Color32::WHITE);
    let band = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 24.0));
    draw::vgrad(
        p,
        band,
        [3.0, 3.0, 0.0, 0.0],
        &[(0.0, hex(0xD9F2D9)), (1.0, hex(0xC2E8C2))],
    );

    let rows: Vec<(&str, String)> = match app.desk_panel {
        0 => vec![
            (
                "Dew point",
                format!(
                    "{}{}",
                    fmt_temp(c.dew_point_2m),
                    if imp { "F" } else { "C" }
                ),
            ),
            (
                "Pressure",
                c.pressure_msl
                    .map(|v| {
                        if imp {
                            format!("{:.2} inHg", v * 0.02953)
                        } else {
                            format!("{v:.0} hPa")
                        }
                    })
                    .unwrap_or("--".into()),
            ),
            (
                "Visibility",
                c.visibility
                    .map(|v| {
                        if imp {
                            format!("{:.1} mi", v / 1609.344)
                        } else {
                            format!("{:.1} km", v / 1000.0)
                        }
                    })
                    .unwrap_or("--".into()),
            ),
            (
                "Cloud cover",
                c.cloud_cover
                    .map(|v| format!("{v:.0}%"))
                    .unwrap_or("--".into()),
            ),
            (
                "Gusts",
                c.wind_gusts_10m
                    .map(|v| format!("{v:.0} {}", if imp { "mph" } else { "km/h" }))
                    .unwrap_or("--".into()),
            ),
            (
                "Rain today",
                format!(
                    "{} · {}",
                    at(&f.daily.precipitation_probability_max, di)
                        .map(|v| format!("{v:.0}%"))
                        .unwrap_or("--".into()),
                    at(&f.daily.precipitation_sum, di)
                        .map(|v| if imp {
                            format!("{v:.2} in")
                        } else {
                            format!("{v:.1} mm")
                        })
                        .unwrap_or("--".into())
                ),
            ),
        ],
        1 => {
            let t = |v: Option<&Option<String>>| {
                v.cloned()
                    .flatten()
                    .map(|s| util::fmt_time(&s, clock12).trim().to_string())
                    .unwrap_or("--".into())
            };
            let (mname, _, illum) = util::moon_phase(util::now_unix());
            vec![
                ("Sunrise", t(f.daily.sunrise.get(di))),
                ("Sunset", t(f.daily.sunset.get(di))),
                (
                    "Daylight",
                    at(&f.daily.daylight_duration, di)
                        .map(util::fmt_duration)
                        .unwrap_or("--".into()),
                ),
                ("Moon", format!("{mname} ({:.0}%)", illum * 100.0)),
            ]
        }
        _ => match &d.aq {
            Ok(a) => {
                let u = |k: &str| a.current_units.get(k).cloned().unwrap_or_default();
                vec![
                    (
                        "US AQI",
                        a.current
                            .us_aqi
                            .map(|v| format!("{v:.0} {}", util::us_aqi_category(v)))
                            .unwrap_or("--".into()),
                    ),
                    (
                        "European AQI",
                        a.current
                            .european_aqi
                            .map(|v| format!("{v:.0} {}", util::eu_aqi_category(v)))
                            .unwrap_or("--".into()),
                    ),
                    (
                        "PM2.5",
                        a.current
                            .pm2_5
                            .map(|v| format!("{v:.1} {}", u("pm2_5")))
                            .unwrap_or("--".into()),
                    ),
                    (
                        "Ozone (O₃)",
                        a.current
                            .ozone
                            .map(|v| format!("{v:.0} {}", u("ozone")))
                            .unwrap_or("--".into()),
                    ),
                ]
            }
            Err(_) => vec![("Air quality", "unavailable".to_string())],
        },
    };
    let sub = match app.desk_panel {
        0 => "Current weather details",
        1 => "Today's sun and moon",
        _ => "Copernicus atmosphere data",
    };
    text(
        p,
        Pos2::new(band.left() + 10.0, band.center().y),
        Align2::LEFT_CENTER,
        sub,
        12.5,
        hex(0x1D5E2B),
        true,
        None,
    );
    let row_h = ((inner.height() - 34.0) / rows.len().max(1) as f32).min(24.0);
    for (k, (label, value)) in rows.iter().enumerate() {
        let y = band.bottom() + 6.0 + row_h * (k as f32 + 0.5);
        let lr = text(
            p,
            Pos2::new(inner.left() + 12.0, y),
            Align2::LEFT_CENTER,
            label,
            13.0,
            hex(0x1D3E93),
            false,
            None,
        );
        if let Some(key) = glossary::key_for_label(label).or(match *label {
            "US AQI" => Some("us_aqi"),
            "European AQI" => Some("eu_aqi"),
            _ => None,
        }) {
            glossary::term(p, lr, key, hex(0x1D3E93));
        }
        text(
            p,
            Pos2::new(inner.right() - 12.0, y),
            Align2::RIGHT_CENTER,
            &draw::fit(p, value, 13.0, true, inner.width() * 0.62),
            13.0,
            Color32::BLACK,
            true,
            None,
        );
        if *label == "Moon" {
            let phase = ((util::now_unix() - 947_182_440.0) / 86400.0).rem_euclid(29.530588853)
                / 29.530588853;
            draw::moon_phase_icon(p, Pos2::new(lr.right() + 14.0, y), 7.0, phase as f32);
        }
    }

    // ◀ Back / Next ▶ cycle the panel, like the original's controls.
    let by = r.bottom() - 17.0;
    let (back, _) = text_button(
        ui,
        p,
        Pos2::new(r.left() + 16.0, by),
        "◂ Back",
        "desk-back",
        Align2::LEFT_CENTER,
    );
    let (next, _) = text_button(
        ui,
        p,
        Pos2::new(r.right() - 16.0, by),
        "Next ▸",
        "desk-fwd",
        Align2::RIGHT_CENTER,
    );
    if back {
        app.desk_panel = (app.desk_panel + 2) % 3;
    }
    if next {
        app.desk_panel = (app.desk_panel + 1) % 3;
    }
}

fn text_button(
    ui: &mut Ui,
    p: &egui::Painter,
    pos: Pos2,
    label: &str,
    id: &str,
    align: Align2,
) -> (bool, Rect) {
    let r = text(p, pos, align, label, 15.0, hex(0x1D3E93), true, None);
    let resp = ui.interact(r.expand(3.0), Id::new(id), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        p.line_segment(
            [r.left_bottom(), r.right_bottom()],
            Stroke::new(1.0_f32, hex(0x1D3E93)),
        );
    }
    (resp.clicked(), r)
}

/// Lower-right box: active NWS alerts (click one to open the Alerts view).
fn alerts_panel(app: &App, ui: &mut Ui, p: &egui::Painter, r: Rect, clock12: bool) -> Option<Tab> {
    let d = app.core.data.as_ref()?;
    let body = blue_panel(p, r, "Weather Alerts");
    let mut y = body.top() + 18.0;
    let mut action = None;
    match &d.alerts {
        None => {
            text(
                p,
                Pos2::new(body.left() + 14.0, y),
                Align2::LEFT_CENTER,
                "Alerts are available for US locations.",
                12.5,
                hex(0x555555),
                false,
                None,
            );
        }
        Some(Err(_)) => {
            text(
                p,
                Pos2::new(body.left() + 14.0, y),
                Align2::LEFT_CENTER,
                "Alerts could not be loaded.",
                12.5,
                hex(0x555555),
                false,
                None,
            );
        }
        Some(Ok(list)) if list.is_empty() => {
            text(
                p,
                Pos2::new(body.left() + 14.0, y),
                Align2::LEFT_CENTER,
                "No active watches or warnings.",
                12.5,
                hex(0x1E7A30),
                true,
                None,
            );
        }
        Some(Ok(list)) => {
            for (i, a) in list.iter().enumerate() {
                if y + 10.0 > body.bottom() {
                    break;
                }
                let row = Rect::from_min_size(
                    Pos2::new(body.left() + 6.0, y - 11.0),
                    Vec2::new(body.width() - 12.0, 22.0),
                );
                let resp = ui.interact(row, Id::new(("desk-alert", i)), Sense::click());
                if resp.hovered() {
                    p.rect_filled(row, draw::cr(3.0), hex(0xE8F0FC));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                draw::warning_icon(p, Pos2::new(row.left() + 12.0, row.center().y), 15.0);
                let er = text(
                    p,
                    Pos2::new(row.left() + 26.0, row.center().y),
                    Align2::LEFT_CENTER,
                    &a.event,
                    12.5,
                    views::severity_color(a.severity.as_deref()),
                    true,
                    None,
                );
                glossary::zone(er, "alerts");
                if let Some(t) = a.ends.as_ref().or(a.expires.as_ref()) {
                    text(
                        p,
                        Pos2::new(row.right() - 6.0, row.center().y),
                        Align2::RIGHT_CENTER,
                        &format!("until {}", util::fmt_datetime(t, clock12)),
                        11.5,
                        hex(0x555555),
                        false,
                        None,
                    );
                }
                if resp.clicked() {
                    action = Some(Tab::Alerts);
                }
                y += 24.0;
            }
        }
    }
    let _ = Icon::Home;
    action
}
