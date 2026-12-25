//! GTK 4 / libadwaita front end for the System look (Linux).

use crate::app_core::{self, Core};
use crate::native::canvas::Input;
use crate::native::shell::{Effect, Look, Page, Shell};
use crate::native::ui::*;
use crate::notify;
use crate::settings::Appearance;
use adw::prelude::*;
use eframe::egui::{Color32, Pos2, Rect, Vec2};
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

const APP_ID: &str = "io.github.zhhart.RetroWeather";

const CSS: &str = "
button.wx-narrow { min-width: 0; padding-left: 4px; padding-right: 4px; }
.wx-hero { font-size: 46px; font-weight: 300; }
.wx-warning { background-color: alpha(@warning_color, 0.16); }
.wx-info { background-color: alpha(@accent_bg_color, 0.10); }
.wx-badge { font-size: smaller; font-weight: bold; padding: 0 7px; border-radius: 9px;
            background-color: alpha(currentColor, 0.12); }
.wx-festive { padding: 4px 14px 8px 14px; font-weight: bold; }
.wx-content { background-color: @window_bg_color; }
";

// ------------------------------------------------------------------ events

/// Control events are queued and handled from an idle callback, so GTK
/// signals fired while the page is being updated never re-enter the app.
#[derive(Default)]
struct Ctl {
    queue: RefCell<Vec<(String, Ev)>>,
    updating: Cell<bool>,
    pending: Cell<bool>,
    kick: RefCell<Option<Box<dyn Fn()>>>,
}

impl Ctl {
    fn push(&self, key: &str, ev: Ev) {
        if std::env::var_os("WEATHER_DEBUG").is_some() {
            eprintln!("event {key} {ev:?} updating={}", self.updating.get());
        }
        if self.updating.get() {
            return;
        }
        self.queue.borrow_mut().push((key.to_string(), ev));
        if !self.pending.replace(true) {
            if let Some(k) = &*self.kick.borrow() {
                k();
            }
        }
    }
}

// ---------------------------------------------------------------- textures

thread_local! {
    static TEXTURES: RefCell<HashMap<u64, gdk::Texture>> = RefCell::new(HashMap::new());
}

fn texture(img: &Image) -> gdk::Texture {
    TEXTURES.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(x) = t.get(&img.id) {
            return x.clone();
        }
        if t.len() > 600 {
            t.clear();
        }
        let bytes = glib::Bytes::from(&img.rgba[..]);
        let tex: gdk::Texture = gdk::MemoryTexture::new(
            img.w as i32,
            img.h as i32,
            gdk::MemoryFormat::R8g8b8a8Premultiplied,
            &bytes,
            img.w as usize * 4,
        )
        .upcast();
        t.insert(img.id, tex.clone());
        tex
    })
}

/// A one-off texture that is not cached (canvas frames).
fn frame_texture(img: &Image) -> gdk::Texture {
    let bytes = glib::Bytes::from(&img.rgba[..]);
    gdk::MemoryTexture::new(
        img.w as i32,
        img.h as i32,
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &bytes,
        img.w as usize * 4,
    )
    .upcast()
}

// ---------------------------------------------------------------- controls

enum Extra {
    None,
    Table {
        data: Rc<RefCell<Rc<TableData>>>,
        store: gtk::StringList,
        sel: gtk::SingleSelection,
        view: gtk::ColumnView,
    },
    Canvas {
        id: CanvasId,
        pic: gtk::Picture,
        size: Cell<Vec2>,
        stale: Cell<bool>,
    },
}

#[derive(Clone)]
struct H {
    w: gtk::Widget,
    extra: Rc<Extra>,
}

impl H {
    fn plain(w: impl IsA<gtk::Widget>) -> H {
        H {
            w: w.upcast(),
            extra: Rc::new(Extra::None),
        }
    }
}

fn style_classes(s: TextStyle) -> &'static [&'static str] {
    match s {
        TextStyle::Hero => &["wx-hero"],
        TextStyle::Title => &["title-2"],
        TextStyle::Heading => &["title-4"],
        TextStyle::Strong => &["heading"],
        TextStyle::Body => &["body"],
        TextStyle::Caption => &["caption", "dim-label"],
        TextStyle::Secondary => &["dim-label"],
    }
}

fn escape(s: &str) -> String {
    glib::markup_escape_text(s).to_string()
}

fn set_label_text(l: &gtk::Label, text: &str, color: Option<Color32>) {
    match color {
        Some(c) => l.set_markup(&format!(
            "<span foreground=\"#{:02x}{:02x}{:02x}\">{}</span>",
            c.r(),
            c.g(),
            c.b(),
            escape(text)
        )),
        None => l.set_text(text),
    }
}

fn new_label(
    text: &str,
    style: TextStyle,
    wrap: bool,
    color: Option<Color32>,
    center: bool,
) -> gtk::Label {
    let l = gtk::Label::new(None);
    set_label_text(&l, text, color);
    for c in style_classes(style) {
        l.add_css_class(c);
    }
    l.set_xalign(if center { 0.5 } else { 0.0 });
    l.set_yalign(0.5);
    if wrap {
        l.set_wrap(true);
        l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        l.set_yalign(0.0);
    } else {
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    }
    l
}

struct Ops<'a> {
    fixed: &'a gtk::Fixed,
    ctl: &'a Rc<Ctl>,
    new_panels: bool,
}

impl Ops<'_> {
    fn table(&self, key: &str, data: &Rc<TableData>, sel: Option<usize>) -> H {
        let shared = Rc::new(RefCell::new(data.clone()));
        let items: Vec<String> = (0..data.rows.len()).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = items.iter().map(String::as_str).collect();
        let store = gtk::StringList::new(&refs);
        let selm = gtk::SingleSelection::new(Some(store.clone()));
        selm.set_autoselect(false);
        selm.set_can_unselect(true);
        selm.set_selected(sel.map(|s| s as u32).unwrap_or(gtk::INVALID_LIST_POSITION));
        let view = gtk::ColumnView::new(Some(selm.clone()));
        view.add_css_class("data-table");
        view.set_show_row_separators(false);
        view.set_reorderable(false);
        add_columns(&view, &shared);
        let sw = gtk::ScrolledWindow::new();
        sw.set_child(Some(&view));
        sw.set_hscrollbar_policy(gtk::PolicyType::Automatic);
        sw.add_css_class("card");
        sw.set_overflow(gtk::Overflow::Hidden);
        let ctl = self.ctl.clone();
        let k = key.to_string();
        selm.connect_selection_changed(move |s, _, _| {
            let i = s.selected();
            if i != gtk::INVALID_LIST_POSITION {
                ctl.push(&k, Ev::Select(i as usize));
            }
        });
        let ctl = self.ctl.clone();
        let k = key.to_string();
        view.connect_activate(move |_, pos| ctl.push(&k, Ev::Activate(pos as usize)));
        H {
            w: sw.upcast(),
            extra: Rc::new(Extra::Table {
                data: shared,
                store,
                sel: selm,
                view,
            }),
        }
    }

    fn canvas(&self, key: &str, id: CanvasId) -> H {
        let pic = gtk::Picture::new();
        pic.set_can_shrink(true);
        pic.set_content_fit(gtk::ContentFit::Fill);
        let ctl = self.ctl.clone();
        let k = key.to_string();
        // Pointer input is forwarded as `canvas:<key>` events.
        let send = move |i: Input| ctl.push(&format!("canvas-input:{k}"), Ev::Canvas(i));
        let motion = gtk::EventControllerMotion::new();
        {
            let s = send.clone();
            motion.connect_motion(move |_, x, y| s(Input::Move(Pos2::new(x as f32, y as f32))));
            let s = send.clone();
            motion.connect_leave(move |_| s(Input::Leave));
        }
        pic.add_controller(motion);
        let click = gtk::GestureClick::new();
        click.set_button(1);
        {
            let s = send.clone();
            click.connect_pressed(move |_, _, x, y| s(Input::Down(Pos2::new(x as f32, y as f32))));
            let s = send.clone();
            click.connect_released(move |_, _, x, y| s(Input::Up(Pos2::new(x as f32, y as f32))));
        }
        pic.add_controller(click);
        if id == CanvasId::Map {
            let scroll =
                gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
            let s = send.clone();
            scroll.connect_scroll(move |c, dx, dy| {
                let k = if c.unit() == gdk::ScrollUnit::Wheel {
                    50.0
                } else {
                    1.0
                };
                s(Input::Scroll(Vec2::new(-dx as f32 * k, -dy as f32 * k)));
                glib::Propagation::Stop
            });
            pic.add_controller(scroll);
            let zoom = gtk::GestureZoom::new();
            let last = Rc::new(Cell::new(1.0f64));
            let l2 = last.clone();
            zoom.connect_begin(move |_, _| l2.set(1.0));
            let s = send.clone();
            zoom.connect_scale_changed(move |_, sc| {
                let f = sc / last.get().max(1e-3);
                last.set(sc);
                s(Input::Zoom(f as f32));
            });
            pic.add_controller(zoom);
        }
        H {
            w: pic.clone().upcast(),
            extra: Rc::new(Extra::Canvas {
                id,
                pic,
                size: Cell::new(Vec2::ZERO),
                stale: Cell::new(true),
            }),
        }
    }
}

fn add_columns(view: &gtk::ColumnView, shared: &Rc<RefCell<Rc<TableData>>>) {
    let data = shared.borrow().clone();
    let n = data.cols.len();
    for (c, col) in data.cols.iter().enumerate() {
        let f = gtk::SignalListItemFactory::new();
        let with_icon = c == 0 && data.icon > 0.0;
        let icon = data.icon;
        let right = col.right;
        f.connect_setup(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            if with_icon {
                let p = gtk::Picture::new();
                p.set_can_shrink(true);
                p.set_size_request(icon as i32, icon as i32);
                b.append(&p);
            }
            let l = gtk::Label::new(None);
            l.set_xalign(if right { 1.0 } else { 0.0 });
            l.set_hexpand(true);
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            if right {
                l.add_css_class("numeric");
            }
            b.append(&l);
            item.set_child(Some(&b));
        });
        let sh = shared.clone();
        f.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
            let Some(idx) = item
                .item()
                .and_downcast::<gtk::StringObject>()
                .and_then(|s| s.string().parse::<usize>().ok())
            else {
                return;
            };
            let Some(b) = item.child().and_downcast::<gtk::Box>() else {
                return;
            };
            let d = sh.borrow();
            let Some(row) = d.rows.get(idx) else { return };
            let mut w = b.first_child();
            if with_icon {
                if let Some(p) = w.as_ref().and_then(|w| w.downcast_ref::<gtk::Picture>()) {
                    p.set_paintable(row.icon.as_ref().map(texture).as_ref());
                }
                w = w.and_then(|w| w.next_sibling());
            }
            if let Some(l) = w.and_downcast::<gtk::Label>() {
                l.set_text(row.cells.get(c).map(String::as_str).unwrap_or(""));
            }
        });
        let column = gtk::ColumnViewColumn::new(Some(&col.title), Some(f));
        column.set_fixed_width(col.width as i32 + if with_icon { icon as i32 + 8 } else { 0 });
        column.set_resizable(true);
        if c == n - 1 {
            column.set_expand(true);
        }
        view.append_column(&column);
    }
}

/// Scale the table's preferred column widths down to fit `width`.
fn fit_columns(view: &gtk::ColumnView, data: &TableData, width: f32) {
    let icon = if data.icon > 0.0 {
        data.icon + 8.0
    } else {
        0.0
    };
    let want: f32 = data.cols.iter().map(|c| c.width).sum::<f32>() + icon;
    let avail = width - 24.0 - data.cols.len() as f32 * 12.0;
    let k = if want > avail && want > 0.0 {
        (avail / want).max(0.5)
    } else {
        1.0
    };
    let cols = view.columns();
    for (i, c) in data.cols.iter().enumerate() {
        if let Some(col) = cols.item(i as u32).and_downcast::<gtk::ColumnViewColumn>() {
            let extra = if i == 0 { icon } else { 0.0 };
            col.set_fixed_width(((c.width + extra) * k).max(36.0) as i32);
        }
    }
}

impl Controls for Ops<'_> {
    type Handle = H;

    fn create(&mut self, key: &str, leaf: &Leaf) -> H {
        let ctl = self.ctl.clone();
        let k = key.to_string();
        let h = match leaf {
            Leaf::Text {
                text,
                style,
                wrap,
                color,
                center,
            } => H::plain(new_label(text, *style, *wrap, *color, *center)),
            Leaf::Button {
                label,
                kind,
                enabled,
            } => {
                let b = gtk::Button::with_label(label);
                match kind {
                    BtnKind::Primary => b.add_css_class("suggested-action"),
                    BtnKind::Link => {
                        b.add_css_class("flat");
                        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
                            l.add_css_class("accent");
                        }
                    }
                    BtnKind::Normal => {}
                }
                if label.chars().count() == 1 {
                    // "+" and "−" keep to the width the layout gives them.
                    b.add_css_class("wx-narrow");
                }
                b.set_sensitive(*enabled);
                b.connect_clicked(move |_| ctl.push(&k, Ev::Click));
                H::plain(b)
            }
            Leaf::Check { label, on, enabled } => {
                let c = gtk::CheckButton::with_label(label);
                c.set_active(*on);
                c.set_sensitive(*enabled);
                c.connect_toggled(move |c| ctl.push(&k, Ev::Toggle(c.is_active())));
                H::plain(c)
            }
            Leaf::Choice {
                items,
                sel,
                enabled,
            } => {
                let refs: Vec<&str> = items.iter().map(String::as_str).collect();
                let d = gtk::DropDown::from_strings(&refs);
                d.set_selected(*sel as u32);
                d.set_sensitive(*enabled);
                d.connect_selected_notify(move |d| ctl.push(&k, Ev::Select(d.selected() as usize)));
                H::plain(d)
            }
            Leaf::Entry { text, hint, search } => {
                if *search {
                    let e = gtk::SearchEntry::new();
                    e.set_text(text);
                    e.set_placeholder_text(Some(hint));
                    let c2 = ctl.clone();
                    let k2 = k.clone();
                    e.connect_search_changed(move |e| c2.push(&k2, Ev::Text(e.text().to_string())));
                    e.connect_activate(move |e| ctl.push(&k, Ev::Submit(e.text().to_string())));
                    H::plain(e)
                } else {
                    let e = gtk::Entry::new();
                    e.set_text(text);
                    e.set_placeholder_text(Some(hint));
                    let c2 = ctl.clone();
                    let k2 = k.clone();
                    e.connect_changed(move |e| c2.push(&k2, Ev::Text(e.text().to_string())));
                    e.connect_activate(move |e| ctl.push(&k, Ev::Submit(e.text().to_string())));
                    H::plain(e)
                }
            }
            Leaf::Slider { value } => {
                let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
                s.set_draw_value(false);
                s.set_value(*value as f64);
                s.connect_value_changed(move |s| ctl.push(&k, Ev::Value(s.value() as f32)));
                H::plain(s)
            }
            Leaf::Level { value } => {
                let l = gtk::LevelBar::for_interval(0.0, 1.0);
                l.set_value(*value as f64);
                l.set_valign(gtk::Align::Center);
                H::plain(l)
            }
            Leaf::Image(img) => {
                let p = gtk::Picture::for_paintable(&texture(img));
                p.set_can_shrink(true);
                p.set_content_fit(gtk::ContentFit::Contain);
                H::plain(p)
            }
            Leaf::Canvas(id) => self.canvas(key, *id),
            Leaf::Table { data, sel } => self.table(key, data, *sel),
            Leaf::Panel(style) => {
                self.new_panels = true;
                let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
                match style {
                    PanelStyle::Separator => {
                        let s = gtk::Separator::new(gtk::Orientation::Horizontal);
                        s.set_can_target(false);
                        return self.put(key, H::plain(s));
                    }
                    PanelStyle::Card | PanelStyle::CardAccent => b.add_css_class("card"),
                    PanelStyle::Warning => {
                        b.add_css_class("card");
                        b.add_css_class("wx-warning");
                    }
                    PanelStyle::Info => {
                        b.add_css_class("card");
                        b.add_css_class("wx-info");
                    }
                }
                H::plain(b)
            }
        };
        self.put(key, h)
    }

    fn update(&mut self, h: &H, old: &Leaf, new: &Leaf) {
        match (new, &*h.extra) {
            (Leaf::Text { text, color, .. }, _) => {
                if let Some(l) = h.w.downcast_ref::<gtk::Label>() {
                    set_label_text(l, text, *color);
                    if let (Leaf::Text { style: a, .. }, Leaf::Text { style: b, .. }) = (old, new) {
                        if a != b {
                            for c in style_classes(*a) {
                                l.remove_css_class(c);
                            }
                            for c in style_classes(*b) {
                                l.add_css_class(c);
                            }
                        }
                    }
                }
            }
            (Leaf::Button { label, enabled, .. }, _) => {
                if let Some(b) = h.w.downcast_ref::<gtk::Button>() {
                    b.set_label(label);
                    b.set_sensitive(*enabled);
                }
            }
            (Leaf::Check { label, on, enabled }, _) => {
                if let Some(c) = h.w.downcast_ref::<gtk::CheckButton>() {
                    c.set_label(Some(label));
                    c.set_active(*on);
                    c.set_sensitive(*enabled);
                }
            }
            (
                Leaf::Choice {
                    items,
                    sel,
                    enabled,
                },
                _,
            ) => {
                if let Some(d) = h.w.downcast_ref::<gtk::DropDown>() {
                    if !matches!(old, Leaf::Choice { items: o, .. } if o == items) {
                        let refs: Vec<&str> = items.iter().map(String::as_str).collect();
                        d.set_model(Some(&gtk::StringList::new(&refs)));
                    }
                    d.set_selected(*sel as u32);
                    d.set_sensitive(*enabled);
                }
            }
            (Leaf::Entry { text, hint, .. }, _) => {
                if let Some(e) = h.w.downcast_ref::<gtk::Editable>() {
                    if e.text() != *text {
                        e.set_text(text);
                    }
                }
                if let Some(e) = h.w.downcast_ref::<gtk::SearchEntry>() {
                    e.set_placeholder_text(Some(hint));
                }
            }
            (Leaf::Slider { value }, _) => {
                if let Some(s) = h.w.downcast_ref::<gtk::Scale>() {
                    if (s.value() as f32 - value).abs() > 0.005 {
                        s.set_value(*value as f64);
                    }
                }
            }
            (Leaf::Level { value }, _) => {
                if let Some(l) = h.w.downcast_ref::<gtk::LevelBar>() {
                    l.set_value(*value as f64);
                }
            }
            (Leaf::Image(img), _) => {
                if let Some(p) = h.w.downcast_ref::<gtk::Picture>() {
                    p.set_paintable(Some(&texture(img)));
                }
            }
            (
                Leaf::Table { data, sel },
                Extra::Table {
                    data: shared,
                    store,
                    sel: selm,
                    view,
                },
            ) => {
                let old_data = shared.borrow().clone();
                if old_data.version != data.version || old_data.rows.len() != data.rows.len() {
                    *shared.borrow_mut() = data.clone();
                    if old_data.cols != data.cols || old_data.icon != data.icon {
                        let cols: Vec<gtk::ColumnViewColumn> = (0..view.columns().n_items())
                            .filter_map(|i| view.columns().item(i).and_downcast())
                            .collect();
                        for c in cols {
                            view.remove_column(&c);
                        }
                        add_columns(view, shared);
                    }
                    let items: Vec<String> = (0..data.rows.len()).map(|i| i.to_string()).collect();
                    let refs: Vec<&str> = items.iter().map(String::as_str).collect();
                    store.splice(0, store.n_items(), &refs);
                }
                let want = sel.map(|s| s as u32).unwrap_or(gtk::INVALID_LIST_POSITION);
                if selm.selected() != want {
                    selm.set_selected(want);
                    if want != gtk::INVALID_LIST_POSITION {
                        view.scroll_to(want, None, gtk::ListScrollFlags::NONE, None);
                    }
                }
            }
            _ => {}
        }
    }

    fn place(&mut self, h: &H, r: Rect) {
        self.fixed.move_(&h.w, r.left() as f64, r.top() as f64);
        h.w.set_size_request(r.width().max(1.0) as i32, r.height().max(1.0) as i32);
        if let Extra::Table { data, view, .. } = &*h.extra {
            fit_columns(view, &data.borrow(), r.width());
        }
        if let Extra::Canvas { size, stale, .. } = &*h.extra {
            if size.get() != r.size() {
                size.set(r.size());
                stale.set(true);
            }
        }
    }

    fn set_tip(&mut self, h: &H, tip: Option<&str>) {
        h.w.set_tooltip_text(tip);
    }

    fn destroy(&mut self, h: H) {
        self.fixed.remove(&h.w);
    }
}

impl Ops<'_> {
    fn put(&mut self, _key: &str, h: H) -> H {
        self.fixed.put(&h.w, 0.0, 0.0);
        h
    }
}

// ----------------------------------------------------------------- metrics

/// Measures text and controls with real (hidden) widgets so layout matches
/// the user's fonts and GTK theme.
struct Meter {
    labels: HashMap<(TextStyle, bool), gtk::Label>,
    button: gtk::Button,
    link: gtk::Button,
    check: gtk::CheckButton,
    drop: gtk::DropDown,
    entry: gtk::SearchEntry,
    host: gtk::Box,
}

impl Meter {
    fn new(host: gtk::Box) -> Meter {
        let button = gtk::Button::with_label("x");
        let link = gtk::Button::with_label("x");
        link.add_css_class("flat");
        let check = gtk::CheckButton::with_label("x");
        let drop = gtk::DropDown::from_strings(&["x"]);
        let entry = gtk::SearchEntry::new();
        for w in [
            button.upcast_ref::<gtk::Widget>(),
            link.upcast_ref(),
            check.upcast_ref(),
            drop.upcast_ref(),
            entry.upcast_ref(),
        ] {
            host.append(w);
        }
        Meter {
            labels: HashMap::new(),
            button,
            link,
            check,
            drop,
            entry,
            host,
        }
    }

    fn label(&mut self, style: TextStyle, wrap: bool) -> &gtk::Label {
        let host = self.host.clone();
        self.labels.entry((style, wrap)).or_insert_with(|| {
            let l = new_label("", style, wrap, None, false);
            l.set_ellipsize(gtk::pango::EllipsizeMode::None);
            host.append(&l);
            l
        })
    }
}

fn natural(w: &impl IsA<gtk::Widget>, for_w: i32) -> Vec2 {
    let (_, nw, _, _) = w.measure(gtk::Orientation::Horizontal, -1);
    let (_, nh, _, _) = w.measure(gtk::Orientation::Vertical, for_w);
    Vec2::new(nw as f32, nh as f32)
}

impl Metrics for Meter {
    fn measure(&mut self, leaf: &Leaf, max_w: f32) -> Vec2 {
        match leaf {
            Leaf::Text {
                text, style, wrap, ..
            } => {
                let l = self.label(*style, *wrap).clone();
                l.set_text(text);
                let (_, nw, _, _) = l.measure(gtk::Orientation::Horizontal, -1);
                let w = (nw as f32).min(max_w.max(1.0));
                let (_, nh, _, _) = l.measure(gtk::Orientation::Vertical, w as i32);
                Vec2::new(w.ceil() + 1.0, nh as f32)
            }
            Leaf::Button { label, kind, .. } => {
                let b = if *kind == BtnKind::Link {
                    &self.link
                } else {
                    &self.button
                };
                b.set_label(label);
                natural(b, -1)
            }
            Leaf::Check { label, .. } => {
                self.check.set_label(Some(label));
                natural(&self.check, -1)
            }
            Leaf::Choice { items, .. } => {
                // The button shows the selected item, so size for the widest.
                let mut s = Vec2::ZERO;
                for it in items {
                    self.drop
                        .set_model(Some(&gtk::StringList::new(&[it.as_str()])));
                    s = s.max(natural(&self.drop, -1));
                }
                Vec2::new(s.x + 4.0, s.y)
            }
            Leaf::Entry { .. } => Vec2::new(220.0, natural(&self.entry, -1).y),
            Leaf::Slider { .. } => Vec2::new(160.0, 24.0),
            Leaf::Level { .. } => Vec2::new(120.0, 8.0),
            Leaf::Image(img) => img.size_pt(),
            Leaf::Canvas(_) => Vec2::new(200.0, 120.0),
            Leaf::Table { .. } => Vec2::new(400.0, 240.0),
            Leaf::Panel(PanelStyle::Separator) => Vec2::new(max_w, 1.0),
            Leaf::Panel(_) => Vec2::ZERO,
        }
    }
}

// --------------------------------------------------------------- the window

struct Gui {
    shell: Shell,
    window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    search: gtk::SearchEntry,
    fav: gtk::Button,
    refresh: gtk::Button,
    spinner: gtk::Spinner,
    places: gtk::ListBox,
    places_btn: gtk::MenuButton,
    nav: gtk::ListBox,
    nav_pages: Vec<Page>,
    nav_sig: Vec<(Page, Option<String>)>,
    sidebar: adw::ToolbarView,
    festive: gtk::Box,
    festive_pic: gtk::Picture,
    festive_label: gtk::Label,
    banner: adw::Banner,
    toasts: adw::ToastOverlay,
    /// "Finding your location…", shown until the answer arrives.
    locating: Option<adw::Toast>,
    scroller: gtk::ScrolledWindow,
    fixed: gtk::Fixed,
    rec: Reconciler<H>,
    meter: Meter,
    ctl: Rc<Ctl>,
    dyn_css: gtk::CssProvider,
    accent: Option<Color32>,
    size: (i32, i32),
    page: Option<Page>,
    dirty: bool,
    ticks: u64,
    last_notice: Option<String>,
    notes: Vec<notify::Note>,
}

/// Accent colour from the desktop portal (GNOME 47+, KDE), if set.
fn portal_accent() -> Option<Color32> {
    let conn = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).ok()?;
    let r = conn
        .call_sync(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            "ReadOne",
            Some(&("org.freedesktop.appearance", "accent-color").to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            400,
            None::<&gio::Cancellable>,
        )
        .ok()?;
    let mut v = r.child_value(0);
    while let Some(inner) = v.as_variant() {
        v = inner;
    }
    let (r, g, b) = v.get::<(f64, f64, f64)>()?;
    if !(0.0..=1.0).contains(&r) || !(0.0..=1.0).contains(&g) || !(0.0..=1.0).contains(&b) {
        return None;
    }
    Some(Color32::from_rgb(
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    ))
}

fn hexc(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

impl Gui {
    fn look(&self) -> Look {
        let sm = adw::StyleManager::default();
        let dark = sm.is_dark();
        let accent = self.accent.unwrap_or(if dark {
            Color32::from_rgb(0x78, 0xAE, 0xED)
        } else {
            Color32::from_rgb(0x35, 0x84, 0xE4)
        });
        let anim = gtk::Settings::default()
            .map(|s| s.is_gtk_enable_animations())
            .unwrap_or(true);
        Look {
            dark,
            accent,
            reduce_motion: !anim,
        }
    }

    fn scale(&self) -> f32 {
        self.window
            .surface()
            .map(|s| s.scale() as f32)
            .unwrap_or(self.window.scale_factor() as f32)
            .max(1.0)
    }

    fn apply_appearance(&self) {
        let sm = adw::StyleManager::default();
        sm.set_color_scheme(match self.shell.core.settings.appearance {
            Appearance::Auto => adw::ColorScheme::Default,
            Appearance::Light => adw::ColorScheme::ForceLight,
            Appearance::Dark => adw::ColorScheme::ForceDark,
        });
    }

    fn update_css(&self, festive: Option<Color32>) {
        let mut css = String::new();
        if let Some(a) = self.accent {
            css.push_str(&format!(
                "@define-color accent_bg_color {0};\n@define-color accent_color {0};\n",
                hexc(a)
            ));
        }
        if let Some(t) = festive {
            css.push_str(&format!(
                ".wx-festive {{ color: {0}; }}\n.wx-festive-sidebar {{ background-image: linear-gradient(to bottom, alpha({0}, 0.10), transparent 40%); }}\n",
                hexc(t)
            ));
        }
        self.dyn_css.load_from_string(&css);
    }

    fn chrome(&mut self) {
        let tb = self.shell.toolbar();
        self.window.set_title(Some(&self.shell.window_title()));
        self.title.set_title(&tb.title);
        self.title.set_subtitle(&tb.subtitle);
        if !self.search.has_focus() && self.search.text() != tb.search {
            self.ctl.updating.set(true);
            self.search.set_text(&tb.search);
            self.ctl.updating.set(false);
        }
        match tb.favorite {
            Some(on) => {
                self.fav.set_sensitive(true);
                self.fav.set_icon_name(if on {
                    "starred-symbolic"
                } else {
                    "non-starred-symbolic"
                });
                self.fav.set_tooltip_text(Some(if on {
                    "Remove from favorites"
                } else {
                    "Add to favorites"
                }));
            }
            None => {
                self.fav.set_sensitive(false);
                self.fav.set_icon_name("non-starred-symbolic");
            }
        }
        self.spinner.set_spinning(tb.loading);
        self.spinner.set_visible(tb.loading);
        self.refresh.set_visible(!tb.loading);

        // Places popover
        while let Some(c) = self.places.first_child() {
            self.places.remove(&c);
        }
        if tb.places.is_empty() {
            let l = gtk::Label::new(Some("No favorites yet"));
            l.add_css_class("dim-label");
            l.set_margin_top(8);
            l.set_margin_bottom(8);
            self.places.append(&l);
        }
        for p in &tb.places {
            let l = gtk::Label::new(Some(p));
            l.set_xalign(0.0);
            l.set_margin_start(6);
            l.set_margin_end(6);
            self.places.append(&l);
        }

        // Sidebar (rows are only rebuilt when their labels or badges change)
        let items = self.shell.sidebar();
        let sig: Vec<(Page, Option<String>)> =
            items.iter().map(|i| (i.page, i.badge.clone())).collect();
        self.ctl.updating.set(true);
        if sig != self.nav_sig {
            self.nav_sig = sig;
            while let Some(c) = self.nav.first_child() {
                self.nav.remove(&c);
            }
            self.nav_pages.clear();
        }
        let fresh = self.nav_pages.is_empty();
        for it in items.iter().filter(|_| fresh) {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            b.set_margin_top(4);
            b.set_margin_bottom(4);
            let img = gtk::Image::from_icon_name(it.page.symbol().gtk);
            let l = gtk::Label::new(Some(it.label));
            l.set_xalign(0.0);
            l.set_hexpand(true);
            b.append(&img);
            b.append(&l);
            if let Some(badge) = &it.badge {
                let bl = gtk::Label::new(Some(badge));
                bl.add_css_class("wx-badge");
                bl.add_css_class("numeric");
                b.append(&bl);
            }
            self.nav.append(&b);
            self.nav_pages.push(it.page);
        }
        if let Some(i) = self.nav_pages.iter().position(|p| *p == self.shell.page) {
            let row = self.nav.row_at_index(i as i32);
            if self.nav.selected_row() != row {
                self.nav.select_row(row.as_ref());
            }
        }
        self.ctl.updating.set(false);

        // Festive touches
        match self.shell.festive() {
            Some(f) => {
                self.festive.set_visible(true);
                self.festive_label.set_text(f.greeting);
                self.festive_pic.set_paintable(Some(&texture(&f.icon)));
                self.sidebar.add_css_class("wx-festive-sidebar");
                self.update_css(Some(f.tint));
            }
            None => {
                self.festive.set_visible(false);
                self.sidebar.remove_css_class("wx-festive-sidebar");
                self.update_css(None);
            }
        }

        // Status
        if !self.shell.core.is_locating() {
            if let Some(t) = self.locating.take() {
                t.dismiss();
            }
        }
        match self.shell.status() {
            Some((msg, true)) => {
                self.banner.set_title(&msg);
                self.banner.set_revealed(true);
            }
            Some((msg, false)) => {
                self.banner.set_revealed(false);
                if self.last_notice.as_deref() != Some(&msg) && !msg.starts_with("Loading") {
                    let t = adw::Toast::new(&msg);
                    if self.shell.core.is_locating() {
                        t.set_timeout(0);
                        self.locating = Some(t.clone());
                    }
                    self.toasts.add_toast(t);
                }
                self.last_notice = Some(msg);
            }
            None => {
                self.banner.set_revealed(false);
                self.last_notice = None;
            }
        }
    }

    fn rebuild(&mut self) {
        let w = self.scroller.width();
        let h = self.scroller.height();
        if w < 50 || h < 50 {
            self.dirty = true;
            return;
        }
        self.dirty = false;
        self.shell.width = w as f32;
        self.shell.scale = self.scale();
        let page = self.shell.page;
        let node = self.shell.build();
        let (placed, ch) = layout_page(&mut self.meter, &node, w as f32, h as f32, page.scrolls());
        self.ctl.updating.set(true);
        let mut ops = Ops {
            fixed: &self.fixed,
            ctl: &self.ctl,
            new_panels: false,
        };
        if self.page != Some(page) {
            // A new page starts from scratch (and at the top).
            self.rec.clear(&mut ops);
        }
        self.rec.sync(&mut ops, &placed);
        if ops.new_panels {
            // Card backgrounds go underneath everything else.
            for p in placed.iter().rev() {
                if matches!(p.leaf, Leaf::Panel(_)) {
                    if let Some(hd) = self.rec.handle(&p.key) {
                        hd.w.insert_after(&self.fixed, None::<&gtk::Widget>);
                    }
                }
            }
        }
        self.ctl.updating.set(false);
        self.fixed.set_size_request(w, ch.ceil() as i32);
        self.scroller.set_vscrollbar_policy(if page.scrolls() {
            gtk::PolicyType::Automatic
        } else {
            gtk::PolicyType::Never
        });
        if self.page != Some(page) {
            self.scroller.vadjustment().set_value(0.0);
            self.page = Some(page);
        }
        drop(node);
        self.paint_canvases(true);
    }

    fn paint_canvases(&mut self, all: bool) {
        let mut todo: Vec<(CanvasId, gtk::Picture, Vec2)> = Vec::new();
        for (_, h) in self.rec.keys() {
            if let Extra::Canvas {
                id,
                pic,
                size,
                stale,
            } = &*h.extra
            {
                let s = size.get();
                if s.x < 2.0 || s.y < 2.0 {
                    continue;
                }
                let anim_ok = *id != CanvasId::Scene || self.ticks % 2 == 0;
                if stale.get() || all || (anim_ok && self.shell.canvas_wants_frame(*id)) {
                    stale.set(false);
                    todo.push((*id, pic.clone(), s));
                }
            }
        }
        for (id, pic, s) in todo {
            let t0 = std::time::Instant::now();
            let (img, fx) = self.shell.canvas_frame(id, s);
            let t1 = t0.elapsed();
            pic.set_paintable(Some(&frame_texture(&img)));
            if std::env::var_os("WEATHER_TIMING").is_some() {
                eprintln!(
                    "canvas {id:?} {}x{} render {t1:?} total {:?}",
                    img.w,
                    img.h,
                    t0.elapsed()
                );
            }
            if id != CanvasId::HourlyChart {
                use eframe::egui::CursorIcon as C;
                let name = match self.shell.canvas_cursor(id) {
                    C::Grab => "grab",
                    C::Grabbing => "grabbing",
                    C::PointingHand => "pointer",
                    _ => "default",
                };
                pic.set_cursor_from_name(Some(name));
            }
            self.effects(fx);
        }
    }

    fn effects(&mut self, fx: Vec<Effect>) {
        for e in fx {
            match e {
                Effect::Rebuild => self.dirty = true,
                Effect::Chrome => self.chrome(),
                Effect::Appearance => self.apply_appearance(),
                Effect::Notify {
                    note,
                    os,
                    popup,
                    sound,
                } => {
                    if os {
                        if let Err(e) = notify::send_native(&note.title, &note.body, note.severe) {
                            self.toasts.add_toast(adw::Toast::new(&e));
                        }
                    }
                    if popup {
                        let t = adw::Toast::builder()
                            .title(escape(&format!("{}: {}", note.title, note.body)))
                            .timeout(if note.severe { 0 } else { 6 })
                            .button_label("Show")
                            .action_name("win.open-note")
                            .action_target(&(self.notes.len() as i32).to_variant())
                            .build();
                        self.notes.push(note);
                        self.toasts.add_toast(t);
                    }
                    if sound {
                        gdk::Display::default().inspect(|d| d.beep());
                    }
                }
                Effect::OpenUrl(url) => {
                    gtk::UriLauncher::new(&url).launch(
                        Some(&self.window),
                        None::<&gio::Cancellable>,
                        |_| {},
                    );
                }
                Effect::Relaunch => app_core::relaunch(),
                Effect::Restart(path) => app_core::restart(&path),
                Effect::FocusSearch => {
                    self.search.grab_focus();
                }
                Effect::SettingsWindow => {
                    self.shell.page = Page::Settings;
                    self.dirty = true;
                    self.chrome();
                }
            }
        }
    }

    fn process(&mut self) {
        self.ctl.pending.set(false);
        let q: Vec<(String, Ev)> = std::mem::take(&mut *self.ctl.queue.borrow_mut());
        for (k, ev) in q {
            if let Some(rest) = k.strip_prefix("canvas-input:") {
                if let Ev::Canvas(i) = ev {
                    let id = match rest {
                        "canvas-Map" => CanvasId::Map,
                        "canvas-Scene" => CanvasId::Scene,
                        _ => CanvasId::HourlyChart,
                    };
                    self.shell.canvas_input(id, i);
                }
                continue;
            }
            let fx = self.shell.on(&k, ev);
            self.effects(fx);
        }
        if self.dirty {
            self.rebuild();
        }
        self.paint_canvases(false);
    }

    fn tick(&mut self) {
        self.ticks += 1;
        if self.ticks % 2 == 0 {
            let fx = self.shell.tick();
            self.effects(fx);
            let look = self.look();
            if self.shell.set_look(look) {
                TEXTURES.with(|t| t.borrow_mut().clear());
                self.dirty = true;
                self.chrome();
            }
            let sc = self.scale();
            if (sc - self.shell.scale).abs() > 0.01 {
                self.dirty = true;
            }
        }
        let size = (self.scroller.width(), self.scroller.height());
        if size != self.size {
            self.size = size;
            self.dirty = true;
        }
        if self.dirty {
            self.rebuild();
        } else {
            self.paint_canvases(false);
        }
    }
}

// --------------------------------------------------------------------- run

pub fn run(initial: Option<String>) -> i32 {
    if gtk::init().is_err() || adw::init().is_err() {
        eprintln!("weather-gui-gtk: GTK could not start (no display?)");
        return 3;
    }
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let initial = RefCell::new(initial);
    let keep: Rc<RefCell<Option<Rc<RefCell<Gui>>>>> = Rc::new(RefCell::new(None));
    let keep2 = keep.clone();
    app.connect_activate(move |app| {
        if keep2.borrow().is_some() {
            return;
        }
        let gui = build(app, initial.borrow_mut().take());
        *keep2.borrow_mut() = Some(gui);
    });
    let code = app.run_with_args(&["weather-gui-gtk"]);
    drop(keep);
    i32::from(code)
}

fn build(app: &adw::Application, initial: Option<String>) -> Rc<RefCell<Gui>> {
    let css = gtk::CssProvider::new();
    css.load_from_string(CSS);
    let dyn_css = gtk::CssProvider::new();
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &d,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        gtk::style_context_add_provider_for_display(
            &d,
            &dyn_css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Weather")
        .default_width(1120)
        .default_height(780)
        .width_request(720)
        .height_request(560)
        .icon_name("weather-few-clouds")
        .build();

    // ---- sidebar
    let nav = gtk::ListBox::new();
    nav.add_css_class("navigation-sidebar");
    nav.set_selection_mode(gtk::SelectionMode::Single);
    let festive = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    festive.add_css_class("wx-festive");
    let festive_pic = gtk::Picture::new();
    festive_pic.set_size_request(18, 18);
    festive_pic.set_can_shrink(true);
    let festive_label = gtk::Label::new(None);
    festive.append(&festive_pic);
    festive.append(&festive_label);
    festive.set_visible(false);
    let meter_host = gtk::Box::new(gtk::Orientation::Vertical, 0);
    meter_host.set_visible(false);
    let side_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    side_box.append(&festive);
    let side_scroll = gtk::ScrolledWindow::new();
    side_scroll.set_child(Some(&nav));
    side_scroll.set_vexpand(true);
    side_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    side_box.append(&side_scroll);
    side_box.append(&meter_host);
    let side_header = adw::HeaderBar::new();
    side_header.set_title_widget(Some(&adw::WindowTitle::new("Weather", "")));
    let sidebar = adw::ToolbarView::new();
    sidebar.add_top_bar(&side_header);
    sidebar.set_content(Some(&side_box));

    // ---- content header
    let title = adw::WindowTitle::new("Weather", "");
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("City, ZIP code or lat,lon"));
    search.set_width_chars(24);
    let places_box = gtk::ListBox::new();
    places_box.set_selection_mode(gtk::SelectionMode::None);
    places_box.set_activate_on_single_click(true);
    places_box.add_css_class("navigation-sidebar");
    let pop = gtk::Popover::new();
    pop.set_child(Some(&places_box));
    let places_btn = gtk::MenuButton::new();
    places_btn.set_icon_name("view-list-bullet-symbolic");
    places_btn.set_tooltip_text(Some("Favorite places"));
    places_btn.set_popover(Some(&pop));
    let fav = gtk::Button::from_icon_name("non-starred-symbolic");
    let here = gtk::Button::from_icon_name("find-location-symbolic");
    here.set_tooltip_text(Some("My location"));
    let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh.set_tooltip_text(Some("Refresh"));
    let spinner = gtk::Spinner::new();
    spinner.set_visible(false);
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));
    header.pack_start(&search);
    header.pack_start(&here);
    header.pack_end(&refresh);
    header.pack_end(&spinner);
    header.pack_end(&fav);
    header.pack_end(&places_btn);

    // ---- content
    let fixed = gtk::Fixed::new();
    let scroller = gtk::ScrolledWindow::new();
    // External: page content never forces the window wider.
    scroller.set_hscrollbar_policy(gtk::PolicyType::External);
    scroller.set_child(Some(&fixed));
    scroller.set_vexpand(true);
    scroller.set_hexpand(true);
    let banner = adw::Banner::new("");
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&scroller));
    let content = adw::ToolbarView::new();
    content.add_css_class("wx-content");
    content.add_top_bar(&header);
    content.add_top_bar(&banner);
    content.set_content(Some(&toasts));

    let split = adw::NavigationSplitView::new();
    split.set_min_sidebar_width(200.0);
    split.set_max_sidebar_width(250.0);
    split.set_sidebar(Some(&adw::NavigationPage::new(&sidebar, "Weather")));
    split.set_content(Some(&adw::NavigationPage::new(&content, "Forecast")));
    window.set_content(Some(&split));

    // ---- state
    let ctl = Rc::new(Ctl::default());
    let core = Core::new(Arc::new(|| {}));
    let mut shell = Shell::new(core, false);
    if !shell.core.cfg.extra.contains_key("gui.delivery") {
        // The System look uses OS notifications by default.
        shell.core.settings.delivery = crate::settings::Delivery::System;
    }
    if let Some(p) = Page::from_env() {
        shell.page = p;
    }
    let gui = Rc::new(RefCell::new(Gui {
        shell,
        window: window.clone(),
        title,
        search: search.clone(),
        fav: fav.clone(),
        refresh: refresh.clone(),
        spinner,
        places: places_box.clone(),
        places_btn,
        nav: nav.clone(),
        nav_pages: Vec::new(),
        nav_sig: Vec::new(),
        sidebar,
        festive,
        festive_pic,
        festive_label,
        banner,
        toasts,
        locating: None,
        scroller,
        fixed,
        rec: Reconciler::default(),
        meter: Meter::new(meter_host),
        ctl: ctl.clone(),
        dyn_css,
        accent: portal_accent(),
        size: (0, 0),
        page: None,
        dirty: true,
        ticks: 0,
        last_notice: None,
        notes: Vec::new(),
    }));

    // Event processing from an idle callback.
    let weak: Weak<RefCell<Gui>> = Rc::downgrade(&gui);
    *ctl.kick.borrow_mut() = Some(Box::new(move || {
        let w = weak.clone();
        // Not at idle priority: a busy map must not keep clicks waiting.
        glib::idle_add_local_full(glib::Priority::DEFAULT, move || {
            if let Some(g) = w.upgrade() {
                if let Ok(mut g) = g.try_borrow_mut() {
                    g.process();
                } else {
                    // Busy: try again shortly.
                    let w2 = Rc::downgrade(&g);
                    glib::timeout_add_local_once(std::time::Duration::from_millis(10), move || {
                        if let Some(g) = w2.upgrade() {
                            g.borrow_mut().process();
                        }
                    });
                }
            }
            glib::ControlFlow::Break
        });
    }));

    // Toolbar signals
    {
        let c = ctl.clone();
        search.connect_activate(move |e| c.push("tb-search", Ev::Submit(e.text().to_string())));
        let c = ctl.clone();
        search.connect_search_changed(move |e| c.push("tb-search", Ev::Text(e.text().to_string())));
        let c = ctl.clone();
        here.connect_clicked(move |_| c.push("tb-here", Ev::Click));
        let c = ctl.clone();
        fav.connect_clicked(move |_| c.push("tb-fav", Ev::Click));
        let c = ctl.clone();
        refresh.connect_clicked(move |_| c.push("tb-refresh", Ev::Click));
        let c = ctl.clone();
        let p2 = pop.clone();
        places_box.connect_row_activated(move |_, row| {
            p2.popdown();
            c.push("tb-place", Ev::Select(row.index().max(0) as usize));
        });
        let c = ctl.clone();
        nav.connect_row_selected(move |_, row| {
            if let Some(r) = row {
                c.push("nav", Ev::Select(r.index().max(0) as usize));
            }
        });
    }

    // Notification "Show" buttons
    {
        let w = Rc::downgrade(&gui);
        let act = gio::SimpleAction::new("open-note", Some(glib::VariantTy::INT32));
        act.connect_activate(move |_, v| {
            let Some(i) = v.and_then(|v| v.get::<i32>()) else {
                return;
            };
            if let Some(g) = w.upgrade() {
                let mut g = g.borrow_mut();
                if let Some(n) = g.notes.get(i as usize).cloned() {
                    g.shell.open_note(&n);
                    g.dirty = true;
                    g.chrome();
                    g.rebuild();
                }
            }
        });
        window.add_action(&act);
    }

    // Keyboard shortcuts: Ctrl+F search, Ctrl+R / F5 refresh, Ctrl+, settings.
    {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let c = ctl.clone();
        let s2 = search.clone();
        keys.connect_key_pressed(move |_, key, _, m| {
            let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
            if ctrl && key == gdk::Key::f {
                s2.grab_focus();
                glib::Propagation::Stop
            } else if (ctrl && key == gdk::Key::r) || key == gdk::Key::F5 {
                c.push("tb-refresh", Ev::Click);
                glib::Propagation::Stop
            } else if ctrl && key == gdk::Key::comma {
                c.push("page:Settings", Ev::Click);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);
    }

    {
        let g = gui.borrow();
        g.apply_appearance();
        g.update_css(None);
    }
    {
        let mut g = gui.borrow_mut();
        let look = g.look();
        g.shell.set_look(look);
        g.shell.core.start(initial);
        g.chrome();
    }

    let w = Rc::downgrade(&gui);
    glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
        let Some(g) = w.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if let Ok(mut g) = g.try_borrow_mut() {
            g.tick();
        }
        glib::ControlFlow::Continue
    });

    window.present();
    gui
}
