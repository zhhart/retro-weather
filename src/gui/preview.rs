//! Small live drawings of the app in a theme, for the theme pickers.
//!
//! They use the same painting code as the real window (frames, buttons, tabs,
//! cards, icons, holiday scenes) with fixed sample weather, and do not react
//! to the mouse.

use crate::draw::{self, text, Btn, Caption, Icon};
use crate::icons::{self, with_icons};
use crate::settings::{dialog_frame, mac_dialog_frame};
use crate::theme::{self, hex, mix, rgba, Layout, Style, Theme};
use crate::views::{self, Data};
use eframe::egui::{
    self, Align2, Color32, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use weather::units::Units;
use weather::util;

pub struct Options {
    /// Draw the window the way the app looks on a Mac.
    pub mac: bool,
    pub units: Units,
    pub clock12: bool,
}

/// Sample days: name, weather code, high and low in °C, chance of rain.
const DAYS: [(&str, f64, f64, f64, u32); 6] = [
    ("Today", 2.0, 23.0, 13.0, 10),
    ("Fri", 61.0, 18.0, 12.0, 80),
    ("Sat", 95.0, 21.0, 14.0, 60),
    ("Sun", 0.0, 25.0, 15.0, 0),
    ("Mon", 3.0, 20.0, 12.0, 20),
    ("Tue", 80.0, 17.0, 11.0, 70),
];
const PLACE: &str = "Springfield";
const TITLE: &str = "Springfield - Retro Weather";

/// Weather icons shown under the preview: label, weather code, daytime.
const ICONS: [(&str, f64, bool); 8] = [
    ("Sunny", 0.0, true),
    ("Clear night", 0.0, false),
    ("Partly cloudy", 2.0, true),
    ("Cloudy", 3.0, true),
    ("Fog", 45.0, true),
    ("Rain", 63.0, true),
    ("Storms", 95.0, true),
    ("Snow", 73.0, true),
];

/// Draw the window preview into `r`.
pub fn window(ui: &mut Ui, r: Rect, th: &Theme, o: &Options) {
    with_icons(th.icons, || {
        ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(r.expand(8.0)));
            if th.id == theme::SYSTEM {
                system(ui, r, th, o);
            } else if th.layout == Layout::Desktop {
                desktop(ui, r, th, o);
            } else {
                standard(ui, r, th, o);
            }
            // Cover everything, so nothing underneath lights up or clicks.
            ui.interact(r, Id::new("preview-cover"), Sense::click());
        });
    });
}

/// Draw the weather icons of the theme on its own background into `r`.
pub fn icon_strip(ui: &mut Ui, r: Rect, th: &Theme) {
    let p = ui.painter_at(r);
    let rad = match th.style {
        Style::Classic => 0.0,
        _ => 5.0,
    };
    let back = match th.style {
        Style::Classic => vec![(0.0, th.face), (1.0, th.face)],
        Style::Broadcast => th.body.clone(),
        // Glass icons are pale; give them a little sky.
        _ if th.icons == theme::IconSet::Aero => {
            vec![(0.0, hex(0xB9D3EE)), (1.0, hex(0xE4EFFA))]
        }
        _ => th.page.clone(),
    };
    draw::vgrad(&p, r, [rad; 4], &back);
    if th.style == Style::Classic {
        draw::bevel(&p, r, false, th);
    } else {
        p.rect_stroke(
            r,
            draw::cr(rad),
            Stroke::new(1.0_f32, th.page_border),
            StrokeKind::Inside,
        );
    }
    // A narrow strip leaves out the fog, so the labels fit.
    let narrow = r.width() < 540.0;
    let shown: Vec<_> = ICONS.iter().filter(|i| !narrow || i.0 != "Fog").collect();
    let w = r.width() / shown.len() as f32;
    with_icons(th.icons, || {
        for (i, (label, code, day)) in shown.iter().enumerate() {
            let x = r.left() + (i as f32 + 0.5) * w;
            icons::weather_icon(
                &p,
                Pos2::new(x, r.top() + r.height() * 0.42),
                (r.height() * 0.62).min(w - 8.0),
                Some(*code),
                *day,
            );
            text(
                &p,
                Pos2::new(x, r.bottom() - 11.0),
                Align2::CENTER_CENTER,
                &draw::fit(&p, label, 10.5, false, w - 2.0),
                10.5,
                th.text,
                false,
                th.shadow,
            );
        }
    });
}

/// Rounded temperature in the chosen units, from °C.
fn deg(c: f64, u: Units) -> String {
    views::temp(Some(u.from_celsius(c)))
}

/// Toolbar + tabs layout, used by most themes.
fn standard(ui: &mut Ui, r: Rect, th: &Theme, o: &Options) {
    let id = Id::new("preview");
    let client = if o.mac || th.mac.is_some() {
        let (client, _) = mac_dialog_frame(ui, r, th, TITLE, id.with("close"));
        if th.mac != Some(theme::Mac::Platinum) {
            let glossy = !matches!(th.mac, Some(theme::Mac::Yosemite | theme::Mac::BigSur));
            for (i, kind) in [Caption::Min, Caption::Max].into_iter().enumerate() {
                let q = Rect::from_center_size(
                    Pos2::new(r.left() + 36.0 + i as f32 * 20.0, r.top() + 13.0),
                    Vec2::splat(13.0),
                );
                let grey = th.id == "mac-graphite";
                draw::traffic_light(ui.painter(), q, kind, glossy, grey, false, false);
            }
        }
        client
    } else {
        let sun = |p: &egui::Painter, c: Pos2| draw::weather_icon(p, c, 18.0, Some(2.0), true);
        let (client, _) = dialog_frame(ui, r, th, TITLE, sun, id.with("close"));
        // Minimize and maximize, left of the frame's close button.
        let (right, top, size, gap) = match th.style {
            Style::Classic => (r.right() - 27.0, r.top() + 7.0, Vec2::new(16.0, 14.0), 0.0),
            Style::Aero => (r.right() - 50.0, r.top() + 1.0, Vec2::new(26.0, 19.0), 0.0),
            _ => (r.right() - 28.0, r.top() + 3.5, Vec2::new(21.0, 21.0), 2.0),
        };
        for (i, kind) in [Caption::Max, Caption::Min].into_iter().enumerate() {
            let q = Rect::from_min_size(
                Pos2::new(right - (i as f32 + 1.0) * (size.x + gap) + gap, top),
                size,
            );
            draw::caption_button(ui, q, id.with(("cap", i)), kind, th);
        }
        client
    };
    let p = ui.painter().with_clip_rect(client);
    if th.mac.is_none() && !o.mac {
        // The frame is a dialog's; the main window has its own background.
        draw::vgrad(&p, client, [0.0; 4], &th.body);
    }
    let tc = if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    };

    // Toolbar
    let bar = Rect::from_min_size(client.min, Vec2::new(client.width(), 34.0));
    if th.mac.is_none() || th.mac == Some(theme::Mac::Platinum) {
        draw::vgrad(&p, bar, [0.0; 4], &th.toolbar);
    }
    p.line_segment(
        [bar.left_bottom(), bar.right_bottom()],
        Stroke::new(1.0_f32, rgba(0x000000, 50)),
    );
    let cy = bar.center().y;
    let lab = text(
        &p,
        Pos2::new(bar.left() + 10.0, cy),
        Align2::LEFT_CENTER,
        "Location:",
        12.5,
        tc,
        th.style == Style::Broadcast,
        th.shadow,
    );
    let field = Rect::from_min_size(
        Pos2::new(lab.right() + 8.0, cy - 12.0),
        Vec2::new((r.width() * 0.34).min(220.0), 24.0),
    );
    draw::field_frame(&p, field, false, th);
    text(
        &p,
        field.left_center() + Vec2::new(8.0, 0.0),
        Align2::LEFT_CENTER,
        PLACE,
        12.5,
        Color32::BLACK,
        false,
        None,
    );
    let mut x = field.right() + 6.0;
    let mut place = |w: f32| {
        let b = Rect::from_min_size(Pos2::new(x, cy - 12.0), Vec2::new(w, 24.0));
        x += w + 6.0;
        b
    };
    draw::button(ui, place(44.0), id.with("go"), "Go", th, Btn::Go);
    draw::icon_button(ui, place(28.0), id.with("star"), "", Icon::Star(true), th);
    draw::icon_button(ui, place(78.0), id.with("places"), "Places", Icon::Pin, th);
    let gear = Rect::from_min_size(
        Pos2::new(bar.right() - 38.0, cy - 12.0),
        Vec2::new(28.0, 24.0),
    );
    draw::icon_button(ui, gear, id.with("gear"), "", Icon::Gear, th);

    // Status bar or ticker
    let foot = Rect::from_min_max(Pos2::new(client.left(), client.bottom() - 20.0), client.max);
    let body = Rect::from_min_max(
        Pos2::new(client.left(), bar.bottom() + 1.0),
        Pos2::new(client.right(), foot.top()),
    );

    // Current conditions on the left
    let pane = Rect::from_min_size(body.min, Vec2::new(188.0, body.height()));
    draw::vgrad(&p, pane, [0.0; 4], &th.pane);
    let g = draw::group_box(&p, pane.shrink(8.0), "Current Conditions", th);
    draw::weather_icon(
        &p,
        Pos2::new(g.left() + 27.0, g.top() + 30.0),
        52.0,
        Some(2.0),
        true,
    );
    let tr = text(
        &p,
        Pos2::new(g.left() + 60.0, g.top() + 8.0),
        Align2::LEFT_TOP,
        &deg(22.0, o.units),
        29.0,
        th.pane_text,
        true,
        th.shadow,
    );
    text(
        &p,
        Pos2::new(tr.right() + 1.0, g.top() + 12.0),
        Align2::LEFT_TOP,
        o.units.temp_letter(),
        12.0,
        th.pane_dim,
        true,
        th.shadow,
    );
    let mut y = g.top() + 60.0;
    for (s, bold) in [
        ("Partly cloudy".to_string(), true),
        (
            format!("Wind {}", o.units.wind_text(o.units.wind_from_kmh(14.0))),
            false,
        ),
        ("Humidity 45%".to_string(), false),
    ] {
        if y + 14.0 > pane.bottom() - 8.0 {
            break;
        }
        text(
            &p,
            Pos2::new(g.left(), y),
            Align2::LEFT_TOP,
            &draw::fit(&p, &s, 11.5, bold, g.width()),
            11.5,
            if bold { th.pane_text } else { th.pane_dim },
            bold,
            th.shadow,
        );
        y += 16.0;
    }

    let main = Rect::from_min_max(
        Pos2::new(pane.right() + 8.0, body.top() + 6.0),
        body.max - Vec2::splat(8.0),
    );
    // Tabs and page
    let page = Rect::from_min_max(main.min + Vec2::new(0.0, 22.0), main.max);
    if th.style == Style::Broadcast {
        p.rect_filled(page, draw::cr(6.0), rgba(0x000000, 50));
    } else {
        draw::vgrad(&p, page, [0.0; 4], &th.page);
    }
    if th.style == Style::Classic {
        draw::bevel(&p, page, true, th);
    } else {
        p.rect_stroke(
            page,
            draw::cr(if th.style == Style::Broadcast {
                6.0
            } else {
                0.0
            }),
            Stroke::new(1.0_f32, th.page_border),
            StrokeKind::Inside,
        );
    }
    let mut x = main.left() + 4.0;
    for (i, name) in ["Overview", "Hourly", "Daily", "Map"].iter().enumerate() {
        let w = draw::text_width(&p, name, 12.5, true) + 22.0;
        let t = Rect::from_min_size(Pos2::new(x, main.top()), Vec2::new(w, 22.0));
        let t = if i == 0 {
            t.with_max_y(t.bottom() + 1.5)
        } else {
            t
        };
        draw::tab(ui, t, id.with(("tab", i)), name, i == 0, th);
        x += w + 1.0;
    }
    let inner = page.shrink(8.0);
    if let Layout::Scene(kind) = th.layout {
        scene(ui, inner, kind, th, o);
    } else {
        let n = 5;
        let w = (inner.width() - 6.0 * (n as f32 - 1.0)) / n as f32;
        for (i, d) in DAYS.iter().take(n).enumerate() {
            let c = Rect::from_min_size(
                Pos2::new(inner.left() + i as f32 * (w + 6.0), inner.top()),
                Vec2::new(w, inner.height()),
            );
            day_card(&p, c, th, d, o.units);
        }
    }

    // Footer
    if th.ticker {
        draw::vgrad(&p, foot, [0.0; 4], &th.ticker_bg);
        let l = Rect::from_min_size(foot.min, Vec2::new(116.0, foot.height()));
        text(
            &p,
            Pos2::new(l.right() + 12.0, foot.center().y),
            Align2::LEFT_CENTER,
            &format!(
                "Currently in {PLACE}: {}{} and partly cloudy   •   Rain likely Friday",
                deg(22.0, o.units),
                o.units.temp_letter()
            ),
            11.5,
            th.ticker_text,
            true,
            th.shadow,
        );
        draw::vgrad(&p, l, [0.0; 4], &th.ticker_label);
        text(
            &p,
            l.center(),
            Align2::CENTER_CENTER,
            "WEATHER UPDATE",
            10.5,
            Color32::WHITE,
            true,
            th.shadow,
        );
    } else {
        draw::vgrad(&p, foot, [0.0; 4], &th.status);
        text(
            &p,
            foot.left_center() + Vec2::new(10.0, 0.0),
            Align2::LEFT_CENTER,
            "Updated just now",
            11.0,
            th.status_text,
            false,
            th.shadow,
        );
    }
}

fn day_card(p: &egui::Painter, r: Rect, th: &Theme, d: &(&str, f64, f64, f64, u32), u: Units) {
    let (name, code, hi, lo, rain) = *d;
    draw::card(p, r, th, false);
    let head = Rect::from_min_size(r.min + Vec2::splat(1.0), Vec2::new(r.width() - 2.0, 20.0));
    let head_text = if th.style == Style::Classic {
        p.rect_filled(head, 0, th.accent);
        Color32::WHITE
    } else {
        draw::header_strip(p, head, th, [5.0, 5.0, 0.0, 0.0]);
        th.header_text
    };
    let cx = r.center().x;
    text(
        p,
        head.center(),
        Align2::CENTER_CENTER,
        name,
        12.0,
        head_text,
        true,
        th.shadow,
    );
    let left = r.bottom() - head.bottom();
    let size = (left - 44.0).clamp(24.0, 50.0);
    draw::weather_icon(
        p,
        Pos2::new(cx, head.bottom() + 5.0 + size / 2.0),
        size,
        Some(code),
        true,
    );
    let ty = head.bottom() + size + 16.0;
    text(
        p,
        Pos2::new(cx - 2.0, ty),
        Align2::RIGHT_CENTER,
        &deg(hi, u),
        15.0,
        th.warm,
        true,
        th.shadow,
    );
    text(
        p,
        Pos2::new(cx + 3.0, ty + 1.0),
        Align2::LEFT_CENTER,
        &deg(lo, u),
        12.0,
        th.cool,
        true,
        th.shadow,
    );
    if ty + 24.0 < r.bottom() {
        text(
            p,
            Pos2::new(cx, ty + 17.0),
            Align2::CENTER_CENTER,
            &format!("Rain {rain}%"),
            11.0,
            th.dim,
            false,
            th.shadow,
        );
    }
}

/// A still holiday scene: a snowy evening.
fn scene(ui: &mut Ui, r: Rect, kind: theme::Scene, th: &Theme, o: &Options) {
    let json = r#"{"latitude":40,"longitude":-90,"timezone":"UTC","current_units":{},
        "current":{"time":"2026-12-24T16:50","weather_code":71,"temperature_2m":-2,
            "is_day":1,"cloud_cover":70,"wind_speed_10m":10,"wind_direction_10m":290,
            "snowfall":0.2},
        "hourly":{"time":[]},
        "daily":{"time":["2026-12-24"],"sunrise":["2026-12-24T07:15"],
            "sunset":["2026-12-24T16:55"]}}"#;
    let Ok(mut f) = serde_json::from_str::<weather::api::Forecast>(json) else {
        return;
    };
    // The scenes follow the clock, so stop it at ten to five.
    f.utc_offset_seconds = 16 * 3600 + 50 * 60 - (util::now_unix() as i64).rem_euclid(86400);
    weather::units::convert(&mut f, Units::METRIC, o.units);
    let d = Data {
        loc: weather::location::Location {
            name: PLACE.into(),
            lat: 40.0,
            lon: -90.0,
            country_code: None,
        },
        units: o.units,
        f,
        aq: Err(String::new()),
        alerts: None,
        fetched_unix: 0.0,
    };
    crate::scene::show(ui, r, kind, Some(&d), 3.0, o.clock12, th.frame, None);
}

/// The navy sidebar layout of "Weather Desktop 2007".
fn desktop(ui: &mut Ui, r: Rect, th: &Theme, o: &Options) {
    let p = ui.painter().with_clip_rect(r);
    let navy = hex(0x1C3D96);
    let blue = hex(0x1D3E93);
    p.rect_filled(r, draw::cr(8.0), Color32::WHITE);
    let side = Rect::from_min_size(r.min, Vec2::new(128.0, r.height()));
    draw::vgrad(
        &p,
        side,
        [8.0, 0.0, 0.0, 8.0],
        &[(0.0, hex(0x2A4FB0)), (0.5, navy), (1.0, hex(0x13307D))],
    );
    // Logo block and navigation
    let logo = Rect::from_min_size(side.min + Vec2::new(8.0, 14.0), Vec2::new(112.0, 48.0));
    p.rect_filled(logo, draw::cr(7.0), Color32::WHITE);
    draw::weather_icon(
        &p,
        Pos2::new(logo.left() + 23.0, logo.center().y),
        36.0,
        Some(2.0),
        true,
    );
    text(
        &p,
        Pos2::new(logo.left() + 45.0, logo.center().y),
        Align2::LEFT_CENTER,
        "Weather",
        14.5,
        navy,
        true,
        None,
    );
    for (i, name) in ["Overview", "Hourly", "Daily", "Maps", "Alerts"]
        .iter()
        .enumerate()
    {
        let b = Rect::from_min_size(
            Pos2::new(side.left() + 8.0, logo.bottom() + 12.0 + i as f32 * 29.0),
            Vec2::new(112.0, 23.0),
        );
        if b.bottom() > r.bottom() - 6.0 {
            break;
        }
        p.rect_filled(b.expand(1.5), draw::cr(5.0), rgba(0xFFFFFF, 200));
        let (stops, col) = if i == 0 {
            (
                [
                    (0.0, hex(0xFFE9A6)),
                    (0.5, hex(0xFFD15A)),
                    (0.5, hex(0xF8B735)),
                    (1.0, hex(0xF29A1C)),
                ],
                hex(0x5A2E00),
            )
        } else {
            (
                [
                    (0.0, hex(0xF6FAFF)),
                    (0.5, hex(0xDEEAFB)),
                    (0.5, hex(0xCADDF6)),
                    (1.0, hex(0xB4CDF0)),
                ],
                blue,
            )
        };
        draw::rgrad(&p, b, 4.0, &stops);
        text(
            &p,
            b.left_center() + Vec2::new(9.0, 0.5),
            Align2::LEFT_CENTER,
            name,
            12.0,
            col,
            true,
            None,
        );
    }
    // Header with the light swoosh
    let head = Rect::from_min_max(
        Pos2::new(side.right(), r.top()),
        Pos2::new(r.right(), r.top() + 52.0),
    );
    draw::vgrad(
        &p,
        head,
        [0.0, 8.0, 0.0, 0.0],
        &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xF2F7FE))],
    );
    p.rect_filled(
        Rect::from_min_size(head.min, Vec2::new(head.width() - 6.0, 4.0)),
        0,
        navy,
    );
    let sx = head.right() - 180.0;
    p.add(Shape::convex_polygon(
        vec![
            Pos2::new(sx, head.top() + 4.0),
            Pos2::new(head.right() - 4.0, head.top() + 4.0),
            head.right_bottom(),
            Pos2::new(sx + 22.0, head.bottom()),
        ],
        hex(0xE3EEFB),
        Stroke::NONE,
    ));
    for seg in [
        [
            Pos2::new(sx, head.top() + 4.0),
            Pos2::new(sx + 22.0, head.bottom()),
        ],
        [head.left_bottom(), head.right_bottom()],
    ] {
        p.line_segment(seg, Stroke::new(2.0_f32, hex(0x2E62C9)));
    }
    let tri = Pos2::new(head.left() + 20.0, head.top() + 22.0);
    p.add(Shape::convex_polygon(
        vec![
            tri + Vec2::new(-6.0, -4.0),
            tri + Vec2::new(6.0, -4.0),
            tri + Vec2::new(0.0, 6.0),
        ],
        hex(0x2EA043),
        Stroke::NONE,
    ));
    text(
        &p,
        Pos2::new(head.left() + 32.0, head.top() + 21.0),
        Align2::LEFT_CENTER,
        PLACE,
        17.0,
        hex(0x3A5FC0),
        false,
        None,
    );
    text(
        &p,
        Pos2::new(head.left() + 32.0, head.top() + 40.0),
        Align2::LEFT_CENTER,
        "Change Location    My Location",
        10.5,
        hex(0x2B5FC4),
        false,
        None,
    );
    text(
        &p,
        Pos2::new(sx + 32.0, head.top() + 34.0),
        Align2::LEFT_CENTER,
        "Customize Desktop",
        11.5,
        hex(0x2B5FC4),
        false,
        None,
    );
    for (i, (kind, col)) in [
        (Caption::Close, 0xD9342B),
        (Caption::Max, 0x2EA043),
        (Caption::Min, 0x2E6FD6),
    ]
    .into_iter()
    .enumerate()
    {
        let (c, q) = if o.mac {
            // Traffic lights sit on the sidebar.
            let c = Pos2::new(r.left() + 13.0 + i as f32 * 14.0, r.top() + 8.0);
            (c, Rect::from_center_size(c, Vec2::splat(10.0)))
        } else {
            let c = Pos2::new(head.right() - 12.0 - i as f32 * 16.0, head.top() + 14.0);
            (c, Rect::NOTHING)
        };
        if o.mac {
            let kind = [Caption::Close, Caption::Min, Caption::Max][i];
            draw::traffic_light(&p, q, kind, true, false, false, false);
        } else {
            let _ = kind;
            draw::glossy_disc(
                &p,
                c,
                6.0,
                mix(hex(col), Color32::BLACK, 0.2),
                mix(hex(col), Color32::WHITE, 0.45),
            );
        }
    }

    // Conditions, day columns, gold panel
    let main = Rect::from_min_max(
        Pos2::new(side.right() + 10.0, head.bottom() + 8.0),
        r.max - Vec2::new(10.0, 8.0),
    );
    let gold = Rect::from_min_max(
        Pos2::new(main.right() - 142.0, main.top()),
        main.right_bottom(),
    );
    let u = o.units;
    let left_r = gold.left() - 10.0;
    draw::weather_icon(
        &p,
        Pos2::new(main.left() + 32.0, main.top() + 32.0),
        60.0,
        Some(2.0),
        true,
    );
    text(
        &p,
        Pos2::new(main.left() + 70.0, main.top() + 20.0),
        Align2::LEFT_CENTER,
        &format!("{}{}", deg(22.0, u), u.temp_letter()),
        32.0,
        hex(0x1B3A9A),
        true,
        None,
    );
    text(
        &p,
        Pos2::new(main.left() + 71.0, main.top() + 48.0),
        Align2::LEFT_CENTER,
        "Partly cloudy",
        13.0,
        hex(0x3D6FD6),
        true,
        None,
    );
    for (i, s) in [
        format!("Feels like {}", deg(22.0, u)),
        format!("Wind {}", u.wind_text(u.wind_from_kmh(14.0))),
        "Humidity 45%".to_string(),
    ]
    .iter()
    .enumerate()
    {
        text(
            &p,
            Pos2::new(main.left() + 176.0, main.top() + 12.0 + i as f32 * 18.0),
            Align2::LEFT_CENTER,
            s,
            11.5,
            Color32::BLACK,
            false,
            None,
        );
    }
    let strip = Rect::from_min_max(
        Pos2::new(main.left(), main.top() + 68.0),
        Pos2::new(left_r, main.top() + 86.0),
    );
    draw::vgrad(
        &p,
        strip,
        [5.0, 5.0, 0.0, 0.0],
        &[(0.0, hex(0xFFC24D)), (1.0, hex(0xF29A1C))],
    );
    text(
        &p,
        strip.left_center() + Vec2::new(9.0, 0.0),
        Align2::LEFT_CENTER,
        "CHOOSE YOUR FORECAST",
        10.5,
        hex(0x3A2100),
        true,
        None,
    );
    let cols = Rect::from_min_max(
        Pos2::new(main.left(), strip.bottom()),
        Pos2::new(left_r, main.bottom()),
    );
    draw::vgrad(
        &p,
        cols,
        [0.0, 0.0, 5.0, 5.0],
        &[(0.0, hex(0x3F6FD0)), (1.0, hex(0x1F479F))],
    );
    let n = 4;
    let w = (cols.width() - 6.0 * (n as f32 + 1.0)) / n as f32;
    for (i, (name, code, hi, lo, _)) in DAYS.iter().take(n).enumerate() {
        let c = Rect::from_min_size(
            Pos2::new(cols.left() + 6.0 + i as f32 * (w + 6.0), cols.top() + 6.0),
            Vec2::new(w, cols.height() - 12.0),
        );
        p.rect_filled(c, draw::cr(4.0), Color32::WHITE);
        text(
            &p,
            Pos2::new(c.center().x, c.top() + 10.0),
            Align2::CENTER_CENTER,
            name,
            11.5,
            blue,
            true,
            None,
        );
        let size = (c.height() - 42.0).clamp(22.0, 48.0);
        draw::weather_icon(
            &p,
            Pos2::new(c.center().x, c.top() + 21.0 + size / 2.0),
            size,
            Some(*code),
            true,
        );
        text(
            &p,
            Pos2::new(c.center().x, c.bottom() - 10.0),
            Align2::CENTER_CENTER,
            &format!("{} / {}", deg(*hi, u), deg(*lo, u)),
            11.5,
            Color32::BLACK,
            true,
            None,
        );
    }
    draw::vgrad(
        &p,
        gold,
        [4.0; 4],
        &[(0.0, hex(0xF0CF5E)), (1.0, hex(0xDDAE2E))],
    );
    text(
        &p,
        gold.min + Vec2::new(10.0, 13.0),
        Align2::LEFT_CENTER,
        "Right Now",
        13.0,
        blue,
        true,
        None,
    );
    let card = Rect::from_min_max(gold.min + Vec2::new(8.0, 25.0), gold.max - Vec2::splat(8.0));
    p.rect_filled(card, draw::cr(3.0), Color32::WHITE);
    for (i, (k, v)) in [
        ("Dew point", deg(9.0, u)),
        ("Pressure", u.pressure_text(1016.0)),
        ("Visibility", u.visibility_text(16000.0)),
        ("Clouds", "40%".to_string()),
        (
            "Sunrise",
            if o.clock12 { "6:12 AM" } else { "06:12" }.into(),
        ),
        ("Sunset", if o.clock12 { "8:04 PM" } else { "20:04" }.into()),
    ]
    .iter()
    .enumerate()
    {
        let y = card.top() + 11.0 + i as f32 * 19.0;
        if y + 9.0 > card.bottom() {
            break;
        }
        text(
            &p,
            Pos2::new(card.left() + 6.0, y),
            Align2::LEFT_CENTER,
            k,
            11.0,
            hex(0x555555),
            false,
            None,
        );
        text(
            &p,
            Pos2::new(card.right() - 6.0, y),
            Align2::RIGHT_CENTER,
            v,
            11.0,
            Color32::BLACK,
            true,
            None,
        );
    }
    p.rect_stroke(
        r,
        draw::cr(8.0),
        Stroke::new(1.0_f32, navy),
        StrokeKind::Inside,
    );
    let _ = th;
}

/// The native look: a plain modern window with a page list on the side.
fn system(ui: &mut Ui, r: Rect, th: &Theme, o: &Options) {
    let p = ui.painter().with_clip_rect(r.expand(8.0));
    let rad = 9.0;
    p.rect_filled(
        r.translate(Vec2::new(0.0, 3.0)),
        draw::cr(rad),
        rgba(0x000000, 50),
    );
    draw::vgrad(&p, r, [rad; 4], &th.body);
    let side = Rect::from_min_size(r.min, Vec2::new(140.0, r.height()));
    draw::vgrad(&p, side, [rad, 0.0, 0.0, rad], &th.pane);
    let line = Stroke::new(1.0_f32, mix(th.text, th.page[0].1, 0.85));
    p.line_segment([side.right_top(), side.right_bottom()], line);
    let say = |pos: Pos2, a: Align2, s: &str, size: f32, col: Color32, bold: bool| {
        text(&p, pos, a, s, size, col, bold, None)
    };
    let mut top = 14.0;
    if o.mac {
        for (i, kind) in [Caption::Close, Caption::Min, Caption::Max]
            .into_iter()
            .enumerate()
        {
            let q = Rect::from_center_size(
                Pos2::new(r.left() + 16.0 + i as f32 * 18.0, r.top() + 15.0),
                Vec2::splat(11.0),
            );
            draw::traffic_light(&p, q, kind, false, false, false, false);
        }
        top = 34.0;
    } else {
        let c = Pos2::new(r.right() - 20.0, r.top() + 16.0);
        if !cfg!(windows) {
            p.circle_filled(c, 10.0, mix(th.text, th.page[0].1, 0.88));
        }
        let s = 4.0;
        let ink = Stroke::new(1.2_f32, th.text);
        p.line_segment([c + Vec2::new(-s, -s), c + Vec2::new(s, s)], ink);
        p.line_segment([c + Vec2::new(s, -s), c + Vec2::new(-s, s)], ink);
        if cfg!(windows) {
            let b = c - Vec2::new(32.0, 0.0);
            p.rect_stroke(
                Rect::from_center_size(b, Vec2::splat(8.0)),
                1.0,
                ink,
                StrokeKind::Middle,
            );
            let m = c - Vec2::new(64.0, 0.0);
            p.line_segment([m - Vec2::new(s, 0.0), m + Vec2::new(s, 0.0)], ink);
        }
    }
    for (i, name) in [
        "Overview",
        "Hourly",
        "Daily",
        "Map",
        "Natural Events",
        "Settings",
    ]
    .iter()
    .enumerate()
    {
        let q = Rect::from_min_size(
            Pos2::new(side.left() + 8.0, side.top() + top + i as f32 * 28.0),
            Vec2::new(side.width() - 16.0, 25.0),
        );
        if i == 0 {
            p.rect_filled(q, draw::cr(6.0), mix(th.text, th.pane[0].1, 0.88));
            p.rect_filled(
                Rect::from_min_size(q.min + Vec2::new(0.0, 5.0), Vec2::new(3.0, 15.0)),
                draw::cr(1.5),
                th.accent,
            );
        }
        say(
            q.left_center() + Vec2::new(12.0, 0.0),
            Align2::LEFT_CENTER,
            name,
            12.0,
            th.text,
            false,
        );
    }
    let u = o.units;
    let main = Rect::from_min_max(
        Pos2::new(side.right() + 16.0, r.top() + 34.0),
        r.max - Vec2::splat(14.0),
    );
    say(
        Pos2::new(main.left(), r.top() + 17.0),
        Align2::LEFT_CENTER,
        PLACE,
        13.5,
        th.text,
        true,
    );
    let card = |q: Rect| {
        draw::vgrad(&p, q, [7.0; 4], &th.card);
        p.rect_stroke(
            q,
            draw::cr(7.0),
            Stroke::new(1.0_f32, th.card_border),
            StrokeKind::Inside,
        );
    };
    let hero = Rect::from_min_size(main.min, Vec2::new(main.width(), 78.0));
    card(hero);
    draw::weather_icon(
        &p,
        hero.left_center() + Vec2::new(42.0, 0.0),
        58.0,
        Some(2.0),
        true,
    );
    say(
        hero.min + Vec2::new(84.0, 27.0),
        Align2::LEFT_CENTER,
        &format!("{}{}", deg(22.0, u), u.temp_letter()),
        28.0,
        th.text,
        true,
    );
    say(
        hero.min + Vec2::new(85.0, 56.0),
        Align2::LEFT_CENTER,
        "Partly cloudy",
        12.0,
        th.dim,
        false,
    );
    for (i, (k, v)) in [
        ("Wind", u.wind_text(u.wind_from_kmh(14.0))),
        ("Pressure", u.pressure_text(1016.0)),
        ("Humidity", "45%".into()),
    ]
    .iter()
    .enumerate()
    {
        let y = hero.top() + 18.0 + i as f32 * 21.0;
        let x = hero.right() - 150.0;
        say(Pos2::new(x, y), Align2::LEFT_CENTER, k, 11.5, th.dim, false);
        say(
            Pos2::new(hero.right() - 12.0, y),
            Align2::RIGHT_CENTER,
            v,
            11.5,
            th.text,
            true,
        );
    }
    let row = Rect::from_min_max(Pos2::new(main.left(), hero.bottom() + 10.0), main.max);
    let n = 5;
    let w = (row.width() - 8.0 * (n as f32 - 1.0)) / n as f32;
    for (i, (name, code, hi, lo, _)) in DAYS.iter().take(n).enumerate() {
        let c = Rect::from_min_size(
            Pos2::new(row.left() + i as f32 * (w + 8.0), row.top()),
            Vec2::new(w, row.height()),
        );
        card(c);
        say(
            Pos2::new(c.center().x, c.top() + 13.0),
            Align2::CENTER_CENTER,
            name,
            11.5,
            th.dim,
            false,
        );
        let size = (c.height() - 50.0).clamp(24.0, 46.0);
        draw::weather_icon(
            &p,
            Pos2::new(c.center().x, c.top() + 26.0 + size / 2.0),
            size,
            Some(*code),
            true,
        );
        say(
            Pos2::new(c.center().x, c.bottom() - 13.0),
            Align2::CENTER_CENTER,
            &format!("{} / {}", deg(*hi, u), deg(*lo, u)),
            11.5,
            th.text,
            true,
        );
    }
    p.rect_stroke(
        r,
        draw::cr(rad),
        Stroke::new(1.0_f32, rgba(0x000000, 90)),
        StrokeKind::Inside,
    );
}
