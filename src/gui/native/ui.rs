//! Platform-independent description of native screens.
//!
//! Pages are built as a tree of `Node`s (rows, columns, grids and leaf
//! controls). `layout` positions every leaf in points, and a backend turns the
//! leaves into real platform controls (GTK widgets, Win32 windows, AppKit
//! views), reusing existing controls by key so focus and scroll positions
//! survive updates.

use eframe::egui::{Color32, Pos2, Rect, Vec2};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Len {
    /// Size to content.
    Auto,
    Px(f32),
    /// Share of the remaining space.
    Fill(f32),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TextStyle {
    /// Large temperature.
    Hero,
    /// Page title.
    Title,
    /// Section heading.
    Heading,
    Body,
    Strong,
    Caption,
    /// Dimmed body text.
    Secondary,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BtnKind {
    Normal,
    /// Default / accent button.
    Primary,
    /// Text link.
    Link,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PanelStyle {
    /// Rounded content card.
    Card,
    /// Highlighted card (selected item, current hour).
    CardAccent,
    /// Warning banner (weather alerts).
    Warning,
    /// Informational banner.
    Info,
    /// Thin horizontal rule.
    Separator,
}

/// Premultiplied RGBA bitmap. `scale` is pixels per point.
#[derive(Clone)]
pub struct Image {
    pub id: u64,
    pub w: u32,
    pub h: u32,
    pub scale: f32,
    pub rgba: Rc<Vec<u8>>,
}

impl PartialEq for Image {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}

impl Image {
    pub fn size_pt(&self) -> Vec2 {
        Vec2::new(self.w as f32 / self.scale, self.h as f32 / self.scale)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct TableCol {
    pub title: String,
    pub width: f32,
    pub right: bool,
}

#[derive(Clone)]
pub struct TableRow {
    pub icon: Option<Image>,
    pub cells: Vec<String>,
}

pub struct TableData {
    pub cols: Vec<TableCol>,
    pub rows: Vec<TableRow>,
    /// Changes whenever rows change, so backends know when to reload.
    pub version: u64,
    /// Icon size in points (first column), 0 for none.
    pub icon: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CanvasId {
    Scene,
    Map,
    HourlyChart,
}

#[derive(Clone)]
pub enum Leaf {
    Text {
        text: String,
        style: TextStyle,
        wrap: bool,
        color: Option<Color32>,
        center: bool,
    },
    Button {
        label: String,
        kind: BtnKind,
        enabled: bool,
    },
    Check {
        label: String,
        on: bool,
        enabled: bool,
    },
    /// Drop-down list.
    Choice {
        items: Vec<String>,
        sel: usize,
        enabled: bool,
    },
    Entry {
        text: String,
        hint: String,
        search: bool,
    },
    /// 0..1
    Slider {
        value: f32,
    },
    /// 0..1 level / progress bar.
    Level {
        value: f32,
    },
    Image(Image),
    Canvas(CanvasId),
    Table {
        data: Rc<TableData>,
        sel: Option<usize>,
    },
    Panel(PanelStyle),
}

impl PartialEq for Leaf {
    fn eq(&self, o: &Self) -> bool {
        use Leaf::*;
        match (self, o) {
            (
                Text {
                    text: a,
                    style: b,
                    wrap: c,
                    color: d,
                    center: e,
                },
                Text {
                    text: a2,
                    style: b2,
                    wrap: c2,
                    color: d2,
                    center: e2,
                },
            ) => a == a2 && b == b2 && c == c2 && d == d2 && e == e2,
            (
                Button {
                    label: a,
                    kind: b,
                    enabled: c,
                },
                Button {
                    label: a2,
                    kind: b2,
                    enabled: c2,
                },
            ) => a == a2 && b == b2 && c == c2,
            (
                Check {
                    label: a,
                    on: b,
                    enabled: c,
                },
                Check {
                    label: a2,
                    on: b2,
                    enabled: c2,
                },
            ) => a == a2 && b == b2 && c == c2,
            (
                Choice {
                    items: a,
                    sel: b,
                    enabled: c,
                },
                Choice {
                    items: a2,
                    sel: b2,
                    enabled: c2,
                },
            ) => a == a2 && b == b2 && c == c2,
            (
                Entry {
                    text: a,
                    hint: b,
                    search: c,
                },
                Entry {
                    text: a2,
                    hint: b2,
                    search: c2,
                },
            ) => a == a2 && b == b2 && c == c2,
            (Slider { value: a }, Slider { value: b }) => a == b,
            (Level { value: a }, Level { value: b }) => a == b,
            (Image(a), Image(b)) => a == b,
            (Canvas(a), Canvas(b)) => a == b,
            (Table { data: a, sel: s }, Table { data: b, sel: s2 }) => {
                a.version == b.version && a.cols == b.cols && s == s2
            }
            (Panel(a), Panel(b)) => a == b,
            _ => false,
        }
    }
}

/// Which kind of native control a leaf needs (a control is recreated when
/// this changes).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LeafKind {
    Text,
    Button,
    Link,
    Check,
    Choice,
    Entry,
    Search,
    Slider,
    Level,
    Image,
    Canvas,
    Table,
    Panel,
    Separator,
}

impl Leaf {
    pub fn kind(&self) -> LeafKind {
        match self {
            Leaf::Text { .. } => LeafKind::Text,
            Leaf::Button {
                kind: BtnKind::Link,
                ..
            } => LeafKind::Link,
            Leaf::Button { .. } => LeafKind::Button,
            Leaf::Check { .. } => LeafKind::Check,
            Leaf::Choice { .. } => LeafKind::Choice,
            Leaf::Entry { search: true, .. } => LeafKind::Search,
            Leaf::Entry { .. } => LeafKind::Entry,
            Leaf::Slider { .. } => LeafKind::Slider,
            Leaf::Level { .. } => LeafKind::Level,
            Leaf::Image(_) => LeafKind::Image,
            Leaf::Canvas(_) => LeafKind::Canvas,
            Leaf::Table { .. } => LeafKind::Table,
            Leaf::Panel(PanelStyle::Separator) => LeafKind::Separator,
            Leaf::Panel(_) => LeafKind::Panel,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GridMode {
    /// Columns size to their widest cell.
    Auto,
    /// Like Auto, but this column takes the remaining width.
    Fill(usize),
    /// All columns share the width equally.
    Equal,
}

pub enum Kind {
    Leaf(Leaf),
    Col {
        gap: f32,
        align: Align,
        children: Vec<Node>,
    },
    Row {
        gap: f32,
        align: Align,
        children: Vec<Node>,
    },
    /// Fixed number of columns.
    Grid {
        cols: usize,
        gap: Vec2,
        mode: GridMode,
        children: Vec<Node>,
    },
    /// A background panel with content inside it.
    Panel {
        bg: Leaf,
        pad: f32,
        child: Box<Node>,
    },
}

pub struct Node {
    /// Stable identity. Empty keys are filled from the node's position.
    pub key: String,
    pub kind: Kind,
    pub w: Len,
    pub h: Len,
    pub pad: f32,
    pub tip: Option<String>,
}

// ------------------------------------------------------------------ builders

impl Node {
    fn new(kind: Kind) -> Node {
        Node {
            key: String::new(),
            kind,
            w: Len::Auto,
            h: Len::Auto,
            pad: 0.0,
            tip: None,
        }
    }
    pub fn key(mut self, k: impl Into<String>) -> Self {
        self.key = k.into();
        self
    }
    pub fn w(mut self, l: Len) -> Self {
        self.w = l;
        self
    }
    pub fn h(mut self, l: Len) -> Self {
        self.h = l;
        self
    }
    pub fn width(self, px: f32) -> Self {
        self.w(Len::Px(px))
    }
    pub fn height(self, px: f32) -> Self {
        self.h(Len::Px(px))
    }
    pub fn fill(self) -> Self {
        self.w(Len::Fill(1.0))
    }
    pub fn fill_h(self) -> Self {
        self.h(Len::Fill(1.0))
    }
    pub fn pad(mut self, p: f32) -> Self {
        self.pad = p;
        self
    }
    pub fn tip(mut self, t: Option<impl Into<String>>) -> Self {
        self.tip = t.map(Into::into);
        self
    }
    pub fn leaf(&self) -> Option<&Leaf> {
        match &self.kind {
            Kind::Leaf(l) => Some(l),
            _ => None,
        }
    }
}

pub fn col(gap: f32, children: Vec<Node>) -> Node {
    Node::new(Kind::Col {
        gap,
        align: Align::Stretch,
        children,
    })
}

pub fn col_align(gap: f32, align: Align, children: Vec<Node>) -> Node {
    Node::new(Kind::Col {
        gap,
        align,
        children,
    })
}

pub fn row(gap: f32, children: Vec<Node>) -> Node {
    Node::new(Kind::Row {
        gap,
        align: Align::Center,
        children,
    })
}

pub fn row_align(gap: f32, align: Align, children: Vec<Node>) -> Node {
    Node::new(Kind::Row {
        gap,
        align,
        children,
    })
}

pub fn grid(cols: usize, gap: Vec2, mode: GridMode, children: Vec<Node>) -> Node {
    Node::new(Kind::Grid {
        cols,
        gap,
        mode,
        children,
    })
}

pub fn panel(style: PanelStyle, pad: f32, child: Node) -> Node {
    Node::new(Kind::Panel {
        bg: Leaf::Panel(style),
        pad,
        child: Box::new(child),
    })
}

pub fn leaf(l: Leaf) -> Node {
    Node::new(Kind::Leaf(l))
}

pub fn text(s: impl Into<String>, style: TextStyle) -> Node {
    leaf(Leaf::Text {
        text: s.into(),
        style,
        wrap: false,
        color: None,
        center: false,
    })
}

pub fn text_color(s: impl Into<String>, style: TextStyle, color: Color32) -> Node {
    leaf(Leaf::Text {
        text: s.into(),
        style,
        wrap: false,
        color: Some(color),
        center: false,
    })
}

pub fn text_center(s: impl Into<String>, style: TextStyle) -> Node {
    leaf(Leaf::Text {
        text: s.into(),
        style,
        wrap: false,
        color: None,
        center: true,
    })
}

pub fn para(s: impl Into<String>, style: TextStyle) -> Node {
    leaf(Leaf::Text {
        text: s.into(),
        style,
        wrap: true,
        color: None,
        center: false,
    })
    .fill()
}

pub fn button(key: &str, label: impl Into<String>) -> Node {
    leaf(Leaf::Button {
        label: label.into(),
        kind: BtnKind::Normal,
        enabled: true,
    })
    .key(key)
}

pub fn button_kind(key: &str, label: impl Into<String>, kind: BtnKind, enabled: bool) -> Node {
    leaf(Leaf::Button {
        label: label.into(),
        kind,
        enabled,
    })
    .key(key)
}

pub fn link(key: &str, label: impl Into<String>) -> Node {
    button_kind(key, label, BtnKind::Link, true)
}

pub fn check(key: &str, label: impl Into<String>, on: bool) -> Node {
    leaf(Leaf::Check {
        label: label.into(),
        on,
        enabled: true,
    })
    .key(key)
}

pub fn check_enabled(key: &str, label: impl Into<String>, on: bool, enabled: bool) -> Node {
    leaf(Leaf::Check {
        label: label.into(),
        on,
        enabled,
    })
    .key(key)
}

pub fn choice(key: &str, items: &[&str], sel: usize) -> Node {
    choice_enabled(
        key,
        items.iter().map(|s| s.to_string()).collect(),
        sel,
        true,
    )
}

pub fn choice_enabled(key: &str, items: Vec<String>, sel: usize, enabled: bool) -> Node {
    leaf(Leaf::Choice {
        items,
        sel,
        enabled,
    })
    .key(key)
}

pub fn entry(key: &str, text: &str, hint: &str, search: bool) -> Node {
    leaf(Leaf::Entry {
        text: text.into(),
        hint: hint.into(),
        search,
    })
    .key(key)
}

pub fn slider(key: &str, value: f32) -> Node {
    leaf(Leaf::Slider { value }).key(key)
}

pub fn level(value: f32) -> Node {
    leaf(Leaf::Level { value })
}

pub fn image(img: Image) -> Node {
    leaf(Leaf::Image(img))
}

pub fn canvas(id: CanvasId) -> Node {
    leaf(Leaf::Canvas(id)).key(format!("canvas-{id:?}"))
}

pub fn table(key: &str, data: Rc<TableData>, sel: Option<usize>) -> Node {
    leaf(Leaf::Table { data, sel }).key(key)
}

pub fn separator() -> Node {
    leaf(Leaf::Panel(PanelStyle::Separator)).fill().height(1.0)
}

pub fn spacer() -> Node {
    col(0.0, vec![]).fill()
}

// -------------------------------------------------------------------- layout

/// Text and control sizes come from the platform.
pub trait Metrics {
    /// Natural size of a leaf; text wraps at `max_w` when it is a wrapping label.
    fn measure(&mut self, leaf: &Leaf, max_w: f32) -> Vec2;
}

/// A positioned leaf.
pub struct Placed<'a> {
    pub key: String,
    pub rect: Rect,
    pub leaf: &'a Leaf,
    pub tip: Option<&'a str>,
}

fn child_key(parent: &str, i: usize, n: &Node) -> String {
    if n.key.is_empty() {
        format!("{parent}/{i}")
    } else {
        n.key.clone()
    }
}

/// Natural size of a node when given at most `max_w` points of width.
pub fn measure(m: &mut dyn Metrics, n: &Node, max_w: f32) -> Vec2 {
    let pad2 = n.pad * 2.0;
    let avail = (match n.w {
        Len::Px(w) => w,
        _ => max_w,
    } - pad2)
        .max(0.0);
    let mut s = match &n.kind {
        Kind::Leaf(l) => m.measure(l, avail),
        Kind::Col { gap, children, .. } => {
            let mut w: f32 = 0.0;
            let mut h: f32 = 0.0;
            for (i, c) in children.iter().enumerate() {
                let cs = measure(m, c, avail);
                w = w.max(cs.x);
                h += cs.y + if i > 0 { *gap } else { 0.0 };
            }
            Vec2::new(w, h)
        }
        Kind::Row { gap, children, .. } => {
            let mut w: f32 = 0.0;
            let mut h: f32 = 0.0;
            for (i, c) in children.iter().enumerate() {
                let cs = measure(m, c, avail);
                w += cs.x + if i > 0 { *gap } else { 0.0 };
                h = h.max(cs.y);
            }
            Vec2::new(w, h)
        }
        Kind::Grid {
            cols,
            gap,
            children,
            ..
        } => {
            let (cw, rh) = grid_sizes(m, *cols, *gap, GridMode::Auto, children, avail);
            Vec2::new(
                cw.iter().sum::<f32>() + gap.x * (cw.len().saturating_sub(1)) as f32,
                rh.iter().sum::<f32>() + gap.y * (rh.len().saturating_sub(1)) as f32,
            )
        }
        Kind::Panel { pad, child, .. } => {
            measure(m, child, avail - pad * 2.0) + Vec2::splat(pad * 2.0)
        }
    } + Vec2::splat(pad2);
    if let Len::Px(w) = n.w {
        s.x = w;
    }
    if let Len::Px(h) = n.h {
        s.y = h;
    }
    s
}

fn grid_sizes(
    m: &mut dyn Metrics,
    cols: usize,
    gap: Vec2,
    mode: GridMode,
    children: &[Node],
    avail: f32,
) -> (Vec<f32>, Vec<f32>) {
    let cols = cols.max(1);
    let rows = children.len().div_ceil(cols);
    let mut cw = vec![0.0f32; cols];
    if mode == GridMode::Equal {
        let w = ((avail - gap.x * (cols - 1) as f32) / cols as f32).max(0.0);
        cw.iter_mut().for_each(|c| *c = w);
    } else {
        for (i, c) in children.iter().enumerate() {
            let k = i % cols;
            if let GridMode::Fill(f) = mode {
                if f == k {
                    continue;
                }
            }
            cw[k] = cw[k].max(measure(m, c, avail).x);
        }
        if let GridMode::Fill(f) = mode {
            if f < cols {
                let used: f32 = cw.iter().sum::<f32>() + gap.x * (cols - 1) as f32;
                cw[f] = (avail - used).max(0.0);
            }
        }
    }
    let mut rh = vec![0.0f32; rows];
    for (i, c) in children.iter().enumerate() {
        let k = i % cols;
        let s = measure(m, c, cw.get(k).copied().unwrap_or(avail));
        rh[i / cols] = rh[i / cols].max(s.y);
    }
    (cw, rh)
}

/// Position `n` and its descendants inside `rect`.
pub fn layout<'a>(
    m: &mut dyn Metrics,
    n: &'a Node,
    key: &str,
    rect: Rect,
    out: &mut Vec<Placed<'a>>,
) {
    layout_tip(m, n, key, rect, out, None)
}

/// `tip` is inherited from containers that carry a tooltip.
fn layout_tip<'a>(
    m: &mut dyn Metrics,
    n: &'a Node,
    key: &str,
    rect: Rect,
    out: &mut Vec<Placed<'a>>,
    tip: Option<&'a str>,
) {
    let tip = n.tip.as_deref().or(tip);
    let inner = rect.shrink(n.pad);
    match &n.kind {
        Kind::Leaf(l) => out.push(Placed {
            key: key.to_string(),
            rect: inner,
            leaf: l,
            tip,
        }),
        Kind::Panel { bg, pad, child } => {
            out.push(Placed {
                key: format!("{key}#panel"),
                rect: inner,
                leaf: bg,
                tip,
            });
            let ck = child_key(key, 0, child);
            layout_tip(m, child, &ck, inner.shrink(*pad), out, tip);
        }
        Kind::Col {
            gap,
            align,
            children,
        } => {
            let mut sizes = Vec::with_capacity(children.len());
            let mut fixed = 0.0;
            let mut flex = 0.0;
            for c in children {
                let w = match c.w {
                    Len::Px(w) => w.min(inner.width()),
                    Len::Fill(_) => inner.width(),
                    Len::Auto if *align == Align::Stretch => inner.width(),
                    Len::Auto => measure(m, c, inner.width()).x.min(inner.width()),
                };
                let h = match c.h {
                    Len::Px(h) => h,
                    Len::Fill(f) => {
                        flex += f;
                        0.0
                    }
                    Len::Auto => measure(m, c, w).y,
                };
                fixed += h;
                sizes.push(Vec2::new(w, h));
            }
            let gaps = gap * children.len().saturating_sub(1) as f32;
            let rest = (inner.height() - fixed - gaps).max(0.0);
            let mut y = inner.top();
            for (i, c) in children.iter().enumerate() {
                let mut s = sizes[i];
                if let Len::Fill(f) = c.h {
                    s.y = if flex > 0.0 { rest * f / flex } else { 0.0 };
                }
                let x = match align {
                    Align::Center => inner.center().x - s.x / 2.0,
                    Align::End => inner.right() - s.x,
                    _ => inner.left(),
                };
                let r = Rect::from_min_size(Pos2::new(x, y), s);
                layout_tip(m, c, &child_key(key, i, c), r, out, tip);
                y += s.y + gap;
            }
        }
        Kind::Row {
            gap,
            align,
            children,
        } => {
            let mut sizes = Vec::with_capacity(children.len());
            let mut fixed = 0.0;
            let mut flex = 0.0;
            for c in children {
                let w = match c.w {
                    Len::Px(w) => w,
                    Len::Fill(f) => {
                        flex += f;
                        0.0
                    }
                    Len::Auto => measure(m, c, inner.width()).x,
                };
                fixed += w;
                sizes.push(w);
            }
            let gaps = gap * children.len().saturating_sub(1) as f32;
            let rest = (inner.width() - fixed - gaps).max(0.0);
            let mut x = inner.left();
            for (i, c) in children.iter().enumerate() {
                let w = match c.w {
                    Len::Fill(f) if flex > 0.0 => rest * f / flex,
                    Len::Fill(_) => 0.0,
                    _ => sizes[i],
                };
                let h = match (c.h, align) {
                    (Len::Px(h), _) => h.min(inner.height()),
                    (Len::Fill(_), _) | (Len::Auto, Align::Stretch) => inner.height(),
                    (Len::Auto, _) => measure(m, c, w).y.min(inner.height()),
                };
                let y = match align {
                    Align::Center => inner.center().y - h / 2.0,
                    Align::End => inner.bottom() - h,
                    _ => inner.top(),
                };
                let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
                layout_tip(m, c, &child_key(key, i, c), r, out, tip);
                x += w + gap;
            }
        }
        Kind::Grid {
            cols,
            gap,
            mode,
            children,
        } => {
            let (cw, rh) = grid_sizes(m, *cols, *gap, *mode, children, inner.width());
            let mut y = inner.top();
            for (r, h) in rh.iter().enumerate() {
                let mut x = inner.left();
                for (k, w) in cw.iter().enumerate() {
                    let i = r * cols + k;
                    if let Some(c) = children.get(i) {
                        let cs = measure(m, c, *w);
                        let ch = match c.h {
                            Len::Px(p) => p,
                            _ => cs.y,
                        };
                        let rr = Rect::from_min_size(
                            Pos2::new(x, y + (h - ch) / 2.0),
                            Vec2::new(*w, ch),
                        );
                        layout_tip(m, c, &child_key(key, i, c), rr, out, tip);
                    }
                    x += w + gap.x;
                }
                y += h + gap.y;
            }
        }
    }
}

/// Lay out a page: returns the placed leaves and the content height.
pub fn layout_page<'a>(
    m: &mut dyn Metrics,
    root: &'a Node,
    width: f32,
    height: f32,
    scroll: bool,
) -> (Vec<Placed<'a>>, f32) {
    let h = if scroll {
        measure(m, root, width).y.max(height)
    } else {
        height
    };
    let mut out = Vec::new();
    layout(
        m,
        root,
        "root",
        Rect::from_min_size(Pos2::ZERO, Vec2::new(width, h)),
        &mut out,
    );
    (out, h)
}

// --------------------------------------------------------------- reconcile

/// Platform control operations used by `Reconciler`.
pub trait Controls {
    type Handle: Clone;
    fn create(&mut self, key: &str, leaf: &Leaf) -> Self::Handle;
    /// Apply a changed description to an existing control of the same kind.
    fn update(&mut self, h: &Self::Handle, old: &Leaf, new: &Leaf);
    fn place(&mut self, h: &Self::Handle, r: Rect);
    fn set_tip(&mut self, h: &Self::Handle, tip: Option<&str>);
    fn destroy(&mut self, h: Self::Handle);
}

struct Entry<H> {
    h: H,
    leaf: Leaf,
    rect: Rect,
    tip: Option<String>,
    kind: LeafKind,
}

/// Keeps native controls in step with the latest layout.
pub struct Reconciler<H> {
    items: HashMap<String, Entry<H>>,
}

impl<H: Clone> Default for Reconciler<H> {
    fn default() -> Self {
        Reconciler {
            items: HashMap::new(),
        }
    }
}

impl<H: Clone> Reconciler<H> {
    pub fn handle(&self, key: &str) -> Option<&H> {
        self.items.get(key).map(|e| &e.h)
    }

    pub fn keys(&self) -> impl Iterator<Item = (&String, &H)> {
        self.items.iter().map(|(k, e)| (k, &e.h))
    }

    pub fn sync<C: Controls<Handle = H>>(&mut self, c: &mut C, placed: &[Placed]) {
        let mut seen = std::collections::HashSet::with_capacity(placed.len());
        for p in placed {
            seen.insert(p.key.as_str());
            let kind = p.leaf.kind();
            let reuse = matches!(self.items.get(&p.key), Some(e) if e.kind == kind);
            if !reuse {
                if let Some(old) = self.items.remove(&p.key) {
                    c.destroy(old.h);
                }
                let h = c.create(&p.key, p.leaf);
                c.place(&h, p.rect);
                if p.tip.is_some() {
                    c.set_tip(&h, p.tip);
                }
                self.items.insert(
                    p.key.clone(),
                    Entry {
                        h,
                        leaf: p.leaf.clone(),
                        rect: p.rect,
                        tip: p.tip.map(String::from),
                        kind,
                    },
                );
                continue;
            }
            let e = self.items.get_mut(&p.key).expect("present");
            if e.leaf != *p.leaf {
                c.update(&e.h, &e.leaf, p.leaf);
                e.leaf = p.leaf.clone();
            }
            if e.rect != p.rect {
                c.place(&e.h, p.rect);
                e.rect = p.rect;
            }
            if e.tip.as_deref() != p.tip {
                c.set_tip(&e.h, p.tip);
                e.tip = p.tip.map(String::from);
            }
        }
        let stale: Vec<String> = self
            .items
            .keys()
            .filter(|k| !seen.contains(k.as_str()))
            .cloned()
            .collect();
        for k in stale {
            if let Some(e) = self.items.remove(&k) {
                c.destroy(e.h);
            }
        }
    }

    pub fn clear<C: Controls<Handle = H>>(&mut self, c: &mut C) {
        for (_, e) in self.items.drain() {
            c.destroy(e.h);
        }
    }
}

// ------------------------------------------------------------------ events

/// Something the user did to a control.
#[derive(Clone, Debug)]
pub enum Ev {
    Click,
    Toggle(bool),
    Select(usize),
    Text(String),
    /// Enter pressed in a text field.
    Submit(String),
    Value(f32),
    /// Table row activated (double-click / Enter).
    Activate(usize),
    /// Pointer input on a canvas.
    Canvas(super::canvas::Input),
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;
    impl Metrics for Fixed {
        fn measure(&mut self, leaf: &Leaf, max_w: f32) -> Vec2 {
            match leaf {
                Leaf::Text { text, .. } => Vec2::new((text.len() as f32 * 7.0).min(max_w), 16.0),
                _ => Vec2::new(80.0, 24.0),
            }
        }
    }

    #[test]
    fn column_and_row_layout() {
        let root = col(
            10.0,
            vec![
                text("Hello", TextStyle::Body),
                row(8.0, vec![button("a", "A"), spacer(), button("b", "B")]).fill(),
                col(0.0, vec![]).fill_h(),
            ],
        )
        .pad(12.0);
        let (placed, h) = layout_page(&mut Fixed, &root, 400.0, 300.0, false);
        assert_eq!(h, 300.0);
        let a = placed.iter().find(|p| p.key == "a").unwrap();
        let b = placed.iter().find(|p| p.key == "b").unwrap();
        assert_eq!(a.rect.left(), 12.0);
        assert_eq!(b.rect.right(), 388.0);
        assert_eq!(a.rect.top(), 12.0 + 16.0 + 10.0);
    }

    #[test]
    fn scroll_page_grows() {
        let kids: Vec<Node> = (0..50)
            .map(|i| text(format!("row {i}"), TextStyle::Body))
            .collect();
        let root = col(4.0, kids);
        let (_, h) = layout_page(&mut Fixed, &root, 300.0, 200.0, true);
        assert!(h > 900.0);
    }
}
