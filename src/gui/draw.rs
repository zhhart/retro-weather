//! Hand-painted skeuomorphic primitives: gradients, bevels, glossy buttons,
//! tabs, group boxes, progress bars and vector weather icons.

pub use crate::icons::{
    draw_icon, error_icon, gauge, glossy_disc, info_icon, moon_phase_icon, star, warning_icon,
    weather_icon, wind_arrow, Icon,
};
use crate::theme::{hex, mix, rgba, Style, Theme};
use eframe::egui::{
    self, epaint::Mesh, Align2, Color32, CornerRadius, FontFamily, FontId, Id, Painter, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};
use std::f32::consts::PI;

pub fn font(size: f32, bold: bool) -> FontId {
    if bold {
        FontId::new(size, FontFamily::Name("bold".into()))
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

pub fn st(w: f32, c: Color32) -> Stroke {
    Stroke::new(w, c)
}

/// Windows 7 hot-tracking (hover) and pressed button gradients.
pub fn aero_hot() -> Vec<(f32, Color32)> {
    vec![
        (0.0, hex(0xEAF6FD)),
        (0.5, hex(0xD9F0FC)),
        (0.5, hex(0xBEE6FD)),
        (1.0, hex(0xA7D9F5)),
    ]
}
fn aero_pressed() -> Vec<(f32, Color32)> {
    vec![
        (0.0, hex(0xE5F4FC)),
        (0.5, hex(0xC4E5F6)),
        (0.5, hex(0x98D1EF)),
        (1.0, hex(0x68B3DB)),
    ]
}

pub fn cr(r: f32) -> CornerRadius {
    CornerRadius::same(r.clamp(0.0, 255.0) as u8)
}

fn sample(stops: &[(f32, Color32)], t: f32) -> Color32 {
    if stops.is_empty() {
        return Color32::TRANSPARENT;
    }
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t <= b.0 {
            let span = (b.0 - a.0).max(1e-6);
            return mix(a.1, b.1, (t - a.0) / span);
        }
    }
    stops[stops.len() - 1].1
}

fn corner_inset(r: f32, d: f32) -> f32 {
    if r <= 0.0 || d >= r {
        0.0
    } else {
        let k = r - d;
        r - (r * r - k * k).max(0.0).sqrt()
    }
}

/// Vertical multi-stop gradient with per-corner rounding [tl, tr, br, bl].
pub fn vgrad(p: &Painter, rect: Rect, r: [f32; 4], stops: &[(f32, Color32)]) {
    let h = rect.height();
    if h <= 0.0 || rect.width() <= 0.0 {
        return;
    }
    let r: [f32; 4] = r.map(|x| x.min(h / 2.0).min(rect.width() / 2.0));
    let rt = r[0].max(r[1]);
    let rb = r[2].max(r[3]);
    let steps = |rad: f32| (rad.ceil() as usize).max(1);
    // Sized up front: this runs hundreds of times per frame.
    let mut ys: Vec<f32> = Vec::with_capacity(steps(rt) + steps(rb) + stops.len() + 2);
    for i in 0..=steps(rt) {
        ys.push(rect.top() + rt * i as f32 / steps(rt) as f32);
    }
    for i in 0..=steps(rb) {
        ys.push(rect.bottom() - rb * i as f32 / steps(rb) as f32);
    }
    for &(t, _) in stops {
        ys.push(rect.top() + t.clamp(0.0, 1.0) * h);
    }
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.25);

    let mut mesh = mesh_with_capacity(ys.len() * 2, ys.len().saturating_sub(1) * 6);
    for (i, &y) in ys.iter().enumerate() {
        let dt = y - rect.top();
        let db = rect.bottom() - y;
        let l = corner_inset(r[0], dt).max(corner_inset(r[3], db));
        let rr = corner_inset(r[1], dt).max(corner_inset(r[2], db));
        let c = sample(stops, dt / h);
        mesh.colored_vertex(Pos2::new(rect.left() + l, y), c);
        mesh.colored_vertex(Pos2::new(rect.right() - rr, y), c);
        if i > 0 {
            let b = (i as u32) * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b, b + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// Horizontal gradient (no rounding).
pub fn hgrad(p: &Painter, rect: Rect, stops: &[(f32, Color32)]) {
    let mut mesh = mesh_with_capacity((stops.len() + 2) * 2, (stops.len() + 1) * 6);
    let mut xs: Vec<f32> = stops.iter().map(|s| s.0).collect();
    xs.insert(0, 0.0);
    xs.push(1.0);
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    xs.dedup();
    for (i, &t) in xs.iter().enumerate() {
        let x = rect.left() + t * rect.width();
        let c = sample(stops, t);
        mesh.colored_vertex(Pos2::new(x, rect.top()), c);
        mesh.colored_vertex(Pos2::new(x, rect.bottom()), c);
        if i > 0 {
            let b = (i as u32) * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b, b + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// A mesh with buffers allocated once at the right size.
pub fn mesh_with_capacity(vertices: usize, indices: usize) -> Mesh {
    Mesh {
        vertices: Vec::with_capacity(vertices),
        indices: Vec::with_capacity(indices),
        ..Default::default()
    }
}

pub fn rgrad(p: &Painter, rect: Rect, r: f32, stops: &[(f32, Color32)]) {
    vgrad(p, rect, [r; 4], stops);
}

/// Windows 95-style 3D bevel. `raised` false draws a sunken edge.
pub fn bevel(p: &Painter, rect: Rect, raised: bool, th: &Theme) {
    let (o_tl, o_br, i_tl, i_br) = if raised {
        (th.hi, th.dark, th.light, th.shade)
    } else {
        (th.shade, th.hi, th.dark, th.light)
    };
    let r = rect;
    let line = |a: Pos2, b: Pos2, c: Color32| p.line_segment([a, b], Stroke::new(1.0_f32, c));
    let (l, t, rr, b) = (
        r.left() + 0.5,
        r.top() + 0.5,
        r.right() - 0.5,
        r.bottom() - 0.5,
    );
    line(Pos2::new(l, b), Pos2::new(l, t), o_tl);
    line(Pos2::new(l, t), Pos2::new(rr, t), o_tl);
    line(Pos2::new(rr, t), Pos2::new(rr, b), o_br);
    line(Pos2::new(l, b), Pos2::new(rr + 0.5, b), o_br);
    let (l, t, rr, b) = (l + 1.0, t + 1.0, rr - 1.0, b - 1.0);
    line(Pos2::new(l, b), Pos2::new(l, t), i_tl);
    line(Pos2::new(l, t), Pos2::new(rr, t), i_tl);
    line(Pos2::new(rr, t), Pos2::new(rr, b), i_br);
    line(Pos2::new(l, b), Pos2::new(rr + 0.5, b), i_br);
}

/// Thin one-pixel sunken border used for status bar panes.
pub fn thin_sunken(p: &Painter, rect: Rect, th: &Theme) {
    let line = |a: Pos2, b: Pos2, c: Color32| p.line_segment([a, b], Stroke::new(1.0_f32, c));
    let (l, t, r, b) = (
        rect.left() + 0.5,
        rect.top() + 0.5,
        rect.right() - 0.5,
        rect.bottom() - 0.5,
    );
    line(Pos2::new(l, b), Pos2::new(l, t), th.shade);
    line(Pos2::new(l, t), Pos2::new(r, t), th.shade);
    line(Pos2::new(r, t), Pos2::new(r, b), th.hi);
    line(Pos2::new(l, b), Pos2::new(r, b), th.hi);
}

/// Text with optional drop shadow (broadcast themes).
pub fn text(
    p: &Painter,
    pos: Pos2,
    align: Align2,
    s: &str,
    size: f32,
    color: Color32,
    bold: bool,
    shadow: Option<Color32>,
) -> Rect {
    if let Some(sh) = shadow {
        let off = (size / 14.0).clamp(1.0, 3.0);
        p.text(pos + Vec2::splat(off), align, s, font(size, bold), sh);
    }
    p.text(pos, align, s, font(size, bold), color)
}

pub fn text_width(p: &Painter, s: &str, size: f32, bold: bool) -> f32 {
    p.layout_no_wrap(s.to_string(), font(size, bold), Color32::WHITE)
        .size()
        .x
}

/// Shorten `s` with an ellipsis so it fits in `max_w`.
pub fn fit(p: &Painter, s: &str, size: f32, bold: bool, max_w: f32) -> String {
    if text_width(p, s, size, bold) <= max_w {
        return s.to_string();
    }
    let mut chars: Vec<char> = s.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let t: String = chars.iter().collect::<String>() + "…";
        if text_width(p, &t, size, bold) <= max_w {
            return t;
        }
    }
    String::new()
}

// ------------------------------------------------------------------ buttons

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Normal,
    Go,
}

pub fn button(ui: &mut Ui, rect: Rect, id: Id, label: &str, th: &Theme, kind: Btn) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let (stops, border, tcol) = match kind {
        Btn::Normal => (&th.button, th.button_border, th.button_text),
        Btn::Go => (&th.go, th.go_border, th.go_text),
    };
    let mut off = Vec2::ZERO;
    if mac_button(p, rect, label, th, kind, hovered, pressed) {
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        return resp;
    }
    match th.style {
        Style::Classic => {
            p.rect_filled(rect, 0, th.face);
            if pressed {
                p.rect_stroke(rect, 0, Stroke::new(1.0_f32, th.dark), StrokeKind::Inside);
                bevel(p, rect.shrink(1.0), false, th);
                off = Vec2::new(1.0, 1.0);
            } else {
                bevel(p, rect, true, th);
            }
        }
        Style::Xp => {
            let s: Vec<(f32, Color32)> = if pressed {
                vec![
                    (0.0, hex(0xCDCAC3)),
                    (0.2, hex(0xE3E2DA)),
                    (1.0, hex(0xF0F0EA)),
                ]
            } else {
                stops.clone()
            };
            rgrad(p, rect.shrink(0.5), 3.0, &s);
            if hovered && !pressed {
                // XP's signature warm hover glow just inside the border.
                let inner = rect.shrink(1.5);
                p.rect_stroke(
                    inner,
                    cr(2.0),
                    Stroke::new(2.0_f32, mix(th.hot, Color32::WHITE, 0.25)),
                    StrokeKind::Inside,
                );
                p.line_segment(
                    [
                        Pos2::new(inner.left() + 2.0, inner.top() + 1.0),
                        Pos2::new(inner.right() - 2.0, inner.top() + 1.0),
                    ],
                    Stroke::new(1.0_f32, hex(0xFFF0CF)),
                );
            }
            // top gloss
            let gloss = Rect::from_min_max(
                rect.min + Vec2::new(2.0, 2.0),
                Pos2::new(rect.right() - 2.0, rect.center().y),
            );
            vgrad(
                p,
                gloss,
                [2.0, 2.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 90)), (1.0, rgba(0xFFFFFF, 0))],
            );
            p.rect_stroke(
                rect,
                cr(3.0),
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            );
            if pressed {
                off = Vec2::new(0.0, 1.0);
            }
        }
        Style::Aero => {
            let (s, b) = if pressed {
                (aero_pressed(), hex(0x2C628B))
            } else if hovered && kind == Btn::Normal {
                (aero_hot(), th.hot)
            } else if hovered {
                (
                    stops
                        .iter()
                        .map(|(t, c)| (*t, mix(*c, Color32::WHITE, 0.18)))
                        .collect(),
                    border,
                )
            } else {
                (stops.clone(), border)
            };
            rgrad(p, rect, 3.0, &s);
            p.rect_stroke(
                rect.shrink(1.0),
                cr(2.0),
                st(1.0, rgba(0xFFFFFF, 150)),
                StrokeKind::Inside,
            );
            p.rect_stroke(rect, cr(3.0), st(1.0, b), StrokeKind::Inside);
        }
        Style::Broadcast => {
            let s: Vec<(f32, Color32)> = if pressed {
                stops.iter().rev().map(|(t, c)| (1.0 - t, *c)).collect()
            } else {
                stops.clone()
            };
            rgrad(p, rect, 5.0, &s);
            let gloss = Rect::from_min_max(
                rect.min + Vec2::new(2.0, 1.5),
                Pos2::new(rect.right() - 2.0, rect.center().y),
            );
            vgrad(
                p,
                gloss,
                [4.0, 4.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 120)), (1.0, rgba(0xFFFFFF, 15))],
            );
            let b = if hovered { th.hot } else { border };
            p.rect_stroke(
                rect,
                cr(5.0),
                Stroke::new(if hovered { 2.0_f32 } else { 1.0_f32 }, b),
                StrokeKind::Inside,
            );
        }
    }
    text(
        p,
        rect.center() + off,
        Align2::CENTER_CENTER,
        label,
        12.5,
        tcol,
        kind == Btn::Go || th.style == Style::Broadcast,
        if th.style == Style::Broadcast
            || kind == Btn::Go && matches!(th.style, Style::Xp | Style::Aero)
        {
            Some(rgba(0x000000, 110))
        } else {
            None
        },
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

#[derive(Clone, Copy)]
pub enum Caption {
    Min,
    Max,
    Close,
}

/// Title bar caption buttons (minimise, maximise, close).
pub fn caption_button(ui: &mut Ui, rect: Rect, id: Id, kind: Caption, th: &Theme) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let hov = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    if mac_caption(p, rect, kind, th, hov, down) {
        return resp;
    }
    let glyph_col;
    let mut glyph_outline = None;
    match th.style {
        Style::Classic => {
            p.rect_filled(rect, 0, th.face);
            bevel(p, rect, !down, th);
            glyph_col = Color32::BLACK;
        }
        Style::Aero => {
            let mut s = match kind {
                Caption::Close => vec![
                    (0.0, hex(0xE9A99B)),
                    (0.5, hex(0xDD7A66)),
                    (0.5, hex(0xC9432B)),
                    (1.0, hex(0xD86A50)),
                ],
                _ => vec![
                    (0.0, rgba(0xFFFFFF, 150)),
                    (0.5, rgba(0xFFFFFF, 80)),
                    (0.5, rgba(0x000000, 25)),
                    (1.0, rgba(0xFFFFFF, 70)),
                ],
            };
            if hov {
                s = match kind {
                    Caption::Close => vec![
                        (0.0, hex(0xF4B8A8)),
                        (0.5, hex(0xEC7B5F)),
                        (0.5, hex(0xE0401E)),
                        (1.0, hex(0xF07A50)),
                    ],
                    _ => vec![
                        (0.0, rgba(0xE3F3FF, 230)),
                        (0.5, rgba(0xB7DFFF, 210)),
                        (0.5, rgba(0x6FB8F2, 210)),
                        (1.0, rgba(0xA9DCFF, 220)),
                    ],
                };
            }
            if down {
                s = s
                    .into_iter()
                    .map(|(t, col)| (t, mix(col, Color32::BLACK, 0.25)))
                    .collect();
            }
            let r = match kind {
                Caption::Close => CornerRadius {
                    nw: 0,
                    ne: 4,
                    sw: 0,
                    se: 4,
                },
                Caption::Min => CornerRadius {
                    nw: 4,
                    ne: 0,
                    sw: 4,
                    se: 0,
                },
                Caption::Max => CornerRadius::ZERO,
            };
            let rr = [r.nw as f32, r.ne as f32, r.se as f32, r.sw as f32];
            vgrad(p, rect, rr, &s);
            if hov && matches!(kind, Caption::Close) {
                // Red glow below the close button, as on Windows 7.
                p.rect_filled(rect.expand(2.0), cr(6.0), rgba(0xFF5A30, 50));
            }
            p.rect_stroke(
                rect.shrink(1.0),
                r,
                st(1.0, rgba(0xFFFFFF, 90)),
                StrokeKind::Inside,
            );
            p.rect_stroke(rect, r, st(1.0, rgba(0x000000, 120)), StrokeKind::Inside);
            glyph_col = Color32::WHITE;
            glyph_outline = Some(rgba(0x000000, 150));
        }
        _ => {
            let (a, b, c) = match (kind, th.style) {
                (Caption::Close, _) => (0xF0A08A, 0xD9542B, 0xB33A12),
                (_, Style::Broadcast) => (0x7FA6F5, 0x3D68D8, 0x1D3F9E),
                _ if th.id == "xp-silver" => (0xFFFFFF, 0xDCDCE6, 0xB9B8CC),
                _ if th.id == "xp-olive" => (0xD9E4BC, 0xA9BE80, 0x7F9658),
                _ => (0x7EB1FF, 0x2F74F5, 0x1A55D8),
            };
            let mut s = vec![(0.0, hex(a)), (0.45, hex(b)), (1.0, hex(c))];
            if hov {
                s = s
                    .into_iter()
                    .map(|(t, col)| (t, mix(col, Color32::WHITE, 0.22)))
                    .collect();
            }
            if down {
                s = s
                    .into_iter()
                    .map(|(t, col)| (t, mix(col, Color32::BLACK, 0.2)))
                    .collect();
            }
            rgrad(p, rect, 3.0, &s);
            let border = if th.id == "xp-silver" && !matches!(kind, Caption::Close) {
                hex(0x8B8AA6)
            } else {
                Color32::WHITE
            };
            p.rect_stroke(
                rect,
                cr(3.0),
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            );
            glyph_col = if th.id == "xp-silver" && !matches!(kind, Caption::Close) {
                hex(0x2A2A3A)
            } else {
                Color32::WHITE
            };
        }
    }
    let c = rect.center()
        + if down {
            Vec2::new(1.0, 1.0)
        } else {
            Vec2::ZERO
        };
    let s = rect.height() * 0.26;
    let w = if th.style == Style::Classic {
        1.6_f32
    } else {
        2.2_f32
    };
    let glyph = |col: Color32, extra: f32| match kind {
        Caption::Close => {
            p.line_segment(
                [c + Vec2::new(-s, -s), c + Vec2::new(s, s)],
                st(w + extra, col),
            );
            p.line_segment(
                [c + Vec2::new(s, -s), c + Vec2::new(-s, s)],
                st(w + extra, col),
            );
        }
        Caption::Min => {
            let y = c.y + s;
            p.line_segment(
                [Pos2::new(c.x - s, y), Pos2::new(c.x + s * 0.3, y)],
                st(w + 0.6 + extra, col),
            );
        }
        Caption::Max => {
            let r = Rect::from_center_size(c, Vec2::splat(s * 2.0));
            p.rect_stroke(r, 0, st(1.2 + extra, col), StrokeKind::Middle);
            p.line_segment(
                [
                    r.left_top() + Vec2::new(0.0, 1.0),
                    r.right_top() + Vec2::new(0.0, 1.0),
                ],
                st(2.0 + extra, col),
            );
        }
    };
    if let Some(o) = glyph_outline {
        glyph(o, 2.0);
    }
    glyph(glyph_col, 0.0);
    resp
}

// --------------------------------------------------------------------- tabs

pub fn tab(ui: &mut Ui, rect: Rect, id: Id, label: &str, selected: bool, th: &Theme) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let hov = resp.hovered();
    if mac_tab(p, rect, label, selected, hov, th) {
        if hov {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        return resp;
    }
    let r = if selected {
        rect.expand2(Vec2::new(2.0, 0.0))
            .with_min_y(rect.top() - 2.0)
    } else {
        rect
    };
    match th.style {
        Style::Classic => {
            p.rect_filled(r, 0, th.face);
            let line =
                |a: Pos2, b: Pos2, c: Color32| p.line_segment([a, b], Stroke::new(1.0_f32, c));
            line(
                Pos2::new(r.left() + 0.5, r.bottom()),
                Pos2::new(r.left() + 0.5, r.top() + 2.0),
                th.hi,
            );
            line(
                Pos2::new(r.left() + 2.0, r.top() + 0.5),
                Pos2::new(r.right() - 2.0, r.top() + 0.5),
                th.hi,
            );
            line(
                Pos2::new(r.right() - 1.5, r.top() + 2.0),
                Pos2::new(r.right() - 1.5, r.bottom()),
                th.shade,
            );
            line(
                Pos2::new(r.right() - 0.5, r.top() + 2.0),
                Pos2::new(r.right() - 0.5, r.bottom()),
                th.dark,
            );
        }
        Style::Xp => {
            vgrad(
                p,
                r,
                [3.0, 3.0, 0.0, 0.0],
                if selected { &th.tab_sel } else { &th.tab },
            );
            p.rect_stroke(
                r,
                CornerRadius {
                    nw: 3,
                    ne: 3,
                    sw: 0,
                    se: 0,
                },
                Stroke::new(1.0_f32, th.tab_border),
                StrokeKind::Inside,
            );
            if selected || hov {
                let top = Rect::from_min_size(
                    r.min + Vec2::new(1.0, 0.0),
                    Vec2::new(r.width() - 2.0, 3.0),
                );
                vgrad(
                    p,
                    top,
                    [2.0, 2.0, 0.0, 0.0],
                    &[(0.0, hex(0xE68B2C)), (1.0, th.tab_hot)],
                );
            }
        }
        Style::Aero => {
            let stops = if selected {
                th.tab_sel.clone()
            } else if hov {
                aero_hot()
            } else {
                th.tab.clone()
            };
            vgrad(p, r, [3.0, 3.0, 0.0, 0.0], &stops);
            let b = if hov && !selected {
                th.hot
            } else {
                th.tab_border
            };
            p.rect_stroke(
                r,
                CornerRadius {
                    nw: 3,
                    ne: 3,
                    sw: 0,
                    se: 0,
                },
                st(1.0, b),
                StrokeKind::Inside,
            );
            p.line_segment(
                [
                    r.left_top() + Vec2::new(3.0, 1.5),
                    r.right_top() + Vec2::new(-3.0, 1.5),
                ],
                st(1.0, rgba(0xFFFFFF, 200)),
            );
        }
        Style::Broadcast => {
            vgrad(
                p,
                r,
                [6.0, 6.0, 0.0, 0.0],
                if selected { &th.tab_sel } else { &th.tab },
            );
            let gloss = Rect::from_min_max(
                r.min + Vec2::new(2.0, 1.0),
                Pos2::new(r.right() - 2.0, r.center().y),
            );
            vgrad(
                p,
                gloss,
                [5.0, 5.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 110)), (1.0, rgba(0xFFFFFF, 10))],
            );
            p.rect_stroke(
                r,
                CornerRadius {
                    nw: 6,
                    ne: 6,
                    sw: 0,
                    se: 0,
                },
                Stroke::new(1.0_f32, if hov { th.hot } else { th.tab_border }),
                StrokeKind::Inside,
            );
        }
    }
    let col = if selected {
        th.tab_sel_text
    } else {
        th.tab_text
    };
    text(
        p,
        r.center() + Vec2::new(0.0, 1.0),
        Align2::CENTER_CENTER,
        label,
        12.5,
        col,
        selected || th.style == Style::Broadcast,
        th.shadow,
    );
    if hov {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

// --------------------------------------------------------------- group box

/// Draws a titled group box and returns its content rect.
pub fn group_box(p: &Painter, rect: Rect, title: &str, th: &Theme) -> Rect {
    if let Some(r) = mac_group(p, rect, title, th) {
        return r;
    }
    match th.style {
        Style::Classic => {
            let frame = Rect::from_min_max(rect.min + Vec2::new(0.0, 7.0), rect.max);
            let line =
                |a: Pos2, b: Pos2, c: Color32| p.line_segment([a, b], Stroke::new(1.0_f32, c));
            // Etched (groove) border: shadow line then highlight offset by 1.
            for (o, c) in [(0.0, th.shade), (1.0, th.hi)] {
                let r = Rect::from_min_max(
                    frame.min + Vec2::splat(o + 0.5),
                    frame.max - Vec2::splat(1.5 - o),
                );
                line(r.left_top(), r.right_top(), c);
                line(r.right_top(), r.right_bottom(), c);
                line(r.right_bottom(), r.left_bottom(), c);
                line(r.left_bottom(), r.left_top(), c);
            }
            let tw = text_width(p, title, 12.0, false);
            p.rect_filled(
                Rect::from_min_size(rect.min + Vec2::new(8.0, 0.0), Vec2::new(tw + 6.0, 15.0)),
                0,
                th.face,
            );
            text(
                p,
                rect.min + Vec2::new(11.0, 0.0),
                Align2::LEFT_TOP,
                title,
                12.0,
                th.text,
                false,
                None,
            );
            Rect::from_min_max(
                rect.min + Vec2::new(10.0, 22.0),
                rect.max - Vec2::new(10.0, 8.0),
            )
        }
        Style::Xp => {
            let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 25.0));
            let body = Rect::from_min_max(Pos2::new(rect.left(), head.bottom()), rect.max);
            vgrad(p, head, [5.0, 5.0, 0.0, 0.0], &th.group_head);
            vgrad(p, body, [0.0; 4], &th.group_body);
            p.rect_stroke(
                body,
                0,
                Stroke::new(1.0_f32, th.group_border),
                StrokeKind::Inside,
            );
            text(
                p,
                head.left_center() + Vec2::new(11.0, 0.0),
                Align2::LEFT_CENTER,
                title,
                12.5,
                th.group_head_text,
                true,
                None,
            );
            // Decorative collapse chevron, as on XP task panes.
            let c = Pos2::new(head.right() - 14.0, head.center().y);
            p.circle_filled(c, 8.0, Color32::WHITE);
            p.circle_stroke(
                c,
                8.0,
                Stroke::new(1.0_f32, mix(th.group_head_text, Color32::WHITE, 0.45)),
            );
            for dy in [-2.0, 2.0] {
                let y = c.y + dy;
                p.line_segment(
                    [Pos2::new(c.x - 3.0, y + 1.5), Pos2::new(c.x, y - 1.5)],
                    Stroke::new(1.4_f32, th.group_head_text),
                );
                p.line_segment(
                    [Pos2::new(c.x, y - 1.5), Pos2::new(c.x + 3.0, y + 1.5)],
                    Stroke::new(1.4_f32, th.group_head_text),
                );
            }
            body.shrink2(Vec2::new(12.0, 9.0))
        }
        Style::Aero => {
            p.rect_filled(
                rect.translate(Vec2::new(0.0, 2.0)),
                cr(6.0),
                rgba(0x000000, 18),
            );
            rgrad(p, rect, 5.0, &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xF5F8FD))]);
            p.rect_stroke(rect, cr(5.0), st(1.0, th.group_border), StrokeKind::Inside);
            text(
                p,
                rect.min + Vec2::new(11.0, 13.0),
                Align2::LEFT_CENTER,
                title,
                13.5,
                th.group_head_text,
                false,
                None,
            );
            let ly = rect.top() + 26.0;
            hgrad(
                p,
                Rect::from_min_max(
                    Pos2::new(rect.left() + 8.0, ly),
                    Pos2::new(rect.right() - 8.0, ly + 1.0),
                ),
                &[(0.0, hex(0xB9CDE5)), (1.0, rgba(0xB9CDE5, 0))],
            );
            Rect::from_min_max(
                rect.min + Vec2::new(12.0, 34.0),
                rect.max - Vec2::new(12.0, 8.0),
            )
        }
        Style::Broadcast => {
            let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 26.0));
            let body = Rect::from_min_max(Pos2::new(rect.left(), head.bottom()), rect.max);
            // drop shadow
            rgrad(
                p,
                rect.translate(Vec2::new(3.0, 4.0)),
                8.0,
                &[(0.0, rgba(0x000000, 70)), (1.0, rgba(0x000000, 90))],
            );
            vgrad(p, body, [0.0, 0.0, 8.0, 8.0], &th.group_body);
            vgrad(p, head, [8.0, 8.0, 0.0, 0.0], &th.group_head);
            let gloss = Rect::from_min_max(
                head.min + Vec2::new(2.0, 1.0),
                Pos2::new(head.right() - 2.0, head.center().y),
            );
            vgrad(
                p,
                gloss,
                [7.0, 7.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 130)), (1.0, rgba(0xFFFFFF, 20))],
            );
            p.rect_stroke(
                rect,
                cr(8.0),
                Stroke::new(1.0_f32, th.group_border),
                StrokeKind::Inside,
            );
            text(
                p,
                head.left_center() + Vec2::new(11.0, 0.0),
                Align2::LEFT_CENTER,
                title,
                13.5,
                th.group_head_text,
                true,
                th.shadow,
            );
            body.shrink2(Vec2::new(12.0, 9.0))
        }
    }
}

/// Generic content card (forecast tiles).
pub fn card(p: &Painter, rect: Rect, th: &Theme, highlight: bool) {
    if mac_card(p, rect, th, highlight) {
        return;
    }
    match th.style {
        Style::Classic => {
            p.rect_filled(rect, 0, th.card[0].1);
            bevel(p, rect, false, th);
        }
        Style::Xp => {
            rgrad(p, rect, 6.0, &th.card);
            let gloss = Rect::from_min_max(
                rect.min + Vec2::splat(1.5),
                Pos2::new(rect.right() - 1.5, rect.top() + rect.height() * 0.35),
            );
            vgrad(
                p,
                gloss,
                [5.0, 5.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 160)), (1.0, rgba(0xFFFFFF, 0))],
            );
            let b = if highlight { th.hot } else { th.card_border };
            p.rect_stroke(
                rect,
                cr(6.0),
                Stroke::new(if highlight { 2.0_f32 } else { 1.0_f32 }, b),
                StrokeKind::Inside,
            );
        }
        Style::Aero => {
            p.rect_filled(
                rect.translate(Vec2::new(0.0, 1.5)),
                cr(6.0),
                rgba(0x000000, 22),
            );
            rgrad(p, rect, 5.0, &th.card);
            let gloss = Rect::from_min_max(
                rect.min + Vec2::splat(1.0),
                Pos2::new(rect.right() - 1.0, rect.top() + rect.height() * 0.45),
            );
            vgrad(
                p,
                gloss,
                [4.0, 4.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 200)), (1.0, rgba(0xFFFFFF, 0))],
            );
            if highlight {
                p.rect_stroke(
                    rect.expand(1.0),
                    cr(6.0),
                    st(2.0, rgba(0x3C7FB1, 70)),
                    StrokeKind::Inside,
                );
            }
            p.rect_stroke(
                rect,
                cr(5.0),
                st(1.0, if highlight { th.hot } else { th.card_border }),
                StrokeKind::Inside,
            );
        }
        Style::Broadcast => {
            rgrad(p, rect, 7.0, &th.card);
            let gloss = Rect::from_min_max(
                rect.min + Vec2::splat(1.5),
                Pos2::new(rect.right() - 1.5, rect.top() + rect.height() * 0.3),
            );
            vgrad(
                p,
                gloss,
                [6.0, 6.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 70)), (1.0, rgba(0xFFFFFF, 0))],
            );
            let b = if highlight { th.hot } else { th.card_border };
            p.rect_stroke(
                rect,
                cr(7.0),
                Stroke::new(if highlight { 2.0_f32 } else { 1.0_f32 }, b),
                StrokeKind::Inside,
            );
        }
    }
}

/// Section header strip (list headers, card headers).
pub fn header_strip(p: &Painter, rect: Rect, th: &Theme, r: [f32; 4]) {
    match th.style {
        Style::Classic => {
            p.rect_filled(rect, 0, th.face);
            bevel(p, rect, true, th);
        }
        _ => {
            vgrad(p, rect, r, &th.header_row);
            if th.style == Style::Broadcast {
                let gloss = Rect::from_min_max(
                    rect.min + Vec2::new(1.0, 1.0),
                    Pos2::new(rect.right() - 1.0, rect.center().y),
                );
                vgrad(
                    p,
                    gloss,
                    [r[0], r[1], 0.0, 0.0],
                    &[(0.0, rgba(0xFFFFFF, 110)), (1.0, rgba(0xFFFFFF, 10))],
                );
            }
        }
    }
}

/// XP / classic segmented progress bar with an animated marquee.
pub fn progress(p: &Painter, rect: Rect, th: &Theme, t: f64) {
    if mac_progress(p, rect, th, t) {
        return;
    }
    if th.style == Style::Aero {
        rgrad(
            p,
            rect,
            2.0,
            &[
                (0.0, hex(0xF3F3F3)),
                (0.5, hex(0xE6E6E6)),
                (1.0, hex(0xDADADA)),
            ],
        );
        p.rect_stroke(rect, cr(2.0), st(1.0, hex(0xB2B2B2)), StrokeKind::Inside);
        let inner = rect.shrink(1.5);
        let pc = p.with_clip_rect(inner);
        let band = inner.width() * 0.35;
        let x = inner.left() - band + ((t * 0.6).fract() as f32) * (inner.width() + band);
        let b = Rect::from_min_size(Pos2::new(x, inner.top()), Vec2::new(band, inner.height()));
        let g = th.progress;
        vgrad(
            &pc,
            b,
            [1.0; 4],
            &[
                (0.0, mix(g, Color32::WHITE, 0.55)),
                (0.45, mix(g, Color32::WHITE, 0.15)),
                (0.5, g),
                (1.0, mix(g, Color32::WHITE, 0.3)),
            ],
        );
        // Moving glint
        hgrad(
            &pc,
            b,
            &[
                (0.0, rgba(0xFFFFFF, 0)),
                (0.5, rgba(0xFFFFFF, 110)),
                (1.0, rgba(0xFFFFFF, 0)),
            ],
        );
        return;
    }
    match th.style {
        Style::Classic => {
            p.rect_filled(rect, 0, th.face);
            bevel(p, rect, false, th);
        }
        _ => {
            rgrad(p, rect, 3.0, &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xE6E6E0))]);
            p.rect_stroke(
                rect,
                cr(3.0),
                Stroke::new(1.0_f32, hex(0x686868)),
                StrokeKind::Inside,
            );
        }
    }
    let inner = rect.shrink(3.0);
    let block_w = 8.0;
    let gap = 2.0;
    let n = 5;
    let span = inner.width() + (block_w + gap) * n as f32;
    let start = ((t * 90.0) as f32 % span) - (block_w + gap) * n as f32;
    let pc = p.with_clip_rect(inner);
    for i in 0..n {
        let x = inner.left() + start + i as f32 * (block_w + gap);
        let b = Rect::from_min_size(
            Pos2::new(x, inner.top()),
            Vec2::new(block_w, inner.height()),
        );
        if th.style == Style::Classic {
            pc.rect_filled(b, 0, th.progress);
        } else {
            vgrad(
                &pc,
                b,
                [1.0; 4],
                &[
                    (0.0, mix(th.progress, Color32::WHITE, 0.6)),
                    (0.5, th.progress),
                    (1.0, mix(th.progress, Color32::BLACK, 0.2)),
                ],
            );
        }
    }
}

// ------------------------------------------------------------ form controls

fn control_text(th: &Theme) -> Color32 {
    if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    }
}

/// Checkbox with label; returns true when toggled.
pub fn checkbox(ui: &mut Ui, pos: Pos2, id: Id, label: &str, value: &mut bool, th: &Theme) -> bool {
    let p = ui.painter().clone();
    let tw = text_width(&p, label, 12.5, false);
    let row = Rect::from_min_size(pos, Vec2::new(tw + 24.0, 18.0));
    let resp = ui.interact(row, id, Sense::click());
    let b = Rect::from_min_size(Pos2::new(pos.x, pos.y + 2.5), Vec2::splat(13.0));
    let hov = resp.hovered();
    if mac_checkbox(&p, b, *value, hov, th) {
        text(
            &p,
            Pos2::new(b.right() + 7.0, b.center().y),
            Align2::LEFT_CENTER,
            label,
            12.5,
            control_text(th),
            false,
            th.shadow,
        );
        if resp.clicked() {
            *value = !*value;
            return true;
        }
        return false;
    }
    match th.style {
        Style::Classic => {
            p.rect_filled(
                b,
                0,
                if resp.is_pointer_button_down_on() {
                    th.face
                } else {
                    Color32::WHITE
                },
            );
            bevel(&p, b, false, th);
        }
        Style::Xp => {
            vgrad(
                &p,
                b,
                [0.0; 4],
                &[(0.0, hex(0xDCDCD7)), (1.0, hex(0xFFFFFF))],
            );
            if hov {
                p.rect_stroke(
                    b.shrink(1.0),
                    0,
                    Stroke::new(2.0_f32, hex(0xF8B330)),
                    StrokeKind::Inside,
                );
            }
            p.rect_stroke(
                b,
                0,
                Stroke::new(1.0_f32, hex(0x1C5180)),
                StrokeKind::Inside,
            );
        }
        Style::Broadcast => {
            rgrad(&p, b, 3.0, &[(0.0, hex(0x7FA6F5)), (1.0, hex(0x1D3F9E))]);
            p.rect_stroke(
                b,
                cr(3.0),
                Stroke::new(1.0_f32, if hov { th.hot } else { Color32::WHITE }),
                StrokeKind::Inside,
            );
        }
        Style::Aero => {
            p.rect_filled(b, cr(1.0), Color32::WHITE);
            let inner = b.shrink(2.0);
            let g = if hov {
                vec![(0.0, hex(0xB1DFFD)), (1.0, hex(0xE9F7FE))]
            } else {
                vec![(0.0, hex(0xCBCFD5)), (1.0, hex(0xF6F6F6))]
            };
            vgrad(&p, inner, [0.0; 4], &g);
            p.rect_stroke(
                b,
                cr(1.0),
                st(1.0, if hov { th.hot } else { hex(0x8E8F8F) }),
                StrokeKind::Inside,
            );
        }
    }
    if *value {
        let col = match th.style {
            Style::Classic => Color32::BLACK,
            Style::Xp => hex(0x21A121),
            Style::Broadcast => th.accent,
            Style::Aero => hex(0x4A5F97),
        };
        let pts = vec![
            b.left_top() + Vec2::new(3.0, 6.5),
            b.left_top() + Vec2::new(5.5, 9.5),
            b.left_top() + Vec2::new(10.0, 3.5),
        ];
        p.add(Shape::line(pts, Stroke::new(2.2_f32, col)));
    }
    text(
        &p,
        Pos2::new(b.right() + 7.0, b.center().y),
        Align2::LEFT_CENTER,
        label,
        12.5,
        control_text(th),
        false,
        th.shadow,
    );
    if resp.clicked() {
        *value = !*value;
        return true;
    }
    false
}

/// Radio button with label; returns true when clicked.
pub fn radio(ui: &mut Ui, pos: Pos2, id: Id, label: &str, selected: bool, th: &Theme) -> bool {
    let p = ui.painter().clone();
    let tw = text_width(&p, label, 12.5, false);
    let row = Rect::from_min_size(pos, Vec2::new(tw + 24.0, 18.0));
    let resp = ui.interact(row, id, Sense::click());
    let c = Pos2::new(pos.x + 6.5, pos.y + 9.0);
    let hov = resp.hovered();
    if mac_radio(&p, c, selected, hov, th) {
        text(
            &p,
            Pos2::new(pos.x + 20.0, c.y),
            Align2::LEFT_CENTER,
            label,
            12.5,
            control_text(th),
            false,
            th.shadow,
        );
        return resp.clicked() && !selected;
    }
    match th.style {
        Style::Classic => {
            p.circle_filled(c, 6.0, Color32::WHITE);
            // Sunken look: dark upper-left arc, light lower-right arc.
            let arc = |a0: f32, a1: f32, r: f32, col: Color32| {
                let pts: Vec<Pos2> = (0..=12)
                    .map(|i| c + Vec2::angled(a0 + (a1 - a0) * i as f32 / 12.0) * r)
                    .collect();
                p.add(Shape::line(pts, Stroke::new(1.0_f32, col)));
            };
            arc(PI * 0.75, PI * 1.75, 6.0, th.shade);
            arc(PI * 0.75, PI * 1.75, 5.0, th.dark);
            arc(-PI * 0.25, PI * 0.75, 6.0, th.hi);
            arc(-PI * 0.25, PI * 0.75, 5.0, th.light);
            if selected {
                p.circle_filled(c, 2.2, Color32::BLACK);
            }
        }
        Style::Xp => {
            p.circle_filled(c, 6.5, hex(0x1C5180));
            p.circle_filled(c, 5.5, hex(0xE6E6E0));
            p.circle_filled(c + Vec2::new(-0.8, -0.8), 4.4, Color32::WHITE);
            if hov {
                p.circle_stroke(c, 4.8, Stroke::new(1.6_f32, hex(0xF8B330)));
            }
            if selected {
                p.circle_filled(c, 3.2, hex(0x1D8A1D));
                p.circle_filled(c + Vec2::new(-0.8, -0.8), 1.9, hex(0x6FDA6F));
            }
        }
        Style::Broadcast => {
            p.circle_filled(c, 6.5, if hov { th.hot } else { Color32::WHITE });
            p.circle_filled(c, 5.5, hex(0x1D3F9E));
            p.circle_filled(c + Vec2::new(-1.0, -1.5), 3.0, rgba(0xFFFFFF, 60));
            if selected {
                p.circle_filled(c, 3.0, th.accent);
            }
        }
        Style::Aero => {
            p.circle_filled(c, 6.5, if hov { th.hot } else { hex(0x8E8F8F) });
            p.circle_filled(c, 5.5, Color32::WHITE);
            glossy_disc(
                &p,
                c,
                4.4,
                if hov { hex(0xB1DFFD) } else { hex(0xCBCFD5) },
                hex(0xF8F8F8),
            );
            if selected {
                glossy_disc(&p, c, 3.2, hex(0x1B6AB3), hex(0x8FD3FF));
            }
        }
    }
    text(
        &p,
        Pos2::new(pos.x + 20.0, c.y),
        Align2::LEFT_CENTER,
        label,
        12.5,
        control_text(th),
        false,
        th.shadow,
    );
    resp.clicked() && !selected
}

/// Horizontal slider for a 0..1 value; returns true while changing.
pub fn slider(ui: &mut Ui, rect: Rect, id: Id, value: &mut f32, th: &Theme) -> bool {
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let p = ui.painter().clone();
    let track = Rect::from_min_max(
        Pos2::new(rect.left() + 6.0, rect.center().y - 2.0),
        Pos2::new(rect.right() - 6.0, rect.center().y + 2.0),
    );
    let mut changed = false;
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
            let v = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
            if (v - *value).abs() > f32::EPSILON {
                *value = v;
                changed = true;
            }
        }
    }
    match th.style {
        Style::Classic => {
            p.rect_filled(track, 0, Color32::WHITE);
            bevel(&p, track.expand(1.0), false, th);
        }
        _ => {
            p.rect_filled(track, cr(2.0), hex(0xECEBE6));
            p.rect_stroke(
                track,
                cr(2.0),
                Stroke::new(1.0_f32, hex(0x9D9C99)),
                StrokeKind::Inside,
            );
            let fill = Rect::from_min_max(
                track.min,
                Pos2::new(track.left() + track.width() * *value, track.bottom()),
            );
            vgrad(
                &p,
                fill,
                [2.0; 4],
                &[(0.0, mix(th.accent, Color32::WHITE, 0.4)), (1.0, th.accent)],
            );
        }
    }
    // Tick marks
    for i in 0..=10 {
        let x = track.left() + track.width() * i as f32 / 10.0;
        p.line_segment(
            [
                Pos2::new(x, rect.bottom() - 4.0),
                Pos2::new(x, rect.bottom() - 1.0),
            ],
            Stroke::new(1.0_f32, control_text(th).gamma_multiply(0.5)),
        );
    }
    let x = track.left() + track.width() * *value;
    let thumb = Rect::from_center_size(Pos2::new(x, rect.center().y - 1.0), Vec2::new(11.0, 20.0));
    if mac_slider_knob(
        &p,
        Pos2::new(x, rect.center().y),
        resp.hovered() || resp.dragged(),
        th,
    ) {
        return changed;
    }
    match th.style {
        Style::Classic => {
            p.rect_filled(thumb, 0, th.face);
            bevel(&p, thumb, true, th);
        }
        Style::Xp => {
            rgrad(
                &p,
                thumb,
                2.0,
                &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xE3E2DA))],
            );
            let g = Rect::from_min_max(
                Pos2::new(thumb.left() + 1.0, thumb.bottom() - 4.0),
                thumb.max - Vec2::new(1.0, 1.0),
            );
            p.rect_filled(
                g,
                0,
                if resp.hovered() || resp.dragged() {
                    hex(0xF8B330)
                } else {
                    hex(0x21A121)
                },
            );
            p.rect_stroke(
                thumb,
                cr(2.0),
                Stroke::new(1.0_f32, hex(0x1C5180)),
                StrokeKind::Inside,
            );
        }
        Style::Broadcast => {
            glossy_disc(
                &p,
                Pos2::new(x, rect.center().y),
                8.0,
                mix(th.hot, Color32::BLACK, 0.2),
                mix(th.hot, Color32::WHITE, 0.5),
            );
        }
        Style::Aero => {
            let s = if resp.hovered() || resp.dragged() {
                aero_hot()
            } else {
                vec![
                    (0.0, hex(0xF6F6F6)),
                    (0.5, hex(0xE8E8E8)),
                    (0.5, hex(0xDADADA)),
                    (1.0, hex(0xD0D0D0)),
                ]
            };
            rgrad(&p, thumb, 3.0, &s);
            p.rect_stroke(
                thumb,
                cr(3.0),
                st(
                    1.0,
                    if resp.hovered() {
                        th.hot
                    } else {
                        hex(0x707070)
                    },
                ),
                StrokeKind::Inside,
            );
        }
    }
    changed
}

/// The themed box of a text input.
pub fn field_frame(p: &Painter, rect: Rect, hov: bool, th: &Theme) {
    let mac = th.mac.filter(|m| *m != Mac::Platinum);
    match th.style {
        _ if mac.is_some() => {
            let rad = match mac {
                Some(Mac::BigSur) => 6.0,
                Some(Mac::Yosemite) => 4.0,
                _ => 0.0,
            };
            p.rect_filled(rect, cr(rad), Color32::WHITE);
            p.rect_stroke(rect, cr(rad), st(1.0, hex(0xA8A8A8)), StrokeKind::Inside);
            if rad == 0.0 {
                // Aqua/Leopard fields are inset: darker top edge.
                p.line_segment(
                    [
                        rect.left_top() + Vec2::new(0.0, 0.5),
                        rect.right_top() + Vec2::new(0.0, 0.5),
                    ],
                    st(1.0, hex(0x7A7A7A)),
                );
            }
        }
        Style::Classic => {
            p.rect_filled(rect, 0, Color32::WHITE);
            bevel(p, rect, false, th);
        }
        Style::Xp => {
            p.rect_filled(rect, 0, Color32::WHITE);
            p.rect_stroke(
                rect,
                0,
                Stroke::new(1.0_f32, hex(0x7F9DB9)),
                StrokeKind::Inside,
            );
        }
        Style::Broadcast => {
            p.rect_filled(rect, cr(4.0), Color32::WHITE);
            p.rect_stroke(
                rect,
                cr(4.0),
                Stroke::new(2.0_f32, th.hot),
                StrokeKind::Inside,
            );
        }
        Style::Aero => {
            p.rect_filled(rect, cr(2.0), Color32::WHITE);
            p.rect_stroke(
                rect,
                cr(2.0),
                st(1.0, if hov { hex(0x3D7BAD) } else { hex(0xABADB3) }),
                StrokeKind::Inside,
            );
            p.line_segment(
                [
                    rect.left_top() + Vec2::new(2.0, 0.5),
                    rect.right_top() + Vec2::new(-2.0, 0.5),
                ],
                st(1.0, if hov { hex(0x3D7BAD) } else { hex(0x8F949C) }),
            );
        }
    }
}

/// Single-line text input with a themed frame.
pub fn text_field(ui: &mut Ui, rect: Rect, th: &Theme, value: &mut String, hint: &str) -> Response {
    let mac = th.mac.filter(|m| *m != Mac::Platinum);
    let hov = ui.rect_contains_pointer(rect);
    field_frame(ui.painter(), rect, hov, th);
    let inner = rect.shrink2(Vec2::new(4.0, 3.0));
    let edit = egui::TextEdit::singleline(value)
        .frame(false)
        .hint_text(egui::RichText::new(hint).color(hex(0x8A8A8A)))
        .text_color(Color32::BLACK)
        .font(font(13.0, false))
        .vertical_align(egui::Align::Center)
        .margin(Vec2::new(2.0, 1.0));
    let resp = ui.put(inner, edit);
    if mac.is_some() && resp.has_focus() {
        // macOS focus ring.
        let rad = if mac == Some(Mac::BigSur) { 8.0 } else { 4.0 };
        ui.painter().rect_stroke(
            rect.expand(1.5),
            cr(rad),
            st(3.0, rgba(0x3B99FC, 150)),
            StrokeKind::Outside,
        );
    }
    resp
}

/// A line in a drop-down list.
pub enum DropRow<'a> {
    Heading(&'a str),
    Item(&'a str),
    /// An item with a small colour sample in front.
    Swatch(&'a str, &'a [(f32, Color32)]),
}

impl DropRow<'_> {
    fn label(&self) -> &str {
        match self {
            DropRow::Heading(s) | DropRow::Item(s) | DropRow::Swatch(s, _) => s,
        }
    }
}

fn swatch(p: &Painter, c: Pos2, stops: &[(f32, Color32)]) {
    let r = Rect::from_center_size(c, Vec2::new(14.0, 12.0));
    vgrad(p, r, [2.0; 4], stops);
    p.rect_stroke(r, cr(2.0), st(1.0, rgba(0x000000, 120)), StrokeKind::Inside);
}

/// Drop-down list. Returns true when a different item was picked.
pub fn dropdown(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    items: &[&str],
    selected: &mut usize,
    th: &Theme,
) -> bool {
    let rows: Vec<DropRow> = items.iter().map(|s| DropRow::Item(s)).collect();
    dropdown_rows(ui, rect, id, &rows, selected, th)
}

/// Drop-down list with headings and colour samples; `selected` counts rows.
/// Scrolls when it is taller than the window.
pub fn dropdown_rows(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    items: &[DropRow],
    selected: &mut usize,
    th: &Theme,
) -> bool {
    let ctx = ui.ctx().clone();
    // The list counts as open only if it was also shown in the previous pass,
    // so it does not come back by itself after its page was hidden.
    let pass = ctx.cumulative_pass_nr();
    let was_open = ctx
        .data(|d| d.get_temp::<u64>(id))
        .is_some_and(|n| n + 1 >= pass);
    let resp = ui.interact(rect, id, Sense::click());
    dropdown_field(ui.painter(), rect, resp.hovered() || was_open, th);
    let p = ui.painter();
    let mut x = 7.0;
    if let Some(DropRow::Swatch(_, stops)) = items.get(*selected) {
        swatch(p, rect.left_center() + Vec2::new(14.0, 0.0), stops);
        x = 27.0;
    }
    let label = items.get(*selected).map_or("", |r| r.label());
    text(
        p,
        rect.left_center() + Vec2::new(x, 0.0),
        Align2::LEFT_CENTER,
        &fit(p, label, 12.5, false, rect.width() - 25.0 - x),
        12.5,
        Color32::BLACK,
        false,
        None,
    );
    let mut open = was_open != resp.clicked();
    if open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        open = false;
    }
    let mut changed = false;
    if open {
        const ROW: f32 = 20.0;
        let mac = th.mac.filter(|m| *m != Mac::Platinum);
        // Below the box, or above it when there is more room.
        let screen = ctx.screen_rect();
        let full = items.len() as f32 * ROW + 4.0;
        let below = screen.bottom() - rect.bottom() - 5.0;
        let above = rect.top() - screen.top() - 5.0;
        let down = full <= below || below >= above;
        let size = Vec2::new(rect.width(), full.min(if down { below } else { above }));
        let at = if down {
            rect.left_bottom() + Vec2::new(0.0, 1.0)
        } else {
            rect.left_top() - Vec2::new(0.0, size.y + 1.0)
        };
        let list = egui::Area::new(id.with("list"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .show(&ctx, |ui| {
                let (lr, back) = ui.allocate_exact_size(size, Sense::click());
                let p = ui.painter().clone();
                let rad = match mac {
                    Some(Mac::BigSur) => 6.0,
                    Some(_) => 4.0,
                    None => 0.0,
                };
                let (border, hot) = match th.style {
                    _ if mac.is_some() => (hex(0xB0B0B0), th.accent),
                    Style::Classic => (Color32::BLACK, th.hover),
                    Style::Xp => (Color32::BLACK, hex(0x316AC5)),
                    Style::Aero => (hex(0x707070), hex(0x3399FF)),
                    Style::Broadcast => (th.hot, hex(0x1D3F9E)),
                };
                p.rect_filled(
                    lr.translate(Vec2::new(2.0, 3.0)),
                    cr(rad),
                    rgba(0x000000, 60),
                );
                p.rect_filled(lr, cr(rad), Color32::WHITE);
                p.rect_stroke(lr, cr(rad), st(1.0, border), StrokeKind::Inside);
                let inner = lr.shrink(2.0);
                let mut picked = None;
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(id.with("scroll"))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            let w = ui.available_width();
                            let rows: Vec<Option<(Rect, Response)>> = items
                                .iter()
                                .enumerate()
                                .map(|(i, row)| {
                                    let (rr, _) =
                                        ui.allocate_exact_size(Vec2::new(w, ROW), Sense::hover());
                                    if i == *selected && !was_open {
                                        ui.scroll_to_rect(rr, Some(egui::Align::Center));
                                    }
                                    (!matches!(row, DropRow::Heading(_)))
                                        .then(|| (rr, ui.interact(rr, id.with(i), Sense::click())))
                                        .or_else(|| {
                                            text(
                                                ui.painter(),
                                                rr.left_center() + Vec2::new(5.0, 1.0),
                                                Align2::LEFT_CENTER,
                                                row.label(),
                                                11.5,
                                                hex(0x6D6D6D),
                                                true,
                                                None,
                                            );
                                            None
                                        })
                                })
                                .collect();
                            // The current choice is highlighted until the
                            // pointer is on a row.
                            let hovered = rows
                                .iter()
                                .position(|r| r.as_ref().is_some_and(|r| r.1.hovered()));
                            let p = ui.painter();
                            for (i, row) in rows.iter().enumerate() {
                                let Some((rr, r)) = row else { continue };
                                let on = hovered.unwrap_or(*selected) == i;
                                if on {
                                    p.rect_filled(*rr, cr((rad - 2.0).max(0.0)), hot);
                                }
                                let mut x = 5.0;
                                if let DropRow::Swatch(_, stops) = &items[i] {
                                    swatch(p, rr.left_center() + Vec2::new(19.0, 0.0), stops);
                                    x = 32.0;
                                }
                                text(
                                    p,
                                    rr.left_center() + Vec2::new(x, 0.0),
                                    Align2::LEFT_CENTER,
                                    &fit(p, items[i].label(), 12.5, false, rr.width() - x - 2.0),
                                    12.5,
                                    if on { Color32::WHITE } else { Color32::BLACK },
                                    false,
                                    None,
                                );
                                if r.clicked() {
                                    picked = Some(i);
                                }
                            }
                        });
                });
                (picked, back)
            });
        ctx.move_to_top(list.response.layer_id);
        let (picked, back) = list.inner;
        if let Some(i) = picked {
            changed = i != *selected;
            *selected = i;
            open = false;
        } else if back.clicked_elsewhere() && !back.contains_pointer() && !resp.clicked() {
            open = false;
        }
    }
    if open {
        ctx.data_mut(|d| d.insert_temp(id, pass));
    } else {
        ctx.data_mut(|d| d.remove::<u64>(id));
    }
    if open != was_open {
        ctx.request_repaint();
    }
    changed
}

/// The closed drop-down box with its arrow button.
fn dropdown_field(p: &Painter, rect: Rect, hot: bool, th: &Theme) {
    let end = |w: f32, inset: f32| {
        Rect::from_min_max(
            Pos2::new(rect.right() - w - inset, rect.top() + inset),
            rect.max - Vec2::splat(inset),
        )
    };
    let triangle = |c: Pos2, w: f32, up: bool, col: Color32| {
        let h = if up { -w } else { w } * 0.5;
        p.add(Shape::convex_polygon(
            vec![
                c + Vec2::new(-w, -h),
                c + Vec2::new(w, -h),
                c + Vec2::new(0.0, h),
            ],
            col,
            Stroke::NONE,
        ));
    };
    if let Some(mac) = th.mac.filter(|m| *m != Mac::Platinum) {
        // Pop-up button: a pair of arrows on a coloured end.
        let b = match mac {
            Mac::Aqua | Mac::Leopard => {
                mac_white_gel(p, rect, 5.0, false);
                let b = end(18.0, 0.0);
                mac_blue_gel(p, b, 5.0, th.accent, hot);
                b
            }
            _ => {
                let rad = if mac == Mac::BigSur { 6.0 } else { 4.0 };
                p.rect_filled(rect, cr(rad), Color32::WHITE);
                p.rect_stroke(rect, cr(rad), st(1.0, hex(0xB4B4B8)), StrokeKind::Inside);
                let b = end(16.0, 3.0);
                p.rect_filled(b, cr(rad - 1.0), th.accent);
                b
            }
        };
        let ink = if matches!(mac, Mac::Aqua | Mac::Leopard) {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        triangle(b.center() - Vec2::new(0.0, 3.5), 3.0, true, ink);
        triangle(b.center() + Vec2::new(0.0, 3.5), 3.0, false, ink);
        return;
    }
    match th.style {
        Style::Classic => {
            p.rect_filled(rect, 0, Color32::WHITE);
            bevel(p, rect, false, th);
            let b = end(16.0, 2.0);
            p.rect_filled(b, 0, th.face);
            bevel(p, b, true, th);
            triangle(b.center(), 3.5, false, Color32::BLACK);
        }
        Style::Xp => {
            p.rect_filled(rect, 0, Color32::WHITE);
            p.rect_stroke(rect, 0, st(1.0, hex(0x7F9DB9)), StrokeKind::Inside);
            let b = end(16.0, 2.0);
            let g = if hot {
                [(0.0, hex(0xFDFFFF)), (1.0, hex(0xB9DAFB))]
            } else {
                [(0.0, hex(0xE1EAFE)), (1.0, hex(0xAEC8F7))]
            };
            rgrad(p, b, 2.0, &g);
            let c = b.center() + Vec2::new(0.0, 0.5);
            p.add(Shape::line(
                vec![
                    c + Vec2::new(-3.5, -2.0),
                    c + Vec2::new(0.0, 1.5),
                    c + Vec2::new(3.5, -2.0),
                ],
                st(2.0, hex(0x4D6185)),
            ));
        }
        Style::Aero => {
            let g = if hot {
                aero_hot()
            } else {
                vec![
                    (0.0, hex(0xF2F2F2)),
                    (0.5, hex(0xEBEBEB)),
                    (0.5, hex(0xDDDDDD)),
                    (1.0, hex(0xCFCFCF)),
                ]
            };
            rgrad(p, rect, 3.0, &g);
            let edge = if hot { hex(0x3C7FB1) } else { hex(0x707070) };
            p.rect_stroke(rect, cr(3.0), st(1.0, edge), StrokeKind::Inside);
            triangle(end(16.0, 2.0).center(), 3.5, false, Color32::BLACK);
        }
        Style::Broadcast => {
            p.rect_filled(rect, cr(4.0), Color32::WHITE);
            let b = end(18.0, 1.0);
            rgrad(p, b, 3.0, &[(0.0, hex(0x7FA6F5)), (1.0, hex(0x1D3F9E))]);
            triangle(b.center(), 4.0, false, Color32::WHITE);
            p.rect_stroke(rect, cr(4.0), st(2.0, th.hot), StrokeKind::Inside);
        }
    }
}

/// Button with a small icon to the left of the label.
pub fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    label: &str,
    icon: Icon,
    th: &Theme,
) -> Response {
    let resp = button(ui, rect, id, "", th, Btn::Normal);
    let p = ui.painter();
    let off = if resp.is_pointer_button_down_on() {
        Vec2::new(0.0, 1.0)
    } else {
        Vec2::ZERO
    };
    let icon_col = if th.style == Style::Broadcast {
        Color32::WHITE
    } else {
        hex(0x333333)
    };
    if label.is_empty() {
        draw_icon(p, rect.center() + off, 18.0, icon, icon_col);
    } else {
        let tw = text_width(p, label, 12.5, th.style == Style::Broadcast);
        let total = 18.0 + 5.0 + tw;
        let x0 = rect.center().x - total / 2.0;
        draw_icon(
            p,
            Pos2::new(x0 + 9.0, rect.center().y) + off,
            17.0,
            icon,
            icon_col,
        );
        text(
            p,
            Pos2::new(x0 + 23.0, rect.center().y) + off,
            Align2::LEFT_CENTER,
            label,
            12.5,
            th.button_text,
            th.style == Style::Broadcast,
            if th.style == Style::Broadcast {
                Some(rgba(0x000000, 110))
            } else {
                None
            },
        );
    }
    resp
}

// ------------------------------------------------------------- Aero glass

/// Translucent Vista / 7 glass frame with reflection streaks.
pub fn aero_glass(p: &Painter, rect: Rect, r: f32, th: &Theme) {
    vgrad(p, rect, [r, r, r, r], &th.title);
    // Diagonal reflection streaks across the glass.
    let pc = p.with_clip_rect(rect.shrink(1.0));
    let h = rect.height().min(60.0);
    // Soft, feathered streaks: transparent edges, brighter centre line.
    for (x, w, a) in [
        (0.1, 60.0, 22u8),
        (0.18, 18.0, 26),
        (0.5, 90.0, 16),
        (0.6, 24.0, 20),
        (0.86, 70.0, 16),
    ] {
        let x0 = rect.left() + rect.width() * x;
        let skew = h * 0.9;
        let mut mesh = Mesh::default();
        let cols = [rgba(0xFFFFFF, 0), rgba(0xFFFFFF, a), rgba(0xFFFFFF, 0)];
        for (k, col) in cols.iter().enumerate() {
            let xo = x0 + w * k as f32 / 2.0;
            mesh.colored_vertex(Pos2::new(xo, rect.top()), *col);
            mesh.colored_vertex(
                Pos2::new(xo - skew, rect.top() + h),
                mix(*col, rgba(0xFFFFFF, 0), 0.6),
            );
        }
        for k in 0..2u32 {
            let b = k * 2;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b + 1, b + 2, b + 3);
        }
        pc.add(Shape::mesh(mesh));
    }
    let shine = Rect::from_min_max(
        rect.min + Vec2::new(1.0, 1.0),
        Pos2::new(rect.right() - 1.0, rect.top() + 13.0),
    );
    vgrad(
        p,
        shine,
        [(r - 1.0).max(0.0), (r - 1.0).max(0.0), 0.0, 0.0],
        &[(0.0, rgba(0xFFFFFF, 120)), (1.0, rgba(0xFFFFFF, 15))],
    );
    p.rect_stroke(
        rect.shrink(1.0),
        cr((r - 1.0).max(0.0)),
        st(1.0, rgba(0xFFFFFF, 90)),
        StrokeKind::Inside,
    );
    p.rect_stroke(
        rect,
        cr(r),
        st(1.0, rgba(0x000000, 150)),
        StrokeKind::Inside,
    );
}

/// Black title text with the soft white glow used on Vista / 7 glass.
pub fn glow_text(p: &Painter, pos: Pos2, align: Align2, s: &str, size: f32, bold: bool) -> Rect {
    for (dx, dy) in [
        (-2.0, 0.0),
        (2.0, 0.0),
        (0.0, -2.0),
        (0.0, 2.0),
        (-1.5, -1.5),
        (1.5, 1.5),
        (-1.5, 1.5),
        (1.5, -1.5),
    ] {
        p.text(
            pos + Vec2::new(dx, dy),
            align,
            s,
            font(size, bold),
            rgba(0xFFFFFF, 70),
        );
    }
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        p.text(
            pos + Vec2::new(dx, dy),
            align,
            s,
            font(size, bold),
            rgba(0xFFFFFF, 110),
        );
    }
    p.text(pos, align, s, font(size, bold), Color32::BLACK)
}

/// Windows 7 hover highlight for menu items and list rows; returns text colour.
pub fn aero_highlight(p: &Painter, r: Rect) -> Color32 {
    rgrad(
        p,
        r.shrink(0.5),
        3.0,
        &[(0.0, hex(0xF2F8FE)), (1.0, hex(0xDCEBFC))],
    );
    p.rect_stroke(
        r.shrink(0.5),
        cr(3.0),
        st(1.0, hex(0xB8D6FB)),
        StrokeKind::Inside,
    );
    p.rect_stroke(
        r.shrink(1.5),
        cr(2.0),
        st(1.0, rgba(0xFFFFFF, 140)),
        StrokeKind::Inside,
    );
    Color32::BLACK
}

// ============================================================ macOS widgets

use crate::theme::Mac;

/// Aqua-style gel: body gradient, bright upper highlight and a glowing base.
pub fn gel(
    p: &Painter,
    r: Rect,
    rad: f32,
    top: Color32,
    mid: Color32,
    bottom: Color32,
    border: Color32,
) {
    rgrad(p, r, rad, &[(0.0, top), (0.5, mid), (1.0, bottom)]);
    let glow = Rect::from_min_max(
        Pos2::new(r.left() + rad * 0.4, r.center().y),
        Pos2::new(r.right() - rad * 0.4, r.bottom() - 1.0),
    );
    vgrad(
        p,
        glow,
        [0.0, 0.0, rad * 0.8, rad * 0.8],
        &[(0.0, rgba(0xFFFFFF, 0)), (1.0, rgba(0xFFFFFF, 110))],
    );
    let hl = Rect::from_min_max(
        r.min + Vec2::new(rad * 0.45, 1.5),
        Pos2::new(r.right() - rad * 0.45, r.top() + r.height() * 0.48),
    );
    rgrad(
        p,
        hl,
        (rad * 0.8).min(hl.height() / 2.0),
        &[(0.0, rgba(0xFFFFFF, 235)), (1.0, rgba(0xFFFFFF, 50))],
    );
    p.rect_stroke(r, cr(rad), st(1.0, border), StrokeKind::Inside);
}

/// Aqua pinstripes: alternating light horizontal lines.
pub fn pinstripes(p: &Painter, r: Rect) {
    let mut y = r.top().floor() + 0.5;
    while y < r.bottom() {
        p.line_segment(
            [Pos2::new(r.left(), y), Pos2::new(r.right(), y)],
            st(1.0, rgba(0xFFFFFF, 120)),
        );
        y += 4.0;
    }
}

fn mac_blue_gel(p: &Painter, r: Rect, rad: f32, accent: Color32, pressed: bool) {
    let (t, m, b) = (
        mix(accent, Color32::WHITE, 0.5),
        accent,
        mix(accent, Color32::WHITE, 0.35),
    );
    let f = |c: Color32| {
        if pressed {
            mix(c, Color32::BLACK, 0.2)
        } else {
            c
        }
    };
    gel(
        p,
        r,
        rad,
        f(t),
        f(m),
        f(b),
        mix(accent, Color32::BLACK, 0.45),
    );
}

fn mac_white_gel(p: &Painter, r: Rect, rad: f32, pressed: bool) {
    if pressed {
        gel(
            p,
            r,
            rad,
            hex(0xD8D8D8),
            hex(0xC4C4C4),
            hex(0xE4E4E4),
            hex(0x6E6E6E),
        );
    } else {
        gel(
            p,
            r,
            rad,
            hex(0xFFFFFF),
            hex(0xE6E6E6),
            hex(0xFAFAFA),
            hex(0x8A8A8A),
        );
    }
}

/// macOS-style push button. Returns true if it handled the drawing.
pub fn mac_button(
    p: &Painter,
    rect: Rect,
    label: &str,
    th: &Theme,
    kind: Btn,
    hovered: bool,
    pressed: bool,
) -> bool {
    let Some(mac) = th.mac else { return false };
    let go = kind == Btn::Go;
    let a = th.accent;
    let (text_col, bold) = match mac {
        Mac::Platinum => {
            if go {
                // Default button: heavy rounded ring outside the button.
                p.rect_stroke(
                    rect.expand(3.0),
                    cr(6.0),
                    st(2.5, Color32::BLACK),
                    StrokeKind::Inside,
                );
            }
            let s = if pressed {
                vec![(0.0, hex(0x8C8C8C)), (1.0, hex(0xB4B4B4))]
            } else {
                vec![
                    (0.0, hex(0xF6F6F6)),
                    (0.5, hex(0xE0E0E0)),
                    (1.0, hex(0xC6C6C6)),
                ]
            };
            rgrad(p, rect, 4.0, &s);
            if !pressed {
                p.rect_stroke(
                    rect.shrink(1.5),
                    cr(3.0),
                    st(1.0, rgba(0xFFFFFF, 200)),
                    StrokeKind::Inside,
                );
            }
            p.rect_stroke(rect, cr(4.0), st(1.0, Color32::BLACK), StrokeKind::Inside);
            (
                if pressed {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                },
                false,
            )
        }
        Mac::Aqua => {
            let rad = rect.height() / 2.0;
            if go || (hovered && !pressed && false) {
                mac_blue_gel(p, rect, rad, a, pressed);
            } else {
                mac_white_gel(p, rect, rad, pressed);
            }
            (Color32::BLACK, false)
        }
        Mac::Leopard => {
            if go {
                let f = |c: Color32| {
                    if pressed {
                        mix(c, Color32::BLACK, 0.2)
                    } else {
                        c
                    }
                };
                rgrad(
                    p,
                    rect,
                    4.0,
                    &[
                        (0.0, f(mix(a, Color32::WHITE, 0.45))),
                        (0.5, f(mix(a, Color32::WHITE, 0.15))),
                        (0.5, f(a)),
                        (1.0, f(mix(a, Color32::WHITE, 0.3))),
                    ],
                );
                p.rect_stroke(
                    rect,
                    cr(4.0),
                    st(1.0, mix(a, Color32::BLACK, 0.45)),
                    StrokeKind::Inside,
                );
                (Color32::WHITE, true)
            } else {
                let s = if pressed {
                    vec![(0.0, hex(0xC8C8C8)), (1.0, hex(0xDCDCDC))]
                } else {
                    th.button.clone()
                };
                rgrad(p, rect, 4.0, &s);
                p.rect_stroke(rect, cr(4.0), st(1.0, th.button_border), StrokeKind::Inside);
                (Color32::BLACK, false)
            }
        }
        Mac::Yosemite | Mac::BigSur => {
            let rad = if mac == Mac::BigSur { 6.0 } else { 4.0 };
            if mac == Mac::BigSur {
                p.rect_filled(
                    rect.translate(Vec2::new(0.0, 1.0)),
                    cr(rad),
                    rgba(0x000000, 28),
                );
            }
            if go {
                p.rect_filled(
                    rect,
                    cr(rad),
                    if pressed {
                        mix(a, Color32::BLACK, 0.2)
                    } else {
                        a
                    },
                );
                (Color32::WHITE, true)
            } else {
                p.rect_filled(
                    rect,
                    cr(rad),
                    if pressed {
                        hex(0xE2E2E2)
                    } else {
                        Color32::WHITE
                    },
                );
                p.rect_stroke(
                    rect,
                    cr(rad),
                    st(
                        1.0,
                        if hovered {
                            hex(0xB0B0B0)
                        } else {
                            th.button_border
                        },
                    ),
                    StrokeKind::Inside,
                );
                (Color32::BLACK, false)
            }
        }
    };
    text(
        p,
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        12.5,
        text_col,
        bold,
        None,
    );
    true
}

/// Traffic lights (OS X) or Platinum title-bar boxes. Returns true if handled.
pub fn mac_caption(
    p: &Painter,
    rect: Rect,
    kind: Caption,
    th: &Theme,
    hovered: bool,
    pressed: bool,
) -> bool {
    let Some(mac) = th.mac else { return false };
    let c = rect.center();
    if mac == Mac::Platinum {
        let r = Rect::from_center_size(c, Vec2::splat(rect.height().min(13.0)));
        p.rect_filled(
            r,
            0,
            if pressed {
                hex(0x888888)
            } else {
                hex(0xDDDDDD)
            },
        );
        bevel(p, r.shrink(1.0), !pressed, th);
        p.rect_stroke(r, 0, st(1.0, Color32::BLACK), StrokeKind::Inside);
        match kind {
            Caption::Close => {}
            Caption::Max => {
                let inner =
                    Rect::from_min_size(r.min + Vec2::splat(2.0), Vec2::splat(r.width() * 0.5));
                p.rect_stroke(inner, 0, st(1.0, Color32::BLACK), StrokeKind::Inside);
            }
            Caption::Min => {
                for dy in [-1.5, 1.5] {
                    p.line_segment(
                        [
                            Pos2::new(r.left() + 2.0, c.y + dy),
                            Pos2::new(r.right() - 2.0, c.y + dy),
                        ],
                        st(1.0, Color32::BLACK),
                    );
                }
            }
        }
        return true;
    }
    traffic_light(
        p,
        rect,
        kind,
        matches!(mac, Mac::Aqua | Mac::Leopard),
        th.id == "mac-graphite",
        hovered,
        pressed,
    );
    true
}

/// One traffic-light button: glossy (Aqua/Leopard) or flat (Yosemite and later).
pub fn traffic_light(
    p: &Painter,
    rect: Rect,
    kind: Caption,
    glossy: bool,
    graphite: bool,
    hovered: bool,
    pressed: bool,
) {
    let c = rect.center();
    let base = match kind {
        Caption::Close => hex(0xFF5F57),
        Caption::Min => hex(0xFEBC2E),
        Caption::Max => hex(0x28C840),
    };
    let base = if graphite { hex(0x8E99A6) } else { base };
    let r = rect.height().min(14.0) / 2.0;
    match glossy {
        true => {
            p.circle_filled(c, r, mix(base, Color32::BLACK, 0.45));
            glossy_disc(
                p,
                c + Vec2::new(0.0, 0.4),
                r - 1.0,
                mix(base, Color32::BLACK, if pressed { 0.35 } else { 0.15 }),
                mix(base, Color32::WHITE, 0.45),
            );
            p.add(Shape::ellipse_filled(
                c + Vec2::new(0.0, -r * 0.45),
                Vec2::new(r * 0.62, r * 0.36),
                rgba(0xFFFFFF, 190),
            ));
        }
        false => {
            p.circle_filled(
                c,
                r,
                if pressed {
                    mix(base, Color32::BLACK, 0.2)
                } else {
                    base
                },
            );
            p.circle_stroke(c, r - 0.5, st(1.0, mix(base, Color32::BLACK, 0.18)));
        }
    }
    if hovered {
        let ink = rgba(0x000000, 150);
        let s = r * 0.42;
        match kind {
            Caption::Close => {
                p.line_segment([c + Vec2::new(-s, -s), c + Vec2::new(s, s)], st(1.3, ink));
                p.line_segment([c + Vec2::new(s, -s), c + Vec2::new(-s, s)], st(1.3, ink));
            }
            Caption::Min => {
                p.line_segment(
                    [c + Vec2::new(-s, 0.0), c + Vec2::new(s, 0.0)],
                    st(1.4, ink),
                );
            }
            Caption::Max => {
                p.line_segment(
                    [c + Vec2::new(-s, 0.0), c + Vec2::new(s, 0.0)],
                    st(1.4, ink),
                );
                p.line_segment(
                    [c + Vec2::new(0.0, -s), c + Vec2::new(0.0, s)],
                    st(1.4, ink),
                );
            }
        }
    }
}

/// Mac tab: segmented-control style pill. Returns true if handled.
pub fn mac_tab(
    p: &Painter,
    r: Rect,
    label: &str,
    selected: bool,
    hovered: bool,
    th: &Theme,
) -> bool {
    let Some(mac) = th.mac else { return false };
    if mac == Mac::Platinum {
        return false;
    }
    let a = th.accent;
    let (tc, bold) = match mac {
        Mac::Aqua => {
            let rad = r.height() / 2.0;
            if selected {
                mac_blue_gel(p, r, rad, a, false);
            } else {
                mac_white_gel(p, r, rad, hovered);
            }
            (Color32::BLACK, selected)
        }
        Mac::Leopard => {
            let s = if selected {
                vec![
                    (0.0, hex(0x9A9A9A)),
                    (0.5, hex(0x858585)),
                    (0.5, hex(0x777777)),
                    (1.0, hex(0x8C8C8C)),
                ]
            } else {
                th.button.clone()
            };
            rgrad(p, r, 4.0, &s);
            p.rect_stroke(r, cr(4.0), st(1.0, th.button_border), StrokeKind::Inside);
            (
                if selected {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                },
                selected,
            )
        }
        Mac::BigSur => {
            if selected {
                p.rect_filled(
                    r.shrink(2.0).translate(Vec2::new(0.0, 1.0)),
                    cr(6.0),
                    rgba(0x000000, 30),
                );
                p.rect_filled(r.shrink(2.0), cr(6.0), Color32::WHITE);
            } else if hovered {
                p.rect_filled(r.shrink(2.0), cr(6.0), rgba(0x000000, 14));
            }
            (Color32::BLACK, selected)
        }
        _ => {
            p.rect_filled(
                r,
                cr(4.0),
                if selected {
                    a
                } else if hovered {
                    hex(0xF2F2F2)
                } else {
                    Color32::WHITE
                },
            );
            p.rect_stroke(
                r,
                cr(4.0),
                st(1.0, if selected { a } else { th.button_border }),
                StrokeKind::Inside,
            );
            (
                if selected {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                },
                false,
            )
        }
    };
    text(
        p,
        r.center() + Vec2::new(0.0, 0.5),
        Align2::CENTER_CENTER,
        label,
        12.5,
        tc,
        bold,
        None,
    );
    true
}

/// Mac group box: title above a rounded inset or white card. Returns the content rect.
pub fn mac_group(p: &Painter, rect: Rect, title: &str, th: &Theme) -> Option<Rect> {
    let mac = th.mac.filter(|m| *m != Mac::Platinum)?;
    let modern = matches!(mac, Mac::Yosemite | Mac::BigSur);
    let head = 20.0;
    let label = if modern {
        title.to_uppercase()
    } else {
        title.to_string()
    };
    text(
        p,
        rect.min + Vec2::new(4.0, 9.0),
        Align2::LEFT_CENTER,
        &label,
        if modern { 11.0 } else { 12.5 },
        if modern { hex(0x8E8E93) } else { hex(0x222222) },
        true,
        None,
    );
    let body = Rect::from_min_max(rect.min + Vec2::new(0.0, head), rect.max);
    match mac {
        Mac::Aqua | Mac::Leopard => {
            p.rect_filled(body, cr(6.0), rgba(0x000000, 14));
            p.rect_stroke(
                body,
                cr(6.0),
                st(1.0, rgba(0x000000, 45)),
                StrokeKind::Inside,
            );
            p.line_segment(
                [
                    body.left_bottom() + Vec2::new(6.0, -0.5),
                    body.right_bottom() + Vec2::new(-6.0, -0.5),
                ],
                st(1.0, rgba(0xFFFFFF, 160)),
            );
        }
        _ => {
            let rad = if mac == Mac::BigSur { 10.0 } else { 6.0 };
            p.rect_filled(body, cr(rad), Color32::WHITE);
            p.rect_stroke(body, cr(rad), st(1.0, hex(0xE0E0E0)), StrokeKind::Inside);
        }
    }
    Some(body.shrink2(Vec2::new(12.0, 9.0)))
}

/// Mac content card. Returns true if handled.
pub fn mac_card(p: &Painter, rect: Rect, th: &Theme, highlight: bool) -> bool {
    let Some(mac) = th.mac.filter(|m| *m != Mac::Platinum) else {
        return false;
    };
    let rad = match mac {
        Mac::BigSur => 10.0,
        Mac::Leopard => 5.0,
        _ => 6.0,
    };
    if matches!(mac, Mac::BigSur | Mac::Aqua) {
        p.rect_filled(
            rect.translate(Vec2::new(0.0, 1.5)),
            cr(rad + 1.0),
            rgba(0x000000, 24),
        );
    }
    rgrad(p, rect, rad, &th.card);
    if mac == Mac::Aqua {
        let hl = Rect::from_min_max(
            rect.min + Vec2::splat(1.0),
            Pos2::new(rect.right() - 1.0, rect.top() + rect.height() * 0.3),
        );
        vgrad(
            p,
            hl,
            [rad - 1.0, rad - 1.0, 0.0, 0.0],
            &[(0.0, rgba(0xFFFFFF, 180)), (1.0, rgba(0xFFFFFF, 0))],
        );
    }
    let (w, b) = if highlight {
        (2.0, th.accent)
    } else {
        (1.0, th.card_border)
    };
    if !(mac == Mac::BigSur && !highlight) {
        p.rect_stroke(rect, cr(rad), st(w, b), StrokeKind::Inside);
    }
    true
}

/// Mac progress indicator (barber pole or thin bar). Returns true if handled.
pub fn mac_progress(p: &Painter, rect: Rect, th: &Theme, t: f64) -> bool {
    let Some(mac) = th.mac else { return false };
    let a = th.progress;
    match mac {
        Mac::Yosemite | Mac::BigSur => {
            let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 5.0));
            p.rect_filled(track, cr(2.5), hex(0xE3E3E6));
            let band = track.width() * 0.3;
            let x = track.left() - band + ((t * 0.7).fract() as f32) * (track.width() + band);
            let pc = p.with_clip_rect(track);
            pc.rect_filled(
                Rect::from_min_size(Pos2::new(x, track.top()), Vec2::new(band, track.height())),
                cr(2.5),
                a,
            );
        }
        _ => {
            // Barber pole: diagonal stripes sliding inside a capsule.
            let rad = if mac == Mac::Platinum {
                0.0
            } else {
                rect.height() / 2.0
            };
            if mac == Mac::Platinum {
                p.rect_filled(rect, 0, hex(0xEEEEEE));
            } else {
                mac_blue_gel(p, rect, rad, a, false);
            }
            let pc = p.with_clip_rect(rect.shrink(1.0));
            let w = rect.height();
            let off = ((t * 30.0) as f32) % (w * 2.0);
            let mut x = rect.left() - w * 2.0 + off;
            while x < rect.right() + w {
                let stripe = vec![
                    Pos2::new(x, rect.bottom()),
                    Pos2::new(x + w * 0.9, rect.bottom()),
                    Pos2::new(x + w * 0.9 + w, rect.top()),
                    Pos2::new(x + w, rect.top()),
                ];
                let col = if mac == Mac::Platinum {
                    a
                } else {
                    rgba(0xFFFFFF, 95)
                };
                pc.add(Shape::convex_polygon(stripe, col, Stroke::NONE));
                x += w * 2.0;
            }
            p.rect_stroke(
                rect,
                cr(rad),
                st(
                    1.0,
                    if mac == Mac::Platinum {
                        Color32::BLACK
                    } else {
                        mix(a, Color32::BLACK, 0.45)
                    },
                ),
                StrokeKind::Inside,
            );
        }
    }
    true
}

/// Mac checkbox square. Returns true if handled.
pub fn mac_checkbox(p: &Painter, b: Rect, on: bool, hov: bool, th: &Theme) -> bool {
    let Some(mac) = th.mac.filter(|m| *m != Mac::Platinum) else {
        return false;
    };
    let a = th.accent;
    match mac {
        Mac::Aqua | Mac::Leopard => {
            if on {
                mac_blue_gel(p, b, 3.0, a, false);
            } else {
                mac_white_gel(p, b, 3.0, hov);
            }
            if on {
                p.add(Shape::line(
                    vec![
                        b.left_top() + Vec2::new(3.0, 6.5),
                        b.left_top() + Vec2::new(5.5, 9.5),
                        b.left_top() + Vec2::new(10.5, 2.5),
                    ],
                    st(2.0, Color32::BLACK),
                ));
            }
        }
        _ => {
            if on {
                p.rect_filled(b, cr(3.0), a);
                p.add(Shape::line(
                    vec![
                        b.left_top() + Vec2::new(3.0, 6.5),
                        b.left_top() + Vec2::new(5.5, 9.0),
                        b.left_top() + Vec2::new(10.0, 3.5),
                    ],
                    st(1.8, Color32::WHITE),
                ));
            } else {
                p.rect_filled(b, cr(3.0), Color32::WHITE);
                p.rect_stroke(
                    b,
                    cr(3.0),
                    st(1.0, if hov { hex(0x8E8E93) } else { hex(0xB4B4B8) }),
                    StrokeKind::Inside,
                );
            }
        }
    }
    true
}

/// Mac radio button. Returns true if handled.
pub fn mac_radio(p: &Painter, c: Pos2, on: bool, hov: bool, th: &Theme) -> bool {
    let Some(mac) = th.mac.filter(|m| *m != Mac::Platinum) else {
        return false;
    };
    let r = Rect::from_center_size(c, Vec2::splat(14.0));
    match mac {
        Mac::Aqua | Mac::Leopard => {
            if on {
                mac_blue_gel(p, r, 7.0, th.accent, false);
                p.circle_filled(c, 2.6, Color32::BLACK);
            } else {
                mac_white_gel(p, r, 7.0, hov);
            }
        }
        _ => {
            if on {
                p.circle_filled(c, 7.0, th.accent);
                p.circle_filled(c, 2.6, Color32::WHITE);
            } else {
                p.circle_filled(c, 7.0, Color32::WHITE);
                p.circle_stroke(
                    c,
                    6.5,
                    st(1.0, if hov { hex(0x8E8E93) } else { hex(0xB4B4B8) }),
                );
            }
        }
    }
    true
}

/// Mac slider knob. Returns true if handled.
pub fn mac_slider_knob(p: &Painter, c: Pos2, hov: bool, th: &Theme) -> bool {
    let Some(mac) = th.mac.filter(|m| *m != Mac::Platinum) else {
        return false;
    };
    let r = Rect::from_center_size(c, Vec2::splat(16.0));
    match mac {
        Mac::Aqua | Mac::Leopard => mac_white_gel(p, r, 8.0, hov),
        _ => {
            p.circle_filled(c + Vec2::new(0.0, 1.0), 8.5, rgba(0x000000, 40));
            p.circle_filled(c, 8.0, Color32::WHITE);
            p.circle_stroke(c, 7.5, st(1.0, hex(0xC8C8C8)));
        }
    }
    true
}
