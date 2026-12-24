//! Style-aware icons. Every icon is described once (layout in "unit"
//! coordinates, centred on 0 and scaled by the icon size) and rendered by one
//! of four renderers:
//!
//! * XP        – glossy gradients and highlights
//! * Classic   – real pixel art: shapes rasterised onto a 16x16 or 32x32 grid
//!   in the 16-colour VGA palette, black outlines, dithered shading
//! * Broadcast – flat, saturated TV-graphics colours with thick dark outlines
//! * Aero      – luminous glass: soft glows, drop shadows, big specular shines

use crate::theme::{hex, mix, rgba, IconSet, Style, Theme};
use eframe::egui::{
    epaint::Mesh, Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};

thread_local! {
    static ICONS: Cell<IconSet> = const { Cell::new(IconSet::Xp) };
}

/// Set the icon set used by all icon functions (call once per frame).
pub fn set_icons(s: IconSet) {
    ICONS.with(|c| c.set(s));
}

/// Paint something with another icon set, then go back to the current one.
pub fn with_icons<R>(s: IconSet, paint: impl FnOnce() -> R) -> R {
    let before = icons();
    set_icons(s);
    let r = paint();
    set_icons(before);
    r
}

fn icons() -> IconSet {
    ICONS.with(|c| c.get())
}

/// The renderer family for the current icon set.
pub fn style() -> Style {
    match icons() {
        IconSet::Xp => Style::Xp,
        IconSet::Aero | IconSet::Flat => Style::Aero,
        IconSet::Pixel | IconSet::PixelMac => Style::Classic,
        IconSet::Broadcast => Style::Broadcast,
    }
}

fn flat() -> bool {
    icons() == IconSet::Flat
}

fn st(w: f32, c: Color32) -> Stroke {
    Stroke::new(w, c)
}

const INK: Color32 = Color32::from_rgb(0x0B, 0x1A, 0x4A);

// ------------------------------------------------------------- VGA palette

/// Pixel-art palette: Windows 95 VGA colours, or softer Mac OS 8 colours.
struct Pal {
    black: Color32,
    maroon: Color32,
    green: Color32,
    olive: Color32,
    navy: Color32,
    teal: Color32,
    silver: Color32,
    gray: Color32,
    red: Color32,
    yellow: Color32,
    blue: Color32,
    aqua: Color32,
    white: Color32,
}

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

static VGA: Pal = Pal {
    black: c(0x000000),
    maroon: c(0x800000),
    green: c(0x008000),
    olive: c(0x808000),
    navy: c(0x000080),
    teal: c(0x008080),
    silver: c(0xC0C0C0),
    gray: c(0x808080),
    red: c(0xFF0000),
    yellow: c(0xFFFF00),
    blue: c(0x0000FF),
    aqua: c(0x00FFFF),
    white: c(0xFFFFFF),
};

static MAC: Pal = Pal {
    black: c(0x000000),
    maroon: c(0x992200),
    green: c(0x339933),
    olive: c(0xCC8800),
    navy: c(0x333399),
    teal: c(0x337777),
    silver: c(0xCCCCCC),
    gray: c(0x888888),
    red: c(0xDD2200),
    yellow: c(0xFFCC00),
    blue: c(0x3366CC),
    aqua: c(0x66CCFF),
    white: c(0xFFFFFF),
};

fn pal() -> &'static Pal {
    if icons() == IconSet::PixelMac {
        &MAC
    } else {
        &VGA
    }
}

// ------------------------------------------------------------ pixel canvas

/// Identifies a rasterised pixel-art icon for the cache below.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PixelKey {
    Weather(Sky, bool, usize),
    Small(Icon),
    Info,
    Error,
    Warning,
    Moon(u16),
    Event(u8),
}

thread_local! {
    /// Rasterised pixel icons, keyed by icon and palette. Rasterising costs
    /// hundreds of point tests and several layer copies, so it is done once.
    static PIXEL_CACHE: std::cell::RefCell<std::collections::HashMap<(PixelKey, bool), Canvas>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Draw a cached pixel icon, rasterising it with `build` the first time.
fn pixel_cached(key: PixelKey, p: &Painter, r: Rect, build: impl FnOnce() -> Canvas) {
    let k = (key, icons() == IconSet::PixelMac);
    PIXEL_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 256 {
            c.clear();
        }
        c.entry(k).or_insert_with(build).flush(p, r);
    });
}

/// A small grid of palette pixels; shapes are given in unit coordinates.
struct Canvas {
    n: usize,
    cells: Vec<Option<(Color32, bool)>>,
}

impl Canvas {
    fn new(n: usize) -> Self {
        Canvas {
            n,
            cells: vec![None; n * n],
        }
    }
    /// Unit-space centre of cell (i, j).
    fn at(&self, i: usize, j: usize) -> Vec2 {
        Vec2::new(
            (i as f32 + 0.5) / self.n as f32 - 0.5,
            (j as f32 + 0.5) / self.n as f32 - 0.5,
        )
    }
    fn fill(&mut self, col: Color32, outline: bool, inside: impl Fn(Vec2, usize, usize) -> bool) {
        for j in 0..self.n {
            for i in 0..self.n {
                if inside(self.at(i, j), i, j) {
                    self.cells[j * self.n + i] = Some((col, outline));
                }
            }
        }
    }
    fn clear(&mut self, inside: impl Fn(Vec2) -> bool) {
        for j in 0..self.n {
            for i in 0..self.n {
                if inside(self.at(i, j)) {
                    self.cells[j * self.n + i] = None;
                }
            }
        }
    }
    fn disc(&mut self, c: Vec2, r: f32, col: Color32, ol: bool) {
        self.fill(col, ol, |p, _, _| (p - c).length() <= r);
    }
    fn rect(&mut self, min: Vec2, max: Vec2, col: Color32, ol: bool) {
        self.fill(col, ol, |p, _, _| {
            p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y
        });
    }
    fn poly(&mut self, pts: &[Vec2], col: Color32, ol: bool) {
        let pts = pts.to_vec();
        self.fill(col, ol, move |p, _, _| point_in_poly(p, &pts));
    }
    fn line(&mut self, a: Vec2, b: Vec2, w: f32, col: Color32, ol: bool) {
        self.fill(col, ol, |p, _, _| dist_to_segment(p, a, b) <= w / 2.0);
    }
    /// Recolour already-filled cells matching `pred` (used for shading / dithering).
    fn shade(&mut self, col: Color32, pred: impl Fn(Vec2, usize, usize) -> bool) {
        for j in 0..self.n {
            for i in 0..self.n {
                let p = self.at(i, j);
                if let Some((_, ol)) = self.cells[j * self.n + i] {
                    if pred(p, i, j) {
                        self.cells[j * self.n + i] = Some((col, ol));
                    }
                }
            }
        }
    }
    /// Draw into a separate layer, outline it, then composite it on top, so
    /// overlapping elements keep a dividing outline.
    fn layer(&mut self, draw: impl FnOnce(&mut Canvas)) {
        let mut l = Canvas::new(self.n);
        draw(&mut l);
        l.outline();
        for (dst, src) in self.cells.iter_mut().zip(l.cells) {
            if src.is_some() {
                *dst = src;
            }
        }
    }

    /// Add a black outline around cells drawn with `outline = true`.
    fn outline(&mut self) {
        let n = self.n as i32;
        let src = self.cells.clone();
        for j in 0..n {
            for i in 0..n {
                if src[(j * n + i) as usize].is_some() {
                    continue;
                }
                let near = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
                    let (x, y) = (i + dx, j + dy);
                    x >= 0
                        && y >= 0
                        && x < n
                        && y < n
                        && matches!(src[(y * n + x) as usize], Some((_, true)))
                });
                if near {
                    self.cells[(j * n + i) as usize] = Some((pal().black, false));
                }
            }
        }
    }
    /// Paint the grid as crisp squares, merging horizontal runs.
    fn flush(&self, p: &Painter, r: Rect) {
        let n = self.n;
        let edge = |k: usize, lo: f32, span: f32| (lo + span * k as f32 / n as f32).round();
        for j in 0..n {
            let y0 = edge(j, r.top(), r.height());
            let y1 = edge(j + 1, r.top(), r.height());
            let mut i = 0;
            while i < n {
                let Some((col, _)) = self.cells[j * n + i] else {
                    i += 1;
                    continue;
                };
                let mut k = i + 1;
                while k < n && self.cells[j * n + k].map(|c| c.0) == Some(col) {
                    k += 1;
                }
                let x0 = edge(i, r.left(), r.width());
                let x1 = edge(k, r.left(), r.width());
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)),
                    0,
                    col,
                );
                i = k;
            }
        }
    }
}

fn point_in_poly(p: Vec2, pts: &[Vec2]) -> bool {
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-9)).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn grid_for(size: f32) -> usize {
    if size <= 30.0 {
        16
    } else {
        32
    }
}

// ----------------------------------------------------------- shared helpers

/// Radial-ish gradient disc made of concentric circles.
pub fn glossy_disc(p: &Painter, c: Pos2, r: f32, outer: Color32, inner: Color32) {
    let n = 14;
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let rr = r * (1.0 - t * 0.85);
        let off = Vec2::new(-0.18, -0.22) * r * t;
        p.circle_filled(c + off, rr, mix(outer, inner, t));
    }
}

/// Soft glow: translucent concentric circles.
fn glow(p: &Painter, c: Pos2, r_in: f32, r_out: f32, col: Color32, max_alpha: u8) {
    let n = 10;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let r = r_out - (r_out - r_in) * t;
        let a = (max_alpha as f32 * (t * t) / 2.5) as u8;
        p.circle_filled(
            c,
            r,
            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a),
        );
    }
}

fn ellipse(p: &Painter, c: Pos2, r: Vec2, col: Color32) {
    p.add(Shape::ellipse_filled(c, r, col));
}

fn strip_mesh(
    outer: &[Pos2],
    inner: &[Pos2],
    col_outer: impl Fn(usize) -> Color32,
    col_inner: impl Fn(usize) -> Color32,
) -> Mesh {
    let mut mesh =
        crate::draw::mesh_with_capacity(outer.len() * 2, outer.len().saturating_sub(1) * 6);
    for i in 0..outer.len() {
        mesh.colored_vertex(outer[i], col_outer(i));
        mesh.colored_vertex(inner[i], col_inner(i));
        if i > 0 {
            let b = i as u32 * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b, b + 1);
        }
    }
    mesh
}

fn crescent_pts(c: Pos2, r: f32) -> (Vec<Pos2>, Vec<Pos2>) {
    let n = 32;
    let outer = (0..=n).map(|i| {
        let a = -PI / 2.0 + PI * i as f32 / n as f32;
        c + Vec2::new(r * a.cos(), r * a.sin())
    });
    let inner = (0..=n).map(|i| {
        let a = -PI / 2.0 + PI * i as f32 / n as f32;
        c + Vec2::new(r * 0.25 * a.cos(), r * a.sin())
    });
    (outer.collect(), inner.collect())
}

const CLOUD_BLOBS: [(f32, f32, f32); 4] = [
    (-0.42, 0.10, 0.30),
    (-0.08, -0.12, 0.40),
    (0.32, 0.02, 0.32),
    (0.05, 0.18, 0.30),
];

/// Cloud silhouette (circles + base) in pixels, with radius growth `g`.
fn cloud_shape(p: &Painter, c: Pos2, s: f32, g: f32, dy: f32, col: Color32) {
    for (x, y, r) in CLOUD_BLOBS {
        p.circle_filled(c + Vec2::new(x, y) * s + Vec2::new(0.0, dy), r * s + g, col);
    }
    let body = Rect::from_min_max(
        c + Vec2::new(-0.62, 0.05) * s,
        c + Vec2::new(0.62, 0.42) * s,
    );
    p.rect_filled(
        body.expand(g).translate(Vec2::new(0.0, dy)),
        (0.2 * s).clamp(0.0, 255.0) as u8,
        col,
    );
}

fn bolt_polys(c: Pos2, s: f32) -> [Vec<Pos2>; 2] {
    let pt = |x: f32, y: f32| c + Vec2::new(x, y) * s;
    [
        vec![
            pt(0.05, -0.55),
            pt(0.25, -0.55),
            pt(0.05, -0.05),
            pt(-0.22, -0.05),
        ],
        vec![pt(-0.02, -0.1), pt(0.24, -0.1), pt(-0.12, 0.55)],
    ]
}

fn star_pts(c: Pos2, r: f32) -> Vec<Pos2> {
    (0..10)
        .map(|i| {
            let a = -PI / 2.0 + i as f32 * PI / 5.0;
            c + Vec2::angled(a) * if i % 2 == 0 { r } else { r * 0.45 }
        })
        .collect()
}

fn fan_fill(p: &Painter, c: Pos2, pts: &[Pos2], centre: Color32, rim: Color32) {
    let mut mesh = crate::draw::mesh_with_capacity(pts.len() + 1, pts.len() * 3);
    mesh.colored_vertex(c, centre);
    for q in pts {
        mesh.colored_vertex(*q, rim);
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
}

// ======================================================== weather elements

/// Weather icon building blocks. Positions are in unit space relative to the
/// icon centre; sizes are fractions of the icon size.
trait Ink {
    fn sun(&mut self, at: Vec2, r: f32);
    fn moon(&mut self, at: Vec2, r: f32);
    fn cloud(&mut self, at: Vec2, s: f32, dark: bool);
    fn drop(&mut self, at: Vec2, s: f32, freezing: bool);
    fn flake(&mut self, at: Vec2, s: f32);
    fn bolt(&mut self, at: Vec2, s: f32);
    fn fog(&mut self, y: f32, x0: f32, w: f32);
}

struct Vector<'a> {
    p: &'a Painter,
    c: Pos2,
    s: f32,
    style: Style,
}

impl Vector<'_> {
    fn pos(&self, at: Vec2) -> Pos2 {
        self.c + at * self.s
    }
}

impl Ink for Vector<'_> {
    fn sun(&mut self, at: Vec2, r: f32) {
        let (p, c, r) = (self.p, self.pos(at), r * self.s);
        match self.style {
            Style::Broadcast => {
                let w = (r * 0.14).max(1.5);
                for i in 0..8 {
                    let a = i as f32 / 8.0 * TAU + PI / 8.0;
                    let d = Vec2::angled(a);
                    let n = Vec2::angled(a + PI / 2.0);
                    let base = c + d * (r * 1.2);
                    let ray = vec![base + n * r * 0.26, c + d * (r * 1.75), base - n * r * 0.26];
                    p.add(Shape::convex_polygon(
                        ray.clone(),
                        Color32::WHITE,
                        st(w + 3.0, Color32::WHITE),
                    ));
                    p.add(Shape::convex_polygon(ray, hex(0xFF9C1A), st(w, INK)));
                }
                p.circle_filled(c, r + w + 1.8, Color32::WHITE);
                p.circle_filled(c, r + w, INK);
                p.circle_filled(c, r, hex(0xFFC21A));
                p.circle_filled(c + Vec2::new(-0.22, -0.22) * r, r * 0.5, hex(0xFFE57A));
            }
            Style::Aero => {
                glow(p, c, r * 0.9, r * 2.0, hex(0xFFC640), 120);
                glossy_disc(p, c, r, hex(0xFF8A00), hex(0xFFF3A0));
                ellipse(
                    p,
                    c + Vec2::new(0.0, -0.45) * r,
                    Vec2::new(0.62, 0.36) * r,
                    rgba(0xFFFFFF, 150),
                );
                p.circle_stroke(c, r, st(1.0, rgba(0xFFFFFF, 90)));
            }
            _ => {
                let rays = 12;
                for i in 0..rays {
                    let a = i as f32 / rays as f32 * TAU;
                    let d = Vec2::angled(a);
                    let n = Vec2::angled(a + PI / 2.0);
                    let base = c + d * (r * 1.18);
                    p.add(Shape::convex_polygon(
                        vec![base + n * r * 0.17, c + d * (r * 1.62), base - n * r * 0.17],
                        hex(0xFFB020),
                        st(0.8, hex(0xE07B00)),
                    ));
                }
                p.circle_filled(c, r * 1.04, hex(0xE88A00));
                glossy_disc(p, c, r, hex(0xFF9A00), hex(0xFFF27A));
                p.circle_filled(
                    c + Vec2::new(-0.35, -0.38) * r,
                    r * 0.22,
                    rgba(0xFFFFFF, 150),
                );
            }
        }
    }

    fn moon(&mut self, at: Vec2, r: f32) {
        let (p, c, r) = (self.p, self.pos(at), r * self.s);
        let (outer, inner) = crescent_pts(c, r);
        let n = outer.len();
        match self.style {
            Style::Broadcast => {
                // Layered filled crescents (white rim, dark ink, fill) avoid
                // the mitre spikes a thick outline would make at the tips.
                let w = (r * 0.12).max(1.5);
                for (grow, col) in [(w + 1.8, Color32::WHITE), (w, INK)] {
                    let (o, i) = crescent_pts(c - Vec2::new(grow * 0.5, 0.0), r + grow);
                    let i: Vec<Pos2> = i.iter().map(|q| *q + Vec2::new(grow * 0.2, 0.0)).collect();
                    p.add(Shape::mesh(strip_mesh(&o, &i, |_| col, |_| col)));
                }
                p.add(Shape::mesh(strip_mesh(
                    &outer,
                    &inner,
                    |_| hex(0xFFF09A),
                    |_| hex(0xFFF09A),
                )));
            }
            Style::Aero => {
                glow(
                    p,
                    c + Vec2::new(r * 0.3, 0.0),
                    r * 0.6,
                    r * 1.6,
                    hex(0xBFD8FF),
                    110,
                );
                p.add(Shape::mesh(strip_mesh(
                    &outer,
                    &inner,
                    |i| mix(hex(0xFFFFFF), hex(0xC7DAFF), i as f32 / n as f32),
                    |_| hex(0xFFFFFF),
                )));
            }
            _ => {
                p.add(Shape::mesh(strip_mesh(
                    &outer,
                    &inner,
                    |i| {
                        mix(
                            mix(hex(0xFFF7C2), hex(0xE9CF6A), i as f32 / n as f32),
                            hex(0xD8B84A),
                            0.25,
                        )
                    },
                    |i| mix(hex(0xFFF7C2), hex(0xE9CF6A), i as f32 / n as f32),
                )));
                p.add(Shape::line(outer, st(1.0, hex(0xC9A93A))));
            }
        }
    }

    fn cloud(&mut self, at: Vec2, s: f32, dark: bool) {
        let (p, c, s) = (self.p, self.pos(at), s * self.s);
        match self.style {
            Style::Broadcast => {
                let w = (s * 0.05).max(1.5);
                let (base, top) = if dark {
                    (hex(0x7C8BA3), hex(0xA9B6C8))
                } else {
                    (hex(0xCFDCEE), hex(0xFFFFFF))
                };
                cloud_shape(p, c, s, w + 1.8, 0.0, Color32::WHITE);
                cloud_shape(p, c, s, w, 0.0, INK);
                cloud_shape(p, c, s, 0.0, 0.0, base);
                for (x, y, r) in CLOUD_BLOBS.iter().take(3) {
                    p.circle_filled(c + Vec2::new(*x - 0.03, *y - 0.08) * s, r * s * 0.78, top);
                }
            }
            Style::Aero => {
                let (base, mid, top) = if dark {
                    (hex(0x7F8EA6), hex(0xA2B0C4), hex(0xC9D3E0))
                } else {
                    (hex(0xBCCDE4), hex(0xE3ECF8), hex(0xFFFFFF))
                };
                for k in 0..3 {
                    cloud_shape(
                        p,
                        c,
                        s,
                        2.0 - k as f32,
                        s * 0.06 + k as f32,
                        rgba(0x0A2A5A, 22),
                    );
                }
                cloud_shape(p, c, s, 0.0, 0.0, base);
                for (x, y, r) in CLOUD_BLOBS {
                    p.circle_filled(c + Vec2::new(x - 0.02, y - 0.05) * s, r * s * 0.88, mid);
                }
                for (x, y, r) in CLOUD_BLOBS.iter().take(3) {
                    p.circle_filled(c + Vec2::new(*x - 0.05, *y - 0.1) * s, r * s * 0.6, top);
                }
                // Glassy rim highlight along the top of the largest puff.
                let (x, y, r) = CLOUD_BLOBS[1];
                let pts: Vec<Pos2> = (0..=16)
                    .map(|i| {
                        c + Vec2::new(x, y) * s
                            + Vec2::angled(PI * 1.15 + i as f32 / 16.0 * PI * 0.7) * r * s * 0.92
                    })
                    .collect();
                p.add(Shape::line(pts, st(1.5, rgba(0xFFFFFF, 200))));
            }
            _ => {
                let (base, top, edge) = if dark {
                    (hex(0x6B7A90), hex(0xAEB9C9), hex(0x4D5A6E))
                } else {
                    (hex(0xB9C6D8), hex(0xFFFFFF), hex(0x8D9BB0))
                };
                cloud_shape(p, c, s, 1.5, 0.03 * s, edge);
                cloud_shape(p, c, s, 0.0, 0.0, base);
                for (x, y, r) in CLOUD_BLOBS {
                    p.circle_filled(
                        c + Vec2::new(x - 0.02, y - 0.06) * s,
                        r * s * 0.86,
                        mix(base, top, 0.75),
                    );
                }
                for (x, y, r) in CLOUD_BLOBS.iter().take(3) {
                    p.circle_filled(c + Vec2::new(*x - 0.05, *y - 0.1) * s, r * s * 0.55, top);
                }
            }
        }
    }

    fn drop(&mut self, at: Vec2, s: f32, freezing: bool) {
        let (p, c, s) = (self.p, self.pos(at), s * self.s);
        match self.style {
            Style::Broadcast => {
                let a = c + Vec2::new(0.5, -1.4) * s;
                let b = c + Vec2::new(-0.4, 0.9) * s;
                let w = (s * 0.9).max(2.0);
                p.line_segment([a, b], st(w + 5.0, Color32::WHITE));
                p.line_segment([a, b], st(w + 2.5, INK));
                p.line_segment(
                    [a, b],
                    st(
                        w,
                        if freezing {
                            hex(0x7FE6FF)
                        } else {
                            hex(0x3D8BFF)
                        },
                    ),
                );
            }
            Style::Aero => {
                let col = if freezing {
                    hex(0x8FE3F5)
                } else {
                    hex(0x2C7BE8)
                };
                let s = s * 1.15;
                p.add(Shape::convex_polygon(
                    vec![
                        c + Vec2::new(0.0, -1.9) * s,
                        c + Vec2::new(0.78, -0.1) * s,
                        c + Vec2::new(-0.78, -0.1) * s,
                    ],
                    col,
                    Stroke::NONE,
                ));
                glossy_disc(p, c, s * 0.82, col, mix(col, Color32::WHITE, 0.6));
                p.circle_filled(
                    c + Vec2::new(-0.3, -0.45) * s,
                    s * 0.22,
                    rgba(0xFFFFFF, 220),
                );
            }
            _ => {
                let col = if freezing {
                    hex(0x7FD3E8)
                } else {
                    hex(0x2F7BE6)
                };
                p.add(Shape::convex_polygon(
                    vec![
                        c + Vec2::new(0.0, -1.6) * s,
                        c + Vec2::new(0.75, -0.1) * s,
                        c + Vec2::new(-0.75, -0.1) * s,
                    ],
                    col,
                    Stroke::NONE,
                ));
                p.circle_filled(c, s * 0.8, col);
                p.circle_filled(c + Vec2::new(-0.3, -0.3) * s, s * 0.25, rgba(0xFFFFFF, 170));
            }
        }
    }

    fn flake(&mut self, at: Vec2, s: f32) {
        let (p, c, s) = (self.p, self.pos(at), s * self.s);
        let arms = |w: f32, col: Color32| {
            for i in 0..3 {
                let d = Vec2::angled(i as f32 * PI / 3.0 + PI / 2.0) * s;
                p.line_segment([c - d, c + d], st(w, col));
            }
        };
        match self.style {
            Style::Broadcast => {
                arms((s * 0.5).max(2.0) + 2.5, INK);
                arms((s * 0.5).max(2.0), Color32::WHITE);
            }
            Style::Aero => {
                arms(s * 0.9, rgba(0x6FB0FF, 60));
                arms(1.3, Color32::WHITE);
                p.circle_filled(c, s * 0.18, Color32::WHITE);
            }
            _ => {
                arms(2.6, hex(0x5B8BD9));
                arms(1.4, Color32::WHITE);
            }
        }
    }

    fn bolt(&mut self, at: Vec2, s: f32) {
        let (p, c, s) = (self.p, self.pos(at), s * self.s);
        match self.style {
            Style::Broadcast => {
                for poly in bolt_polys(c, s) {
                    p.add(Shape::convex_polygon(
                        poly.clone(),
                        Color32::WHITE,
                        st((s * 0.08).max(1.5) + 3.0, Color32::WHITE),
                    ));
                }
                for poly in bolt_polys(c, s) {
                    p.add(Shape::convex_polygon(
                        poly,
                        hex(0xFFE11A),
                        st((s * 0.08).max(1.5), INK),
                    ));
                }
            }
            Style::Aero => {
                glow(p, c, s * 0.2, s * 0.75, hex(0xFFE45C), 140);
                for poly in bolt_polys(c, s) {
                    p.add(Shape::convex_polygon(
                        poly,
                        hex(0xFFE96B),
                        st(0.8, rgba(0xFFFFFF, 200)),
                    ));
                }
            }
            _ => {
                for poly in bolt_polys(c, s) {
                    p.add(Shape::convex_polygon(
                        poly,
                        hex(0xFFD21F),
                        st(1.0, hex(0xC77700)),
                    ));
                }
            }
        }
    }

    fn fog(&mut self, y: f32, x0: f32, w: f32) {
        let (p, s) = (self.p, self.s);
        let a = self.pos(Vec2::new(x0, y));
        let b = self.pos(Vec2::new(x0 + w, y));
        match self.style {
            Style::Broadcast => {
                p.line_segment([a, b], st(s * 0.06 + 5.0, Color32::WHITE));
                p.line_segment([a, b], st(s * 0.06 + 2.5, INK));
                p.line_segment([a, b], st(s * 0.06, hex(0xD5DCE6)));
            }
            Style::Aero => {
                p.line_segment([a, b], st(s * 0.08, rgba(0xC8D4E4, 170)));
                p.line_segment([a, b], st(s * 0.03, rgba(0xFFFFFF, 200)));
            }
            _ => {
                p.line_segment([a, b], st(s * 0.05, hex(0x9AA6B6)));
            }
        }
    }
}

/// Flat, SF Symbols-like renderer (Yosemite and later).
struct Flat<'a> {
    p: &'a Painter,
    c: Pos2,
    s: f32,
}

impl Ink for Flat<'_> {
    fn sun(&mut self, at: Vec2, r: f32) {
        let (c, r) = (self.c + at * self.s, r * self.s);
        for i in 0..8 {
            let d = Vec2::angled(i as f32 * PI / 4.0);
            self.p.line_segment(
                [c + d * r * 1.35, c + d * r * 1.7],
                st(r * 0.2, hex(0xFFB800)),
            );
            self.p
                .circle_filled(c + d * r * 1.35, r * 0.1, hex(0xFFB800));
            self.p
                .circle_filled(c + d * r * 1.7, r * 0.1, hex(0xFFB800));
        }
        self.p.circle_filled(c, r, hex(0xFFC300));
    }
    fn moon(&mut self, at: Vec2, r: f32) {
        let (outer, inner) = crescent_pts(self.c + at * self.s, r * self.s);
        self.p.add(Shape::mesh(strip_mesh(
            &outer,
            &inner,
            |_| hex(0xF5C542),
            |_| hex(0xF5C542),
        )));
    }
    fn cloud(&mut self, at: Vec2, s: f32, dark: bool) {
        cloud_shape(
            self.p,
            self.c + at * self.s,
            s * self.s,
            0.0,
            0.0,
            if dark { hex(0x9AA5B4) } else { hex(0xCFD6E0) },
        );
    }
    fn drop(&mut self, at: Vec2, s: f32, freezing: bool) {
        let (c, s) = (self.c + at * self.s, s * self.s);
        let col = if freezing {
            hex(0x5AC8FA)
        } else {
            hex(0x1E90FF)
        };
        let (a, b) = (c + Vec2::new(0.35, -1.3) * s, c + Vec2::new(-0.25, 0.6) * s);
        self.p.line_segment([a, b], st(s * 1.1, col));
        self.p.circle_filled(a, s * 0.55, col);
        self.p.circle_filled(b, s * 0.55, col);
    }
    fn flake(&mut self, at: Vec2, s: f32) {
        let (c, s) = (self.c + at * self.s, s * self.s);
        for i in 0..3 {
            let d = Vec2::angled(i as f32 * PI / 3.0 + PI / 2.0) * s;
            self.p
                .line_segment([c - d, c + d], st((s * 0.3).max(1.4), hex(0x5AC8FA)));
        }
    }
    fn bolt(&mut self, at: Vec2, s: f32) {
        for poly in bolt_polys(self.c + at * self.s, s * self.s) {
            self.p
                .add(Shape::convex_polygon(poly, hex(0xFFC300), Stroke::NONE));
        }
    }
    fn fog(&mut self, y: f32, x0: f32, w: f32) {
        let a = self.c + Vec2::new(x0, y) * self.s;
        let b = self.c + Vec2::new(x0 + w, y) * self.s;
        let wd = self.s * 0.055;
        self.p.line_segment([a, b], st(wd, hex(0xA9B3C0)));
        self.p.circle_filled(a, wd / 2.0, hex(0xA9B3C0));
        self.p.circle_filled(b, wd / 2.0, hex(0xA9B3C0));
    }
}

/// Windows 95-style pixel-art renderer.
/// Each element is drawn in its own outlined layer.
struct Pixels<'a>(&'a mut Canvas);

impl Ink for Pixels<'_> {
    fn sun(&mut self, at: Vec2, r: f32) {
        self.0.layer(|cv| cv.sun(at, r));
    }
    fn moon(&mut self, at: Vec2, r: f32) {
        self.0.layer(|cv| cv.moon(at, r));
    }
    fn cloud(&mut self, at: Vec2, s: f32, dark: bool) {
        self.0.layer(|cv| cv.cloud(at, s, dark));
    }
    fn drop(&mut self, at: Vec2, s: f32, freezing: bool) {
        self.0.layer(|cv| Ink::drop(cv, at, s, freezing));
    }
    fn flake(&mut self, at: Vec2, s: f32) {
        self.0.layer(|cv| cv.flake(at, s));
    }
    fn bolt(&mut self, at: Vec2, s: f32) {
        self.0.layer(|cv| cv.bolt(at, s));
    }
    fn fog(&mut self, y: f32, x0: f32, w: f32) {
        self.0.layer(|cv| cv.fog(y, x0, w));
    }
}

impl Ink for Canvas {
    fn sun(&mut self, at: Vec2, r: f32) {
        for i in 0..8 {
            let d = Vec2::angled(i as f32 * PI / 4.0);
            self.line(
                at + d * r * 1.25,
                at + d * r * 1.7,
                0.07,
                pal().yellow,
                true,
            );
        }
        self.disc(at, r, pal().yellow, true);
        let shade = r * 0.55;
        self.shade(pal().olive, move |p, _, _| {
            (p - at).length() <= r && (p - at).x + (p - at).y > shade
        });
    }
    fn moon(&mut self, at: Vec2, r: f32) {
        self.disc(at, r, pal().yellow, true);
        let cut = at + Vec2::new(-r * 0.55, -r * 0.15);
        self.clear(move |p| (p - cut).length() <= r * 0.85);
    }
    fn cloud(&mut self, at: Vec2, s: f32, dark: bool) {
        let (top, bottom) = if dark {
            (pal().silver, pal().gray)
        } else {
            (pal().white, pal().silver)
        };
        for (x, y, r) in CLOUD_BLOBS {
            self.disc(at + Vec2::new(x, y) * s, r * s, top, true);
        }
        self.rect(
            at + Vec2::new(-0.62, 0.05) * s,
            at + Vec2::new(0.62, 0.42) * s,
            top,
            true,
        );
        let mid = at.y + 0.12 * s;
        let low = at.y + 0.24 * s;
        // Dithered transition band, then solid shade underneath.
        self.shade(bottom, move |p, i, j| {
            p.y > low || (p.y > mid && (i + j) % 2 == 0)
        });
    }
    fn drop(&mut self, at: Vec2, s: f32, freezing: bool) {
        let col = if freezing { pal().aqua } else { pal().blue };
        self.line(
            at + Vec2::new(0.0, -s * 1.4),
            at + Vec2::new(0.0, s * 0.6),
            s * 1.2,
            col,
            false,
        );
    }
    fn flake(&mut self, at: Vec2, s: f32) {
        for i in 0..4 {
            let d = Vec2::angled(i as f32 * PI / 4.0) * s;
            self.line(at - d, at + d, 0.05, pal().white, true);
        }
    }
    fn bolt(&mut self, at: Vec2, s: f32) {
        let [a, b] = bolt_polys(Pos2::ZERO + at, s);
        self.poly(
            &a.iter().map(|p| p.to_vec2()).collect::<Vec<_>>(),
            pal().yellow,
            true,
        );
        self.poly(
            &b.iter().map(|p| p.to_vec2()).collect::<Vec<_>>(),
            pal().yellow,
            true,
        );
    }
    fn fog(&mut self, y: f32, x0: f32, w: f32) {
        self.line(
            Vec2::new(x0, y),
            Vec2::new(x0 + w, y),
            0.06,
            pal().gray,
            false,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Sky {
    Clear,
    Partly,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Freezing,
    Snow,
    Thunder,
}

fn sky(code: Option<f64>) -> Sky {
    match code.map(|c| c as i32).unwrap_or(-1) {
        0 => Sky::Clear,
        1 | 2 => Sky::Partly,
        3 => Sky::Cloudy,
        45 | 48 => Sky::Fog,
        51 | 53 | 55 => Sky::Drizzle,
        56 | 57 | 66 | 67 => Sky::Freezing,
        61 | 63 | 65 | 80 | 81 | 82 => Sky::Rain,
        71 | 73 | 75 | 77 | 85 | 86 => Sky::Snow,
        95 | 96 | 99 => Sky::Thunder,
        _ => Sky::Cloudy,
    }
}

/// Shared layout of every weather icon (unit space).
fn compose(ink: &mut dyn Ink, kind: Sky, is_day: bool) {
    let celestial = |ink: &mut dyn Ink, at: Vec2, r: f32| {
        if is_day {
            ink.sun(at, r)
        } else {
            ink.moon(at, r)
        }
    };
    let v = Vec2::new;
    match kind {
        Sky::Clear => celestial(ink, v(0.0, 0.0), 0.27),
        Sky::Partly => {
            celestial(ink, v(-0.14, -0.14), 0.21);
            ink.cloud(v(0.08, 0.1), 0.62, false);
        }
        Sky::Cloudy => {
            ink.cloud(v(0.14, -0.12), 0.5, true);
            ink.cloud(v(-0.04, 0.06), 0.72, false);
        }
        Sky::Fog => {
            ink.cloud(v(0.0, -0.12), 0.62, false);
            for (i, w) in [0.62, 0.5, 0.58].iter().enumerate() {
                let x0 = -w / 2.0 + if i == 1 { 0.06 } else { 0.0 };
                ink.fog(0.18 + i as f32 * 0.1, x0, *w);
            }
        }
        Sky::Drizzle | Sky::Rain | Sky::Freezing | Sky::Thunder => {
            ink.cloud(v(0.0, -0.14), 0.72, kind != Sky::Drizzle);
            if kind == Sky::Thunder {
                ink.bolt(v(0.02, 0.24), 0.42);
            }
            let drops: &[(f32, f32)] = match kind {
                Sky::Drizzle => &[(-0.18, 0.3), (0.12, 0.36)],
                Sky::Thunder => &[(-0.24, 0.3), (0.26, 0.32)],
                _ => &[(-0.24, 0.3), (0.0, 0.38), (0.24, 0.3)],
            };
            for &(x, y) in drops {
                ink.drop(v(x, y), 0.055, kind == Sky::Freezing);
            }
            if kind == Sky::Freezing {
                ink.flake(v(0.12, 0.42), 0.07);
            }
        }
        Sky::Snow => {
            ink.cloud(v(0.0, -0.14), 0.72, false);
            for (x, y) in [(-0.22, 0.3), (0.02, 0.4), (0.24, 0.3)] {
                ink.flake(v(x, y), 0.08);
            }
        }
    }
}

/// Paint a weather icon for a WMO code into a square of side `size` centred at `c`.
pub fn weather_icon(p: &Painter, c: Pos2, size: f32, code: Option<f64>, is_day: bool) {
    let kind = sky(code);
    match style() {
        Style::Classic => {
            let n = grid_for(size);
            pixel_cached(
                PixelKey::Weather(kind, is_day, n),
                p,
                Rect::from_center_size(c, Vec2::splat(size)),
                || {
                    let mut cv = Canvas::new(n);
                    compose(&mut Pixels(&mut cv), kind, is_day);
                    cv
                },
            );
        }
        _ if flat() => compose(&mut Flat { p, c, s: size }, kind, is_day),
        s => compose(
            &mut Vector {
                p,
                c,
                s: size,
                style: s,
            },
            kind,
            is_day,
        ),
    }
}

// ============================================================ small icons

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Star(bool),
    Home,
    Gear,
    Pin,
    /// Crosshair: "My location".
    Locate,
    Refresh,
    Speaker,
}

pub fn star(p: &Painter, c: Pos2, r: f32, filled: bool) {
    draw_icon(p, c, r / 0.55, Icon::Star(filled), Color32::BLACK);
}

/// Pixel-art versions of the small icons (unit space, 16x16 grid).
fn pixel_icon(cv: &mut Canvas, icon: Icon) {
    let v = Vec2::new;
    match icon {
        Icon::Star(filled) => {
            let pts: Vec<Vec2> = star_pts(Pos2::ZERO, 0.46)
                .iter()
                .map(|p| p.to_vec2())
                .collect();
            if filled {
                cv.poly(&pts, pal().yellow, true);
                cv.shade(pal().olive, |p, _, _| p.x + p.y > 0.22);
            } else {
                cv.poly(&pts, pal().silver, true);
            }
        }
        Icon::Home => {
            cv.poly(
                &[v(0.0, -0.44), v(0.46, 0.02), v(-0.46, 0.02)],
                pal().red,
                true,
            );
            cv.rect(v(-0.34, 0.02), v(0.34, 0.42), pal().white, true);
            cv.rect(v(-0.09, 0.16), v(0.09, 0.42), pal().maroon, false);
            cv.rect(v(0.15, 0.1), v(0.27, 0.22), pal().teal, false);
        }
        Icon::Gear => {
            for i in 0..8 {
                let d = Vec2::angled(i as f32 * PI / 4.0);
                cv.line(d * 0.22, d * 0.44, 0.15, pal().gray, true);
            }
            cv.disc(Vec2::ZERO, 0.3, pal().silver, true);
            cv.shade(pal().gray, |p, _, _| p.x + p.y > 0.15);
            cv.clear(|p| p.length() <= 0.11);
        }
        Icon::Pin => {
            cv.poly(
                &[v(-0.18, 0.0), v(0.18, 0.0), v(0.0, 0.46)],
                pal().red,
                true,
            );
            cv.disc(v(0.0, -0.14), 0.3, pal().red, true);
            cv.shade(pal().maroon, |p, _, _| p.x > 0.1);
            cv.disc(v(0.0, -0.14), 0.1, pal().white, false);
        }
        Icon::Locate => {
            cv.disc(Vec2::ZERO, 0.34, pal().blue, true);
            cv.disc(Vec2::ZERO, 0.22, pal().white, false);
            cv.disc(Vec2::ZERO, 0.11, pal().blue, false);
            for d in [v(1.0, 0.0), v(-1.0, 0.0), v(0.0, 1.0), v(0.0, -1.0)] {
                cv.line(d * 0.3, d * 0.47, 0.09, pal().blue, false);
            }
        }
        Icon::Refresh => {
            for i in 0..14 {
                let a = -PI * 0.2 + i as f32 / 13.0 * PI * 1.5;
                cv.disc(Vec2::angled(a) * 0.3, 0.08, pal().green, true);
            }
            let a = -PI * 0.2 + PI * 1.6;
            let end = Vec2::angled(a) * 0.3;
            let d = Vec2::angled(a + PI / 2.0);
            let n = Vec2::angled(a);
            cv.poly(
                &[end + d * 0.22, end + n * 0.2, end - n * 0.2],
                pal().green,
                true,
            );
        }
        Icon::Speaker => {
            cv.poly(
                &[
                    v(-0.4, -0.12),
                    v(-0.16, -0.12),
                    v(0.06, -0.36),
                    v(0.06, 0.36),
                    v(-0.16, 0.12),
                    v(-0.4, 0.12),
                ],
                pal().gray,
                true,
            );
            cv.line(v(0.2, -0.16), v(0.2, 0.16), 0.08, pal().black, false);
            cv.line(v(0.34, -0.28), v(0.34, 0.28), 0.08, pal().black, false);
        }
    }
}

pub fn draw_icon(p: &Painter, c: Pos2, s: f32, icon: Icon, col: Color32) {
    if flat() {
        flat_icon(p, c, s, icon, col);
        return;
    }
    let sty = style();
    if sty == Style::Classic {
        let px = (s / 16.0).round().max(1.0) * 16.0;
        pixel_cached(
            PixelKey::Small(icon),
            p,
            Rect::from_center_size(c, Vec2::splat(px)),
            || {
                let mut cv = Canvas::new(16);
                pixel_icon(&mut cv, icon);
                cv.outline();
                cv
            },
        );
        return;
    }
    let cast = sty == Style::Broadcast;
    let aero = sty == Style::Aero;
    let ink_w = (s * 0.09).max(1.5);
    match icon {
        Icon::Star(filled) => {
            let r = s * 0.55;
            let pts = star_pts(c, r);
            if !filled {
                p.add(Shape::closed_line(
                    pts,
                    st(
                        if cast { 2.0 } else { 1.4 },
                        if cast { Color32::WHITE } else { hex(0x8A8A8A) },
                    ),
                ));
                return;
            }
            if aero {
                glow(p, c, r * 0.5, r * 1.45, hex(0xFFD24A), 110);
            }
            if cast {
                fan_fill(p, c, &pts, hex(0xFFD21F), hex(0xFFD21F));
                p.add(Shape::closed_line(pts, st(ink_w, INK)));
            } else {
                fan_fill(
                    p,
                    c + Vec2::new(-0.15, -0.2) * r,
                    &pts,
                    if aero { hex(0xFFFBD0) } else { hex(0xFFF6B0) },
                    if aero { hex(0xE89400) } else { hex(0xF2A000) },
                );
                p.add(Shape::closed_line(
                    pts,
                    st(
                        1.0,
                        if aero {
                            rgba(0xFFFFFF, 160)
                        } else {
                            hex(0xA86A00)
                        },
                    ),
                ));
            }
        }
        Icon::Home => {
            let roof = vec![
                c + Vec2::new(0.0, -0.5) * s,
                c + Vec2::new(0.55, 0.02) * s,
                c + Vec2::new(-0.55, 0.02) * s,
            ];
            let body =
                Rect::from_min_max(c + Vec2::new(-0.38, 0.0) * s, c + Vec2::new(0.38, 0.45) * s);
            let door = Rect::from_min_max(
                c + Vec2::new(-0.09, 0.17) * s,
                c + Vec2::new(0.09, 0.45) * s,
            );
            if cast {
                p.rect_filled(body, 0, hex(0xFFF1C9));
                p.rect_stroke(body, 0, st(ink_w, INK), StrokeKind::Middle);
                p.add(Shape::convex_polygon(roof, hex(0xFF6A1A), st(ink_w, INK)));
                p.rect_filled(door, 0, INK);
            } else {
                if aero {
                    p.rect_filled(body.translate(Vec2::new(1.0, 2.0)), 2, rgba(0x000000, 40));
                }
                let roof_col = if aero { hex(0x2F6FC9) } else { hex(0xC0392B) };
                crate::draw::vgrad(
                    p,
                    body,
                    [0.0; 4],
                    &[
                        (0.0, hex(0xFFF8E8)),
                        (1.0, if aero { hex(0xDDE6F2) } else { hex(0xE6CF9A) }),
                    ],
                );
                p.rect_stroke(
                    body,
                    0,
                    st(1.0, if aero { hex(0x7A8FAF) } else { hex(0x7A5A20) }),
                    StrokeKind::Inside,
                );
                p.add(Shape::convex_polygon(
                    roof.clone(),
                    roof_col,
                    st(1.0, mix(roof_col, Color32::BLACK, 0.4)),
                ));
                if aero {
                    p.add(Shape::convex_polygon(
                        vec![
                            roof[0],
                            roof[0] + Vec2::new(0.3, 0.27) * s,
                            roof[0] + Vec2::new(-0.3, 0.27) * s,
                        ],
                        rgba(0xFFFFFF, 70),
                        Stroke::NONE,
                    ));
                }
                p.rect_filled(door, 0, if aero { hex(0x3A5F8F) } else { hex(0x7A4A20) });
            }
        }
        Icon::Gear => {
            let (tooth, body_o, body_i) = if cast {
                (hex(0xC9D3E0), hex(0xC9D3E0), hex(0xC9D3E0))
            } else if aero {
                (hex(0x5C7698), hex(0x4C6A90), hex(0xD2E2F5))
            } else {
                (hex(0x6B7280), hex(0x5A616E), hex(0xC9CED6))
            };
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                let d = Vec2::angled(a);
                let n = Vec2::angled(a + PI / 2.0);
                let pts = vec![
                    c + d * s * 0.3 + n * s * 0.1,
                    c + d * s * 0.5 + n * s * 0.08,
                    c + d * s * 0.5 - n * s * 0.08,
                    c + d * s * 0.3 - n * s * 0.1,
                ];
                p.add(Shape::convex_polygon(
                    pts,
                    tooth,
                    if cast {
                        st(ink_w * 0.8, INK)
                    } else {
                        Stroke::NONE
                    },
                ));
            }
            if cast {
                p.circle_filled(c, s * 0.36 + ink_w * 0.8, INK);
                p.circle_filled(c, s * 0.36, body_o);
                p.circle_filled(c, s * 0.13 + ink_w * 0.8, INK);
            } else {
                glossy_disc(p, c, s * 0.36, body_o, body_i);
            }
            p.circle_filled(c, s * 0.13, col);
        }
        Icon::Pin => {
            let head = c + Vec2::new(0.0, -0.12) * s;
            let tip = vec![
                c + Vec2::new(-0.2, 0.05) * s,
                c + Vec2::new(0.2, 0.05) * s,
                c + Vec2::new(0.0, 0.5) * s,
            ];
            if cast {
                p.add(Shape::convex_polygon(tip, hex(0xFF3B2F), st(ink_w, INK)));
                p.circle_filled(head, s * 0.3 + ink_w, INK);
                p.circle_filled(head, s * 0.3, hex(0xFF3B2F));
                p.circle_filled(head, s * 0.1, Color32::WHITE);
            } else {
                if aero {
                    ellipse(
                        p,
                        c + Vec2::new(0.06, 0.5) * s,
                        Vec2::new(0.22, 0.07) * s,
                        rgba(0x000000, 50),
                    );
                }
                p.add(Shape::convex_polygon(tip, hex(0xC0392B), Stroke::NONE));
                glossy_disc(p, head, s * 0.3, hex(0xA82315), hex(0xFF7A66));
                p.circle_filled(
                    head + Vec2::new(-0.08, -0.09) * s,
                    s * if aero { 0.12 } else { 0.08 },
                    rgba(0xFFFFFF, 190),
                );
                if !aero {
                    p.circle_filled(head, s * 0.1, Color32::WHITE);
                }
            }
        }
        Icon::Locate => {
            let blue = if cast {
                hex(0x9FD0FF)
            } else if aero {
                hex(0x2A7FD4)
            } else {
                hex(0x1F5FC4)
            };
            if cast {
                crosshair(p, c, s, s * 0.11 + 2.5, INK);
            }
            crosshair(p, c, s, s * 0.11, blue);
        }
        Icon::Refresh => {
            let col = if aero {
                hex(0x2A7FD4)
            } else if cast {
                hex(0x4CE04C)
            } else {
                hex(0x2E8B2E)
            };
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| c + Vec2::angled(-PI * 0.2 + i as f32 / 20.0 * PI * 1.6) * s * 0.35)
                .collect();
            let end = pts[pts.len() - 1];
            let a = -PI * 0.2 + PI * 1.6;
            let d = Vec2::angled(a + PI / 2.0);
            let n = Vec2::angled(a);
            let head = vec![end + d * s * 0.22, end + n * s * 0.19, end - n * s * 0.19];
            if cast {
                p.add(Shape::line(pts.clone(), st(s * 0.14 + 2.5, INK)));
                p.add(Shape::convex_polygon(head.clone(), INK, st(2.5, INK)));
            }
            p.add(Shape::line(
                pts.clone(),
                st(if cast { s * 0.14 } else { 2.4 }, col),
            ));
            p.add(Shape::convex_polygon(head, col, Stroke::NONE));
            if aero {
                p.add(Shape::line(pts, st(0.8, rgba(0xFFFFFF, 160))));
            }
        }
        Icon::Speaker => {
            let body = vec![
                c + Vec2::new(-0.4, -0.12) * s,
                c + Vec2::new(-0.18, -0.12) * s,
                c + Vec2::new(0.05, -0.35) * s,
                c + Vec2::new(0.05, 0.35) * s,
                c + Vec2::new(-0.18, 0.12) * s,
                c + Vec2::new(-0.4, 0.12) * s,
            ];
            let fill = if aero { hex(0x4C6A90) } else { col };
            p.add(Shape::convex_polygon(
                body,
                fill,
                if cast { st(1.0, INK) } else { Stroke::NONE },
            ));
            for r in [0.22, 0.38] {
                let pts: Vec<Pos2> = (0..=10)
                    .map(|i| {
                        c + Vec2::new(0.08, 0.0) * s
                            + Vec2::angled(-PI / 4.0 + i as f32 / 10.0 * PI / 2.0) * r * s
                    })
                    .collect();
                p.add(Shape::line(pts, st(1.5, fill)));
            }
        }
    }
}

/// Ring with four ticks and a centre dot.
fn crosshair(p: &Painter, c: Pos2, s: f32, w: f32, col: Color32) {
    p.circle_stroke(c, s * 0.3, st(w, col));
    p.circle_filled(c, s * 0.06 + w * 0.5, col);
    for i in 0..4 {
        let d = Vec2::angled(i as f32 * PI / 2.0);
        p.line_segment([c + d * s * 0.3, c + d * s * 0.5], st(w, col));
    }
}

/// SF Symbols-like flat versions of the small icons.
fn flat_icon(p: &Painter, c: Pos2, s: f32, icon: Icon, col: Color32) {
    match icon {
        Icon::Star(filled) => {
            let pts = star_pts(c, s * 0.55);
            if filled {
                fan_fill(p, c, &pts, hex(0xFFCC00), hex(0xFFCC00));
            } else {
                p.add(Shape::closed_line(pts, st(1.4, hex(0x8E8E93))));
            }
        }
        Icon::Home => {
            let ink = hex(0x5A6B80);
            p.add(Shape::convex_polygon(
                vec![
                    c + Vec2::new(0.0, -0.5) * s,
                    c + Vec2::new(0.55, 0.02) * s,
                    c + Vec2::new(-0.55, 0.02) * s,
                ],
                ink,
                Stroke::NONE,
            ));
            p.rect_filled(
                Rect::from_min_max(
                    c + Vec2::new(-0.38, -0.02) * s,
                    c + Vec2::new(0.38, 0.45) * s,
                ),
                2,
                ink,
            );
            p.rect_filled(
                Rect::from_min_max(
                    c + Vec2::new(-0.09, 0.17) * s,
                    c + Vec2::new(0.09, 0.45) * s,
                ),
                1,
                Color32::WHITE,
            );
        }
        Icon::Gear => {
            let ink = hex(0x8E8E93);
            for i in 0..8 {
                let d = Vec2::angled(i as f32 * PI / 4.0);
                p.line_segment([c + d * s * 0.28, c + d * s * 0.48], st(s * 0.16, ink));
            }
            p.circle_filled(c, s * 0.34, ink);
            p.circle_filled(c, s * 0.13, col);
        }
        Icon::Pin => {
            let red = hex(0xFF3B30);
            p.add(Shape::convex_polygon(
                vec![
                    c + Vec2::new(-0.2, 0.05) * s,
                    c + Vec2::new(0.2, 0.05) * s,
                    c + Vec2::new(0.0, 0.5) * s,
                ],
                red,
                Stroke::NONE,
            ));
            p.circle_filled(c + Vec2::new(0.0, -0.12) * s, s * 0.3, red);
            p.circle_filled(c + Vec2::new(0.0, -0.12) * s, s * 0.11, Color32::WHITE);
        }
        Icon::Locate => crosshair(p, c, s, s * 0.09, hex(0x007AFF)),
        Icon::Refresh => {
            let blue = hex(0x007AFF);
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| c + Vec2::angled(-PI * 0.2 + i as f32 / 20.0 * PI * 1.6) * s * 0.35)
                .collect();
            let end = pts[pts.len() - 1];
            let a = -PI * 0.2 + PI * 1.6;
            let (d, n) = (Vec2::angled(a + PI / 2.0), Vec2::angled(a));
            p.add(Shape::line(pts, st(s * 0.12, blue)));
            p.add(Shape::convex_polygon(
                vec![end + d * s * 0.22, end + n * s * 0.19, end - n * s * 0.19],
                blue,
                Stroke::NONE,
            ));
        }
        Icon::Speaker => {
            let ink = hex(0x8E8E93);
            let body = vec![
                c + Vec2::new(-0.4, -0.12) * s,
                c + Vec2::new(-0.18, -0.12) * s,
                c + Vec2::new(0.05, -0.35) * s,
                c + Vec2::new(0.05, 0.35) * s,
                c + Vec2::new(-0.18, 0.12) * s,
                c + Vec2::new(-0.4, 0.12) * s,
            ];
            p.add(Shape::convex_polygon(body, ink, Stroke::NONE));
            for r in [0.22, 0.38] {
                let pts: Vec<Pos2> = (0..=10)
                    .map(|i| {
                        c + Vec2::new(0.08, 0.0) * s
                            + Vec2::angled(-PI / 4.0 + i as f32 / 10.0 * PI / 2.0) * r * s
                    })
                    .collect();
                p.add(Shape::line(pts, st(1.6, ink)));
            }
        }
    }
}

// ------------------------------------------------------ message-box icons

/// Information icon: blue disc with a white "i".
pub fn info_icon(p: &Painter, c: Pos2, r: f32) {
    if flat() {
        p.circle_filled(c, r, hex(0x007AFF));
        crate::draw::text(
            p,
            c + Vec2::new(0.0, 0.5),
            Align2::CENTER_CENTER,
            "i",
            r * 1.3,
            Color32::WHITE,
            true,
            None,
        );
        return;
    }
    match style() {
        Style::Classic => {
            pixel_cached(
                PixelKey::Info,
                p,
                Rect::from_center_size(c, Vec2::splat(((r * 2.2) / 16.0).round().max(1.0) * 16.0)),
                || {
                    let mut cv = Canvas::new(16);
                    cv.disc(Vec2::ZERO, 0.44, pal().white, true);
                    cv.rect(
                        Vec2::new(-0.06, -0.06),
                        Vec2::new(0.06, 0.28),
                        pal().blue,
                        false,
                    );
                    cv.rect(
                        Vec2::new(-0.06, -0.28),
                        Vec2::new(0.06, -0.16),
                        pal().blue,
                        false,
                    );
                    cv.outline();
                    cv
                },
            );
        }
        Style::Broadcast => {
            p.circle_filled(c, r + 1.5, INK);
            p.circle_filled(c, r, hex(0x2F7BFF));
            p.circle_filled(c + Vec2::new(-0.3, -0.3) * r, r * 0.35, rgba(0xFFFFFF, 70));
            crate::draw::text(
                p,
                c + Vec2::new(0.0, 0.5),
                Align2::CENTER_CENTER,
                "i",
                r * 1.35,
                Color32::WHITE,
                true,
                None,
            );
        }
        Style::Aero => {
            glow(p, c, r, r * 1.5, hex(0x5AA9FF), 70);
            glossy_disc(p, c, r, hex(0x1250B0), hex(0x6FC0FF));
            ellipse(
                p,
                c + Vec2::new(0.0, -0.52) * r,
                Vec2::new(0.55, 0.26) * r,
                rgba(0xFFFFFF, 100),
            );
            p.circle_stroke(c, r, st(1.0, rgba(0xFFFFFF, 140)));
            crate::draw::text(
                p,
                c + Vec2::new(0.0, 0.8),
                Align2::CENTER_CENTER,
                "i",
                r * 1.3,
                Color32::WHITE,
                true,
                Some(rgba(0x002050, 120)),
            );
        }
        Style::Xp => {
            glossy_disc(p, c, r, hex(0x1D4FB8), hex(0x7FB2FF));
            crate::draw::text(
                p,
                c + Vec2::new(0.0, 0.5),
                Align2::CENTER_CENTER,
                "i",
                r * 1.3,
                Color32::WHITE,
                true,
                None,
            );
        }
    }
}

/// Error icon: red disc with a white X.
pub fn error_icon(p: &Painter, c: Pos2, r: f32) {
    let x = |w: f32, col: Color32| {
        let s = r * 0.42;
        p.line_segment([c + Vec2::new(-s, -s), c + Vec2::new(s, s)], st(w, col));
        p.line_segment([c + Vec2::new(s, -s), c + Vec2::new(-s, s)], st(w, col));
    };
    if flat() {
        p.circle_filled(c, r, hex(0xFF3B30));
        x(r * 0.2, Color32::WHITE);
        return;
    }
    match style() {
        Style::Classic => {
            pixel_cached(
                PixelKey::Error,
                p,
                Rect::from_center_size(c, Vec2::splat(((r * 2.2) / 16.0).round().max(1.0) * 16.0)),
                || {
                    let mut cv = Canvas::new(16);
                    cv.disc(Vec2::ZERO, 0.44, pal().red, true);
                    cv.line(
                        Vec2::new(-0.2, -0.2),
                        Vec2::new(0.2, 0.2),
                        0.1,
                        pal().white,
                        false,
                    );
                    cv.line(
                        Vec2::new(0.2, -0.2),
                        Vec2::new(-0.2, 0.2),
                        0.1,
                        pal().white,
                        false,
                    );
                    cv.outline();
                    cv
                },
            );
        }
        Style::Broadcast => {
            p.circle_filled(c, r + 1.5, INK);
            p.circle_filled(c, r, hex(0xE8231A));
            x(r * 0.28, Color32::WHITE);
        }
        Style::Aero => {
            glow(p, c, r, r * 1.5, hex(0xFF4A3A), 70);
            glossy_disc(p, c, r, hex(0x9E0F0F), hex(0xFF7A6A));
            ellipse(
                p,
                c + Vec2::new(0.0, -0.45) * r,
                Vec2::new(0.68, 0.38) * r,
                rgba(0xFFFFFF, 120),
            );
            p.circle_stroke(c, r, st(1.0, rgba(0xFFFFFF, 140)));
            x(r * 0.22, Color32::WHITE);
        }
        Style::Xp => {
            p.circle_filled(c + Vec2::new(1.5, 2.0), r, rgba(0x000000, 60));
            glossy_disc(p, c, r, hex(0xB01010), hex(0xFF6A5A));
            x(r * 0.22, Color32::WHITE);
        }
    }
}

/// Warning icon: yellow triangle with a black "!".
pub fn warning_icon(p: &Painter, c: Pos2, s: f32) {
    let tri = vec![
        c + Vec2::new(0.0, -s * 0.55),
        c + Vec2::new(s * 0.6, s * 0.45),
        c + Vec2::new(-s * 0.6, s * 0.45),
    ];
    let mark = |col: Color32| {
        p.line_segment(
            [c + Vec2::new(0.0, -s * 0.22), c + Vec2::new(0.0, s * 0.12)],
            st(s * 0.12, col),
        );
        p.circle_filled(c + Vec2::new(0.0, s * 0.28), s * 0.065, col);
    };
    if flat() {
        p.add(Shape::convex_polygon(
            tri,
            hex(0xFFCC00),
            st(s * 0.06, hex(0xFFCC00)),
        ));
        mark(hex(0x1C1C1E));
        return;
    }
    match style() {
        Style::Classic => {
            pixel_cached(
                PixelKey::Warning,
                p,
                Rect::from_center_size(c, Vec2::splat((s / 16.0).round().max(1.0) * 16.0)),
                || {
                    let mut cv = Canvas::new(16);
                    cv.poly(
                        &[
                            Vec2::new(0.0, -0.46),
                            Vec2::new(0.47, 0.4),
                            Vec2::new(-0.47, 0.4),
                        ],
                        pal().yellow,
                        true,
                    );
                    cv.rect(
                        Vec2::new(-0.04, -0.18),
                        Vec2::new(0.04, 0.12),
                        pal().black,
                        false,
                    );
                    cv.rect(
                        Vec2::new(-0.04, 0.2),
                        Vec2::new(0.04, 0.3),
                        pal().black,
                        false,
                    );
                    cv.outline();
                    cv
                },
            );
        }
        Style::Broadcast => {
            p.add(Shape::convex_polygon(
                tri,
                hex(0xFFD21F),
                st((s * 0.1).max(1.5), INK),
            ));
            mark(INK);
        }
        Style::Aero => {
            p.add(Shape::convex_polygon(
                tri.iter().map(|q| *q + Vec2::new(1.0, 1.5)).collect(),
                rgba(0x000000, 50),
                Stroke::NONE,
            ));
            let mut mesh = Mesh::default();
            mesh.colored_vertex(tri[0], hex(0xFFF2A0));
            mesh.colored_vertex(tri[1], hex(0xF0A800));
            mesh.colored_vertex(tri[2], hex(0xF0A800));
            mesh.add_triangle(0, 1, 2);
            p.add(Shape::mesh(mesh));
            p.add(Shape::closed_line(tri, st(1.0, hex(0xB57A00))));
            mark(hex(0x2A2A2A));
        }
        Style::Xp => {
            p.add(Shape::convex_polygon(
                tri,
                hex(0xFFD21F),
                st(1.2, hex(0x8A5A00)),
            ));
            mark(Color32::BLACK);
        }
    }
}

// ------------------------------------------------------------ misc icons

/// Small moon phase disc: `phase` 0..1 (0 = new, 0.5 = full).
pub fn moon_phase_icon(p: &Painter, c: Pos2, r: f32, phase: f32) {
    let waxing = phase < 0.5;
    let k = (TAU * phase).cos();
    if style() == Style::Classic {
        // Phase only changes visibly on a 12-pixel grid every few hours.
        let bucket = (phase * 200.0) as u16;
        pixel_cached(
            PixelKey::Moon(bucket),
            p,
            Rect::from_center_size(c, Vec2::splat(r * 2.4)),
            || {
                let mut cv = Canvas::new(12);
                cv.disc(Vec2::ZERO, 0.46, pal().navy, true);
                cv.shade(pal().yellow, |q, _, _| {
                    let y = q.y / 0.46;
                    let xr = (1.0 - y * y).max(0.0).sqrt() * 0.46;
                    let term = xr * k;
                    if waxing {
                        q.x >= term.min(xr) && q.x <= xr
                    } else {
                        q.x <= -term.min(xr) && q.x >= -xr
                    }
                });
                cv.outline();
                cv
            },
        );
        return;
    }
    if style() == Style::Aero {
        glow(p, c, r, r * 1.6, hex(0xD8E6FF), 80);
    }
    p.circle_filled(c, r, hex(0x2B2F45));
    let n = 40;
    let outer: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = -PI / 2.0 + PI * i as f32 / n as f32;
            let xr = r * a.cos();
            c + Vec2::new(if waxing { xr } else { -xr }, r * a.sin())
        })
        .collect();
    let inner: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = -PI / 2.0 + PI * i as f32 / n as f32;
            let xr = r * a.cos();
            c + Vec2::new(if waxing { xr * k } else { -xr * k }, r * a.sin())
        })
        .collect();
    p.add(Shape::mesh(strip_mesh(
        &outer,
        &inner,
        |_| hex(0xF6EFC8),
        |_| hex(0xF6EFC8),
    )));
    let edge = if style() == Style::Broadcast {
        st(1.5, INK)
    } else {
        st(1.0, hex(0x8A8670))
    };
    p.circle_stroke(c, r, edge);
}

/// Arrow showing where the wind blows towards (meteorological degrees = from).
pub fn wind_arrow(p: &Painter, c: Pos2, size: f32, from_deg: f64, col: Color32) {
    let a = (from_deg as f32 + 180.0).to_radians();
    let d = Vec2::new(a.sin(), -a.cos());
    let n = Vec2::new(-d.y, d.x);
    let tip = c + d * size * 0.5;
    let tail = c - d * size * 0.5;
    let head = vec![
        tip,
        tip - d * size * 0.38 + n * size * 0.22,
        tip - d * size * 0.38 - n * size * 0.22,
    ];
    if style() == Style::Broadcast {
        p.line_segment([tail, tip - d * size * 0.2], st(4.0, INK));
        p.add(Shape::convex_polygon(head.clone(), INK, st(2.0, INK)));
    }
    p.line_segment([tail, tip - d * size * 0.2], st(2.0, col));
    p.add(Shape::convex_polygon(head, col, Stroke::NONE));
}

/// Semicircular AQI gauge with coloured bands and a needle.
pub fn gauge(
    p: &Painter,
    c: Pos2,
    r: f32,
    value: f64,
    bands: &[(f64, Color32)],
    max: f64,
    th: &Theme,
) {
    let sty = style();
    let to_angle = |v: f64| PI + (v.clamp(0.0, max) / max) as f32 * PI;
    let arc = |a0: f32, a1: f32, rr: f32| -> Vec<Pos2> {
        (0..=24)
            .map(|i| c + Vec2::angled(a0 + (a1 - a0) * i as f32 / 24.0) * rr)
            .collect()
    };
    if sty == Style::Broadcast {
        p.add(Shape::line(arc(PI, TAU, r), st(r * 0.2 + 4.0, INK)));
    }
    if sty == Style::Aero {
        p.add(Shape::line(
            arc(PI, TAU, r + 2.0),
            st(r * 0.24, rgba(0x000000, 25)),
        ));
    }
    let mut prev = 0.0;
    for &(upto, col) in bands {
        let (a0, a1) = (to_angle(prev), to_angle(upto.min(max)));
        match sty {
            Style::Classic => {
                p.add(Shape::line(arc(a0, a1, r), st(r * 0.2, col)));
            }
            Style::Broadcast => {
                p.add(Shape::line(arc(a0, a1, r), st(r * 0.2, col)));
            }
            Style::Aero => {
                p.add(Shape::line(arc(a0, a1, r), st(r * 0.2, col)));
                p.add(Shape::line(
                    arc(a0, a1, r * 1.05),
                    st(r * 0.06, rgba(0xFFFFFF, 140)),
                ));
            }
            Style::Xp => {
                p.add(Shape::line(
                    arc(a0, a1, r),
                    st(r * 0.2, mix(col, Color32::BLACK, 0.15)),
                ));
                p.add(Shape::line(
                    arc(a0, a1, r * 1.04),
                    st(r * 0.07, mix(col, Color32::WHITE, 0.35)),
                ));
            }
        }
        prev = upto;
        if upto >= max {
            break;
        }
    }
    if sty == Style::Classic {
        // Divider ticks between bands, drawn in black like a 95-era chart.
        p.add(Shape::line(
            arc(PI, TAU, r - r * 0.1),
            st(1.0, Color32::BLACK),
        ));
        p.add(Shape::line(
            arc(PI, TAU, r + r * 0.1),
            st(1.0, Color32::BLACK),
        ));
    }
    let a = to_angle(value);
    let tip = c + Vec2::angled(a) * (r * 0.92);
    let n = Vec2::angled(a + PI / 2.0) * (r * 0.05);
    match sty {
        Style::Classic => {
            p.line_segment([c, tip], st(2.0, Color32::BLACK));
            p.rect_filled(
                Rect::from_center_size(c, Vec2::splat(r * 0.18)),
                0,
                Color32::BLACK,
            );
        }
        Style::Broadcast => {
            p.add(Shape::convex_polygon(
                vec![c + n, tip, c - n],
                Color32::WHITE,
                st(1.5, INK),
            ));
            p.circle_filled(c, r * 0.11 + 1.5, INK);
            p.circle_filled(c, r * 0.11, th.accent);
        }
        _ => {
            p.add(Shape::convex_polygon(
                vec![c + n, tip, c - n],
                th.text,
                Stroke::NONE,
            ));
            glossy_disc(p, c, r * 0.1, hex(0x333333), hex(0xBBBBBB));
        }
    }
}

// ======================================================= natural-event icons

/// One stroke of a category glyph, in unit space (badge radius 0.5).
enum Glyph {
    /// Filled polygon, star-shaped around the given centre.
    Poly(Vec<Vec2>, Vec2),
    /// Polyline with a width.
    Line(Vec<Vec2>, f32),
    Disc(Vec2, f32),
}

/// Badge colour for an EONET category (also used for map tracks).
pub fn event_color(category: &str) -> Color32 {
    hex(match category {
        "wildfires" => 0xE4572E,
        "severeStorms" => 0x5163C9,
        "volcanoes" => 0xA8322A,
        "floods" => 0x1E7FD8,
        "earthquakes" => 0x8A6A52,
        "seaLakeIce" => 0x3BA9DA,
        "drought" => 0xC9971A,
        "dustHaze" => 0xA88A55,
        "landslides" => 0x795548,
        "snow" => 0x8399A6,
        "tempExtremes" => 0xE0661A,
        "waterColor" => 0x0E8C7E,
        _ => 0x5E7380,
    })
}

fn event_index(category: &str) -> u8 {
    weather::eonet::CATEGORIES
        .iter()
        .position(|(id, _)| *id == category)
        .unwrap_or(12) as u8
}

fn glyph_for(i: u8) -> Vec<Glyph> {
    let v = Vec2::new;
    let wave = |y: f32, x0: f32, x1: f32| -> Vec<Vec2> {
        (0..=12)
            .map(|k| {
                let t = k as f32 / 12.0;
                v(x0 + (x1 - x0) * t, y + (t * TAU * 1.5).sin() * 0.04)
            })
            .collect()
    };
    match weather::eonet::CATEGORIES
        .get(i as usize)
        .map(|c| c.0)
        .unwrap_or("")
    {
        "wildfires" => vec![Glyph::Poly(
            vec![
                v(0.0, -0.34),
                v(0.11, -0.14),
                v(0.19, -0.2),
                v(0.23, 0.04),
                v(0.18, 0.2),
                v(0.08, 0.28),
                v(-0.08, 0.28),
                v(-0.18, 0.2),
                v(-0.23, 0.04),
                v(-0.15, -0.1),
                v(-0.06, -0.02),
            ],
            v(0.0, 0.12),
        )],
        "severeStorms" => {
            let pts = (0..=24)
                .map(|k| {
                    let t = k as f32 / 24.0;
                    let a = t * PI * 2.6;
                    Vec2::angled(a) * (0.05 + 0.25 * t)
                })
                .collect();
            vec![Glyph::Line(pts, 0.09), Glyph::Disc(Vec2::ZERO, 0.08)]
        }
        "volcanoes" => vec![
            Glyph::Poly(
                vec![v(-0.34, 0.28), v(-0.1, -0.06), v(0.1, -0.06), v(0.34, 0.28)],
                v(0.0, 0.14),
            ),
            Glyph::Disc(v(-0.02, -0.17), 0.065),
            Glyph::Disc(v(0.08, -0.27), 0.075),
            Glyph::Disc(v(-0.09, -0.31), 0.06),
        ],
        "floods" => vec![
            Glyph::Line(wave(-0.16, -0.3, 0.3), 0.08),
            Glyph::Line(wave(0.02, -0.3, 0.3), 0.08),
            Glyph::Line(wave(0.2, -0.3, 0.3), 0.08),
        ],
        "earthquakes" => vec![Glyph::Line(
            vec![
                v(-0.36, 0.02),
                v(-0.2, 0.02),
                v(-0.13, -0.2),
                v(-0.03, 0.26),
                v(0.06, -0.3),
                v(0.14, 0.18),
                v(0.2, 0.02),
                v(0.36, 0.02),
            ],
            0.08,
        )],
        "seaLakeIce" => vec![
            Glyph::Poly(
                vec![
                    v(-0.26, 0.08),
                    v(-0.1, -0.28),
                    v(0.03, -0.12),
                    v(0.13, -0.24),
                    v(0.28, 0.08),
                ],
                v(0.0, 0.0),
            ),
            Glyph::Line(vec![v(-0.34, 0.17), v(0.34, 0.17)], 0.07),
            Glyph::Line(vec![v(-0.18, 0.29), v(0.18, 0.29)], 0.07),
        ],
        "drought" => {
            let c = v(0.0, -0.02);
            let mut g = vec![Glyph::Disc(c, 0.14)];
            for k in 0..8 {
                let d = Vec2::angled(k as f32 * PI / 4.0);
                g.push(Glyph::Line(vec![c + d * 0.21, c + d * 0.31], 0.07));
            }
            g
        }
        "dustHaze" => vec![
            Glyph::Line(vec![v(-0.3, -0.17), v(0.16, -0.17)], 0.08),
            Glyph::Line(vec![v(-0.16, 0.0), v(0.3, 0.0)], 0.08),
            Glyph::Line(vec![v(-0.3, 0.17), v(0.1, 0.17)], 0.08),
            Glyph::Disc(v(0.27, -0.17), 0.045),
            Glyph::Disc(v(0.22, 0.17), 0.045),
        ],
        "landslides" => vec![
            Glyph::Poly(
                vec![v(-0.32, 0.28), v(-0.32, -0.24), v(0.32, 0.28)],
                v(-0.2, 0.18),
            ),
            Glyph::Disc(v(0.11, -0.04), 0.075),
            Glyph::Disc(v(0.25, 0.09), 0.06),
        ],
        "snow" => {
            let mut g = Vec::new();
            for k in 0..3 {
                let d = Vec2::angled(k as f32 * PI / 3.0 + PI / 2.0) * 0.32;
                g.push(Glyph::Line(vec![-d, d], 0.08));
            }
            g
        }
        "tempExtremes" => vec![
            Glyph::Line(vec![v(0.0, -0.3), v(0.0, 0.1)], 0.13),
            Glyph::Disc(v(0.0, 0.18), 0.13),
        ],
        "waterColor" => {
            let c = v(0.0, 0.08);
            let mut pts = vec![v(0.0, -0.33)];
            for k in 0..=12 {
                let a = -PI / 6.0 + k as f32 / 12.0 * (PI + PI / 3.0);
                pts.push(c + Vec2::angled(a) * 0.21);
            }
            vec![Glyph::Poly(pts, c)]
        }
        _ => vec![
            Glyph::Poly(
                vec![v(-0.32, 0.28), v(-0.32, 0.0), v(0.32, 0.0), v(0.32, 0.28)],
                v(0.0, 0.14),
            ),
            Glyph::Poly(
                vec![v(-0.32, 0.01), v(-0.32, -0.14), v(-0.1, 0.01)],
                v(-0.25, -0.03),
            ),
            Glyph::Poly(
                vec![v(-0.1, 0.01), v(-0.1, -0.14), v(0.12, 0.01)],
                v(-0.03, -0.03),
            ),
            Glyph::Poly(
                vec![v(0.16, 0.01), v(0.16, -0.32), v(0.27, -0.32), v(0.27, 0.01)],
                v(0.215, -0.15),
            ),
        ],
    }
}

fn glyphs(i: u8) -> &'static [Glyph] {
    static ALL: std::sync::OnceLock<Vec<Vec<Glyph>>> = std::sync::OnceLock::new();
    let all = ALL.get_or_init(|| (0..13).map(glyph_for).collect());
    &all[(i as usize).min(12)]
}

fn pixel_event(i: u8) -> Canvas {
    let pl = pal();
    let (bg, fg) = match weather::eonet::CATEGORIES.get(i as usize).map(|c| c.0) {
        Some("wildfires") => (pl.red, pl.yellow),
        Some("severeStorms") => (pl.navy, pl.white),
        Some("volcanoes") => (pl.maroon, pl.yellow),
        Some("floods") => (pl.blue, pl.white),
        Some("earthquakes") => (pl.olive, pl.white),
        Some("seaLakeIce") => (pl.aqua, pl.navy),
        Some("drought") => (pl.yellow, pl.maroon),
        Some("dustHaze") => (pl.olive, pl.yellow),
        Some("landslides") => (pl.maroon, pl.white),
        Some("snow") => (pl.silver, pl.navy),
        Some("tempExtremes") => (pl.red, pl.white),
        Some("waterColor") => (pl.teal, pl.aqua),
        _ => (pl.gray, pl.white),
    };
    let mut cv = Canvas::new(16);
    cv.disc(Vec2::ZERO, 0.44, bg, true);
    let k = 0.9;
    for g in glyphs(i) {
        match g {
            Glyph::Poly(pts, _) => {
                let pts: Vec<Vec2> = pts.iter().map(|p| *p * k).collect();
                cv.poly(&pts, fg, false);
            }
            Glyph::Line(pts, w) => {
                for s in pts.windows(2) {
                    cv.line(s[0] * k, s[1] * k, w.max(0.1), fg, false);
                }
            }
            Glyph::Disc(c, r) => cv.disc(*c * k, r.max(0.06), fg, false),
        }
    }
    cv.outline();
    cv
}

fn paint_glyph(p: &Painter, c: Pos2, s: f32, i: u8, col: Color32) {
    for g in glyphs(i) {
        match g {
            Glyph::Poly(pts, centre) => {
                let pts: Vec<Pos2> = pts.iter().map(|q| c + *q * s).collect();
                fan_fill(p, c + *centre * s, &pts, col, col);
            }
            Glyph::Line(pts, w) => {
                let w = (w * s).max(1.2);
                let pts: Vec<Pos2> = pts.iter().map(|q| c + *q * s).collect();
                if let (Some(a), Some(b)) = (pts.first(), pts.last()) {
                    p.circle_filled(*a, w / 2.0, col);
                    p.circle_filled(*b, w / 2.0, col);
                }
                p.add(Shape::line(pts, st(w, col)));
            }
            Glyph::Disc(q, r) => {
                p.circle_filled(c + *q * s, r * s, col);
            }
        }
    }
}

/// Round category badge for a natural event, drawn in the current icon style.
/// `s` is the badge diameter in points.
pub fn event_icon(p: &Painter, c: Pos2, s: f32, category: &str) {
    let i = event_index(category);
    let sty = style();
    if sty == Style::Classic && !flat() {
        let px = (s / 16.0).round().max(1.0) * 16.0;
        pixel_cached(
            PixelKey::Event(i),
            p,
            Rect::from_center_size(c, Vec2::splat(px)),
            || pixel_event(i),
        );
        return;
    }
    let col = event_color(category);
    let r = s / 2.0;
    if flat() {
        p.circle_filled(c, r, col);
        paint_glyph(p, c, s, i, Color32::WHITE);
        return;
    }
    match sty {
        Style::Broadcast => {
            let ink_w = (s * 0.08).max(1.5);
            p.circle_filled(c, r - ink_w / 2.0, col);
            paint_glyph(p, c, s * 0.92, i, Color32::WHITE);
            p.circle_stroke(c, r - ink_w / 2.0, st(ink_w, INK));
        }
        Style::Aero => {
            glow(p, c, r * 0.8, r * 1.35, col, 80);
            p.circle_filled(c + Vec2::new(0.6, 1.2), r, rgba(0x000000, 50));
            glossy_disc(
                p,
                c,
                r,
                mix(col, Color32::BLACK, 0.3),
                mix(col, Color32::WHITE, 0.2),
            );
            p.add(Shape::ellipse_filled(
                c - Vec2::new(0.0, r * 0.5),
                Vec2::new(r * 0.62, r * 0.32),
                rgba(0xFFFFFF, 45),
            ));
            paint_glyph(p, c, s * 0.9, i, Color32::WHITE);
            p.circle_stroke(c, r, st(1.0, mix(col, Color32::BLACK, 0.45)));
        }
        _ => {
            glossy_disc(
                p,
                c,
                r,
                mix(col, Color32::BLACK, 0.3),
                mix(col, Color32::WHITE, 0.35),
            );
            paint_glyph(p, c + Vec2::new(0.6, 0.8), s * 0.9, i, rgba(0x000000, 60));
            paint_glyph(p, c, s * 0.9, i, Color32::WHITE);
            p.circle_stroke(c, r, st(1.0, mix(col, Color32::BLACK, 0.5)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_rasterises_and_outlines() {
        let mut cv = Canvas::new(16);
        cv.disc(Vec2::ZERO, 0.25, pal().yellow, true);
        let filled = cv.cells.iter().filter(|c| c.is_some()).count();
        assert!(filled > 30 && filled < 80, "{filled}");
        cv.outline();
        let black = cv
            .cells
            .iter()
            .filter(|c| matches!(c, Some((col, _)) if *col == pal().black))
            .count();
        assert!(black > 10, "{black}");
    }

    #[test]
    fn polygon_test() {
        let tri = [
            Vec2::new(0.0, -0.4),
            Vec2::new(0.4, 0.4),
            Vec2::new(-0.4, 0.4),
        ];
        assert!(point_in_poly(Vec2::new(0.0, 0.1), &tri));
        assert!(!point_in_poly(Vec2::new(0.4, -0.3), &tri));
    }
}
