//! macOS front end on AppKit: a vibrant source-list sidebar with SF Symbols,
//! a unified toolbar (places, favourite, refresh, search), the menu bar with a
//! separate Settings window, light / dark and the accent colour from System
//! Settings, and AppKit controls for page content.

use super::canvas::Input;
use super::shell::{Effect, Look, Page, Shell};
use super::ui::{
    col, layout_page, BtnKind, CanvasId, Controls, Ev, Image, Leaf, Metrics, PanelStyle,
    Reconciler, TableData, TextStyle,
};
use crate::app_core::{self, Core};
use crate::notify::{self, Note};
use crate::settings::Appearance;
use eframe::egui::{Color32, Pos2, Rect, Vec2};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{
    define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Tags below this are fixed controls; page controls get tags from here up.
const FIRST_TAG: isize = 100;
const SIDE_TAG: isize = 1;
const SEARCH_TAG: isize = 2;
const TOAST_SHOW_TAG: isize = 3;
const TOAST_CLOSE_TAG: isize = 4;

const TOAST_W: f64 = 360.0;
const TOAST_H: f64 = 92.0;
const INFO_H: f64 = 34.0;
const FESTIVE_H: f64 = 40.0;

// ------------------------------------------------------------------ state

/// State the AppKit callbacks need. It lives outside `Gui` because AppKit
/// calls back (table data, selection changes) while `Gui` is busy.
struct St {
    queue: Vec<(String, Ev)>,
    updating: bool,
    posted: bool,
    tags: HashMap<isize, String>,
    next_tag: isize,
    tables: HashMap<isize, Rc<TableData>>,
    side: Vec<SideRow>,
    main_window: usize,
    settings_window: usize,
}

#[derive(Clone)]
struct SideRow {
    sf: &'static str,
    label: &'static str,
    badge: Option<String>,
}

thread_local! {
    static ST: RefCell<St> = RefCell::new(St {
        queue: Vec::new(),
        updating: false,
        posted: false,
        tags: HashMap::new(),
        next_tag: FIRST_TAG,
        tables: HashMap::new(),
        side: Vec::new(),
        main_window: 0,
        settings_window: 0,
    });
    static GUI: RefCell<Option<Gui>> = const { RefCell::new(None) };
    static DEL: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
    static ITEMS: RefCell<HashMap<String, Retained<NSToolbarItem>>> = RefCell::new(HashMap::new());
    static IMAGES: RefCell<HashMap<u64, Retained<NSImage>>> = RefCell::new(HashMap::new());
}

fn set_updating(on: bool) {
    ST.with(|s| s.borrow_mut().updating = on);
}

fn new_tag(key: &str) -> isize {
    ST.with(|s| {
        let mut s = s.borrow_mut();
        let t = s.next_tag;
        s.next_tag += 1;
        s.tags.insert(t, key.to_string());
        t
    })
}

/// Queue a control event; it is handled on the next run loop pass so AppKit
/// callbacks never re-enter the app.
fn push(key: impl Into<String>, ev: Ev) {
    let key = key.into();
    if std::env::var_os("WEATHER_DEBUG").is_some() {
        eprintln!("event {key} {ev:?}");
    }
    let post = ST.with(|s| {
        let mut s = s.borrow_mut();
        if s.updating {
            return false;
        }
        s.queue.push((key, ev));
        !std::mem::replace(&mut s.posted, true)
    });
    if post {
        post_process(0.0);
    }
}

fn push_tag(tag: isize, ev: Ev) {
    let key = match tag {
        SEARCH_TAG => Some("tb-search".to_string()),
        TOAST_SHOW_TAG => Some("@toast-show".to_string()),
        TOAST_CLOSE_TAG => Some("@toast-close".to_string()),
        _ => ST.with(|s| s.borrow().tags.get(&tag).cloned()),
    };
    if let Some(k) = key {
        push(k, ev);
    }
}

fn post_process(delay: f64) {
    DEL.with(|d| {
        if let Some(d) = d.get() {
            let modes = NSArray::from_slice(&[unsafe { NSRunLoopCommonModes }]);
            unsafe {
                d.performSelector_withObject_afterDelay_inModes(sel!(process:), None, delay, &modes)
            };
        }
    });
}

/// Run `f` on the window state unless it is already in use.
fn with_gui(f: impl FnOnce(&mut Gui)) -> bool {
    GUI.with(|g| match g.try_borrow_mut() {
        Ok(mut g) => match g.as_mut() {
            Some(g) => {
                f(g);
                true
            }
            None => true,
        },
        Err(_) => false,
    })
}

// ---------------------------------------------------------------- helpers

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w.max(0.0), h.max(0.0)))
}

fn ns_rect(r: Rect) -> NSRect {
    rect(
        r.min.x as f64,
        r.min.y as f64,
        r.width() as f64,
        r.height() as f64,
    )
}

fn any(d: &Delegate) -> &AnyObject {
    d
}

fn color(c: Color32) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        c.r() as f64 / 255.0,
        c.g() as f64 / 255.0,
        c.b() as f64 / 255.0,
        c.a() as f64 / 255.0,
    )
}

fn color32(c: &NSColor) -> Option<Color32> {
    let c = c.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let f = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(Color32::from_rgb(
        f(c.redComponent()),
        f(c.greenComponent()),
        f(c.blueComponent()),
    ))
}

fn font(style: TextStyle) -> Retained<NSFont> {
    let (size, weight) = unsafe {
        match style {
            TextStyle::Hero => (52.0, NSFontWeightLight),
            TextStyle::Title => (24.0, NSFontWeightBold),
            TextStyle::Heading => (15.0, NSFontWeightSemibold),
            TextStyle::Strong => (13.0, NSFontWeightSemibold),
            TextStyle::Body | TextStyle::Secondary => (13.0, NSFontWeightRegular),
            TextStyle::Caption => (11.0, NSFontWeightRegular),
        }
    };
    NSFont::systemFontOfSize_weight(size, weight)
}

fn text_color(style: TextStyle, c: Option<Color32>) -> Retained<NSColor> {
    match c {
        Some(c) => color(c),
        None => match style {
            TextStyle::Secondary | TextStyle::Caption => NSColor::secondaryLabelColor(),
            _ => NSColor::labelColor(),
        },
    }
}

/// Text size in points for `style` (single line, or wrapped at `wrap_w`).
fn text_size(s: &str, style: TextStyle, wrap_w: Option<f64>) -> NSSize {
    let f = font(style);
    let key: &NSString = unsafe { NSFontAttributeName };
    let value: &AnyObject = &f;
    let attrs = NSDictionary::from_slices(&[key], &[value]);
    let text = ns(if s.is_empty() { " " } else { s });
    match wrap_w {
        None => unsafe { text.sizeWithAttributes(Some(&attrs)) },
        Some(w) => {
            unsafe {
                text.boundingRectWithSize_options_attributes_context(
                    NSSize::new(w.max(1.0), 1.0e6),
                    NSStringDrawingOptions::UsesLineFragmentOrigin
                        | NSStringDrawingOptions::UsesFontLeading,
                    Some(&attrs),
                    None,
                )
            }
            .size
        }
    }
}

/// Horizontal padding an NSTextField label adds around its text.
const LABEL_PAD: f64 = 4.0;

fn symbol(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), None)
}

/// Premultiplied RGBA to an NSImage sized in points.
fn make_image(img: &Image) -> Retained<NSImage> {
    let size = NSSize::new(
        img.w as f64 / img.scale.max(0.1) as f64,
        img.h as f64 / img.scale.max(0.1) as f64,
    );
    let out = NSImage::initWithSize(NSImage::alloc(), size);
    if img.w == 0 || img.h == 0 || img.rgba.len() < (img.w * img.h * 4) as usize {
        return out;
    }
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            img.w as isize,
            img.h as isize,
            8,
            4,
            true,
            false,
            NSCalibratedRGBColorSpace,
            NSBitmapFormat(0),
            (img.w * 4) as isize,
            32,
        )
    };
    let Some(rep) = rep else {
        return out;
    };
    let dst = rep.bitmapData();
    if dst.is_null() {
        return out;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(img.rgba.as_ptr(), dst, (img.w * img.h * 4) as usize);
    }
    let rep = rep
        .bitmapImageRepByRetaggingWithColorSpace(&NSColorSpace::sRGBColorSpace())
        .unwrap_or(rep);
    rep.setSize(size);
    out.addRepresentation(&rep);
    out
}

/// Icons and other small images are cached by id.
fn ns_image(img: &Image) -> Retained<NSImage> {
    if let Some(i) = IMAGES.with(|m| m.borrow().get(&img.id).cloned()) {
        return i;
    }
    let i = make_image(img);
    IMAGES.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 600 {
            m.clear();
        }
        m.insert(img.id, i.clone());
    });
    i
}

fn label(mtm: MainThreadMarker, s: &str, style: TextStyle, wrap: bool) -> Retained<NSTextField> {
    let l = if wrap {
        NSTextField::wrappingLabelWithString(&ns(s), mtm)
    } else {
        NSTextField::labelWithString(&ns(s), mtm)
    };
    l.setFont(Some(&font(style)));
    l.setTextColor(Some(&text_color(style, None)));
    l.setSelectable(false);
    if !wrap {
        if let Some(c) = l.cell() {
            c.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        }
    }
    l
}

fn panel_colors(style: PanelStyle, dark: bool) -> (Retained<NSColor>, Retained<NSColor>) {
    let accent = NSColor::controlAccentColor();
    match style {
        PanelStyle::Card | PanelStyle::Separator => {
            if dark {
                (
                    NSColor::whiteColor().colorWithAlphaComponent(0.055),
                    NSColor::whiteColor().colorWithAlphaComponent(0.08),
                )
            } else {
                (NSColor::controlBackgroundColor(), NSColor::separatorColor())
            }
        }
        PanelStyle::CardAccent => (
            accent.colorWithAlphaComponent(if dark { 0.22 } else { 0.12 }),
            accent.colorWithAlphaComponent(0.55),
        ),
        PanelStyle::Warning => (
            NSColor::systemOrangeColor().colorWithAlphaComponent(if dark { 0.2 } else { 0.14 }),
            NSColor::systemOrangeColor().colorWithAlphaComponent(0.5),
        ),
        PanelStyle::Info => (
            NSColor::systemBlueColor().colorWithAlphaComponent(if dark { 0.18 } else { 0.1 }),
            NSColor::systemBlueColor().colorWithAlphaComponent(0.35),
        ),
    }
}

fn styled_box(
    mtm: MainThreadMarker,
    fill: &NSColor,
    border: &NSColor,
    radius: f64,
) -> Retained<NSBox> {
    let b = NSBox::initWithFrame(NSBox::alloc(mtm), rect(0.0, 0.0, 10.0, 10.0));
    b.setBoxType(NSBoxType::Custom);
    b.setTitlePosition(NSTitlePosition::NoTitle);
    b.setBorderWidth(1.0);
    b.setCornerRadius(radius);
    b.setFillColor(fill);
    b.setBorderColor(border);
    b
}

// ---------------------------------------------------------------- classes

define_class!(
    /// A flipped (top-down) plain container view.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "WxFlipView"]
    struct Flip;

    impl Flip {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl Flip {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Flip> {
        let this = Flip::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

struct CanvasIvars {
    key: String,
    id: CanvasId,
    image: RefCell<Option<Retained<NSImage>>>,
    stale: Cell<bool>,
    /// 0 arrow, 1 open hand, 2 closed hand, 3 pointing hand.
    cursor: Cell<u8>,
}

define_class!(
    /// Shows a custom-drawn bitmap (map, chart, holiday scene) and forwards
    /// pointer input to it.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "WxCanvasView"]
    #[ivars = CanvasIvars]
    struct CanvasView;

    impl CanvasView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(img) = &*self.ivars().image.borrow() {
                unsafe {
                    img.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                        self.bounds(),
                        NSRect::ZERO,
                        NSCompositingOperation::SourceOver,
                        1.0,
                        true,
                        None,
                    )
                };
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            self.send(Input::Down(self.pos(e)));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, e: &NSEvent) {
            self.send(Input::Up(self.pos(e)));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            self.send(Input::Move(self.pos(e)));
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            self.send(Input::Move(self.pos(e)));
            self.apply_cursor();
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _e: &NSEvent) {
            self.send(Input::Leave);
            NSCursor::arrowCursor().set();
        }

        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, _e: &NSEvent) {
            self.apply_cursor();
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            if self.ivars().id != CanvasId::Map {
                // Let the page scroll.
                let _: () = unsafe { msg_send![super(self), scrollWheel: e] };
                return;
            }
            let k = if e.hasPreciseScrollingDeltas() { 1.0 } else { 12.0 };
            let d = Vec2::new(
                (e.scrollingDeltaX() * k) as f32,
                (e.scrollingDeltaY() * k) as f32,
            );
            if e.modifierFlags().contains(NSEventModifierFlags::Command) {
                self.send(Input::Zoom(1.0 + d.y / 200.0));
            } else {
                self.send(Input::Scroll(d));
            }
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, e: &NSEvent) {
            if self.ivars().id == CanvasId::Map {
                self.send(Input::Zoom((1.0 + e.magnification()) as f32));
            }
        }
    }
);

impl CanvasView {
    fn new(mtm: MainThreadMarker, key: &str, id: CanvasId) -> Retained<CanvasView> {
        let this = CanvasView::alloc(mtm).set_ivars(CanvasIvars {
            key: key.to_string(),
            id,
            image: RefCell::new(None),
            stale: Cell::new(true),
            cursor: Cell::new(0),
        });
        let v: Retained<CanvasView> =
            unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, 10.0, 10.0)] };
        let opts = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::CursorUpdate
            | NSTrackingAreaOptions::ActiveInKeyWindow
            | NSTrackingAreaOptions::InVisibleRect;
        let ta = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                opts,
                Some(&v),
                None,
            )
        };
        v.addTrackingArea(&ta);
        v
    }

    fn pos(&self, e: &NSEvent) -> Pos2 {
        let p = self.convertPoint_fromView(e.locationInWindow(), None);
        Pos2::new(p.x as f32, p.y as f32)
    }

    fn send(&self, i: Input) {
        push(format!("canvas-input:{}", self.ivars().key), Ev::Canvas(i));
    }

    fn apply_cursor(&self) {
        let c = match self.ivars().cursor.get() {
            1 => NSCursor::openHandCursor(),
            2 => NSCursor::closedHandCursor(),
            3 => NSCursor::pointingHandCursor(),
            _ => NSCursor::arrowCursor(),
        };
        c.set();
    }

    fn set_image(&self, img: Retained<NSImage>) {
        *self.ivars().image.borrow_mut() = Some(img);
        self.setNeedsDisplay(true);
    }
}

define_class!(
    /// Target, data source and delegate for every control, table, toolbar,
    /// window and menu item.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WxDelegate"]
    struct Delegate;

    impl Delegate {
        #[unsafe(method(tick:))]
        fn tick(&self, _t: Option<&AnyObject>) {
            with_gui(|g| g.tick());
        }

        #[unsafe(method(process:))]
        fn process(&self, _o: Option<&AnyObject>) {
            if !with_gui(|g| g.process()) {
                post_process(0.02);
            }
        }

        #[unsafe(method(buttonClicked:))]
        fn button_clicked(&self, s: &NSControl) {
            push_tag(s.tag(), Ev::Click);
        }

        #[unsafe(method(checkToggled:))]
        fn check_toggled(&self, s: &NSButton) {
            push_tag(s.tag(), Ev::Toggle(s.state() == NSControlStateValueOn));
        }

        #[unsafe(method(popupChanged:))]
        fn popup_changed(&self, s: &NSPopUpButton) {
            push_tag(s.tag(), Ev::Select(s.indexOfSelectedItem().max(0) as usize));
        }

        #[unsafe(method(sliderMoved:))]
        fn slider_moved(&self, s: &NSSlider) {
            push_tag(s.tag(), Ev::Value(s.doubleValue() as f32));
        }

        #[unsafe(method(fieldSubmitted:))]
        fn field_submitted(&self, s: &NSTextField) {
            let text = s.stringValue().to_string();
            if s.tag() == SEARCH_TAG && text.trim().is_empty() {
                // The search field's clear button also sends its action.
                push_tag(s.tag(), Ev::Text(text));
            } else {
                push_tag(s.tag(), Ev::Submit(text));
            }
        }

        #[unsafe(method(tableActivated:))]
        fn table_activated(&self, s: &NSTableView) {
            let r = s.clickedRow();
            if r >= 0 {
                push_tag(s.tag(), Ev::Activate(r as usize));
            }
        }

        #[unsafe(method(favClicked:))]
        fn fav_clicked(&self, _s: Option<&AnyObject>) {
            push("tb-fav", Ev::Click);
        }

        #[unsafe(method(locateClicked:))]
        fn locate_clicked(&self, _s: Option<&AnyObject>) {
            push("tb-here", Ev::Click);
        }

        #[unsafe(method(refreshClicked:))]
        fn refresh_clicked(&self, _s: Option<&AnyObject>) {
            push("tb-refresh", Ev::Click);
        }

        #[unsafe(method(placeChosen:))]
        fn place_chosen(&self, s: &NSMenuItem) {
            push("tb-place", Ev::Select(s.tag().max(0) as usize));
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _s: Option<&AnyObject>) {
            push("@settings", Ev::Click);
        }

        #[unsafe(method(findPlace:))]
        fn find_place(&self, _s: Option<&AnyObject>) {
            push("@find", Ev::Click);
        }

        #[unsafe(method(showPage:))]
        fn show_page(&self, s: &NSMenuItem) {
            if let Some(p) = Page::ALL.get(s.tag().max(0) as usize) {
                push(format!("page:{}", p.label()), Ev::Click);
            }
        }
    }

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSControlTextEditingDelegate for Delegate {
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, n: &NSNotification) {
            if let Some(f) = n.object().and_then(|o| o.downcast::<NSTextField>().ok()) {
                push_tag(f.tag(), Ev::Text(f.stringValue().to_string()));
            }
        }
    }

    unsafe impl NSTextFieldDelegate for Delegate {}

    unsafe impl NSSearchFieldDelegate for Delegate {}

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, n: &NSNotification) {
            let ptr = n
                .object()
                .map(|o| Retained::as_ptr(&o) as usize)
                .unwrap_or(0);
            let (main, settings) = ST.with(|s| {
                let s = s.borrow();
                (s.main_window, s.settings_window)
            });
            if ptr != 0 && ptr == main {
                NSApplication::sharedApplication(self.mtm()).terminate(None);
            } else if ptr != 0 && ptr == settings {
                push("@settings-closed", Ev::Click);
            }
        }
    }

    unsafe impl NSToolbarDelegate for Delegate {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn toolbar_item(
            &self,
            _tb: &NSToolbar,
            id: &NSString,
            _flag: bool,
        ) -> Option<Retained<NSToolbarItem>> {
            let id = id.to_string();
            ITEMS.with(|m| m.borrow().get(&id).cloned())
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_ids(&self, _tb: &NSToolbar) -> Retained<NSArray<NSString>> {
            toolbar_ids()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_ids(&self, _tb: &NSToolbar) -> Retained<NSArray<NSString>> {
            toolbar_ids()
        }
    }

    unsafe impl NSTableViewDataSource for Delegate {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, tv: &NSTableView) -> NSInteger {
            let tag = tv.tag();
            ST.with(|s| {
                let s = s.borrow();
                if tag == SIDE_TAG {
                    s.side.len() as NSInteger
                } else {
                    s.tables.get(&tag).map(|d| d.rows.len()).unwrap_or(0) as NSInteger
                }
            })
        }
    }

    unsafe impl NSTableViewDelegate for Delegate {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view_for(
            &self,
            tv: &NSTableView,
            column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<NSView>> {
            if tv.tag() == SIDE_TAG {
                side_cell(self.mtm(), column, row)
            } else {
                table_cell(self.mtm(), tv, column, row)
            }
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, n: &NSNotification) {
            let Some(tv) = n.object().and_then(|o| o.downcast::<NSTableView>().ok()) else {
                return;
            };
            let row = tv.selectedRow();
            if row < 0 {
                return;
            }
            if tv.tag() == SIDE_TAG {
                push("nav", Ev::Select(row as usize));
            } else {
                push_tag(tv.tag(), Ev::Select(row as usize));
            }
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Delegate> {
        let this = Delegate::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

const TB_PLACES: &str = "wx.places";
const TB_HERE: &str = "wx.here";
const TB_FAV: &str = "wx.favorite";
const TB_REFRESH: &str = "wx.refresh";
const TB_SEARCH: &str = "wx.search";

fn toolbar_ids() -> Retained<NSArray<NSString>> {
    let own = [
        ns(TB_HERE),
        ns(TB_PLACES),
        ns(TB_FAV),
        ns(TB_REFRESH),
        ns(TB_SEARCH),
    ];
    let mut v: Vec<&NSString> = unsafe {
        vec![
            NSToolbarToggleSidebarItemIdentifier,
            NSToolbarSidebarTrackingSeparatorItemIdentifier,
            NSToolbarFlexibleSpaceItemIdentifier,
        ]
    };
    v.extend(own.iter().map(|s| &**s));
    NSArray::from_slice(&v)
}

// ----------------------------------------------------------------- tables

fn row_height(d: &TableData) -> f64 {
    (d.icon as f64 + 8.0).max(24.0)
}

fn add_columns(mtm: MainThreadMarker, tv: &NSTableView, d: &TableData) {
    if d.icon > 0.0 {
        let c = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &ns("icon"));
        c.setTitle(&ns(""));
        c.setWidth(d.icon as f64 + 12.0);
        c.setResizingMask(NSTableColumnResizingOptions::NoResizing);
        tv.addTableColumn(&c);
    }
    for (i, col) in d.cols.iter().enumerate() {
        let c = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &ns(&format!("c{i}")));
        c.setTitle(&ns(&col.title));
        c.setWidth(col.width as f64);
        c.setMinWidth(24.0);
        if col.right {
            c.headerCell().setAlignment(NSTextAlignment::Right);
        }
        tv.addTableColumn(&c);
    }
}

fn clear_columns(tv: &NSTableView) {
    let cols = tv.tableColumns();
    for i in (0..cols.count()).rev() {
        tv.removeTableColumn(&cols.objectAtIndex(i));
    }
}

/// Stretch the text columns to fill the table width.
/// Width each text column needs for its header and (a sample of) its rows.
fn needed_widths(d: &TableData) -> Vec<f64> {
    thread_local! {
        static CACHE: RefCell<HashMap<(u64, usize), Vec<f64>>> = RefCell::new(HashMap::new());
    }
    let key = (d.version, d.cols.len());
    if let Some(v) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return v;
    }
    let v: Vec<f64> = d
        .cols
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut w = text_size(&c.title, TextStyle::Strong, None).width;
            for r in d.rows.iter().take(120) {
                if let Some(t) = r.cells.get(i) {
                    w = w.max(text_size(t, TextStyle::Body, None).width);
                }
            }
            w.ceil() + 12.0
        })
        .collect();
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 32 {
            c.clear();
        }
        c.insert(key, v.clone());
    });
    v
}

/// Size the text columns to their contents, sharing out spare width (or
/// shrinking evenly when the table is too narrow).
fn fit_columns(tv: &NSTableView, d: &TableData, width: f64) {
    if d.cols.is_empty() {
        return;
    }
    let icon = if d.icon > 0.0 {
        d.icon as f64 + 12.0
    } else {
        0.0
    };
    let spacing = tv.intercellSpacing().width;
    let n = d.cols.len() as f64 + if d.icon > 0.0 { 1.0 } else { 0.0 };
    let avail = width - icon - spacing * (n + 1.0) - 18.0;
    let need = needed_widths(d);
    let total_need: f64 = need.iter().sum();
    let total_hint: f64 = d.cols.iter().map(|c| c.width.max(1.0) as f64).sum();
    let widths: Vec<f64> = if avail >= total_need {
        let extra = avail - total_need;
        need.iter()
            .zip(&d.cols)
            .map(|(w, c)| w + extra * c.width.max(1.0) as f64 / total_hint)
            .collect()
    } else {
        // Too narrow: cap the widest columns first so short (numeric)
        // columns keep their full width.
        let fits = |cap: f64| need.iter().map(|w| w.min(cap)).sum::<f64>() <= avail;
        let (mut lo, mut hi) = (28.0, need.iter().cloned().fold(28.0, f64::max));
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        need.iter().map(|w| w.min(lo).max(28.0)).collect()
    };
    let cols = tv.tableColumns();
    let off = if d.icon > 0.0 { 1 } else { 0 };
    for (i, w) in widths.iter().enumerate() {
        if (i + off) < cols.count() {
            cols.objectAtIndex(i + off).setWidth(w.floor());
        }
    }
}

fn select_row(tv: &NSTableView, sel: Option<usize>) {
    match sel {
        Some(i) if (i as isize) < tv.numberOfRows() => {
            tv.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(i), false);
            tv.scrollRowToVisible(i as isize);
        }
        _ => unsafe { tv.deselectAll(None) },
    }
}

fn cell_view(mtm: MainThreadMarker, w: f64, h: f64) -> Retained<NSTableCellView> {
    NSTableCellView::initWithFrame(NSTableCellView::alloc(mtm), rect(0.0, 0.0, w, h))
}

fn table_cell(
    mtm: MainThreadMarker,
    tv: &NSTableView,
    column: Option<&NSTableColumn>,
    row: NSInteger,
) -> Option<Retained<NSView>> {
    let data = ST.with(|s| s.borrow().tables.get(&tv.tag()).cloned())?;
    let r = data.rows.get(usize::try_from(row).ok()?)?;
    let column = column?;
    let id = column.identifier().to_string();
    let h = tv.rowHeight();
    let w = column.width();
    let cell = cell_view(mtm, w, h);
    if id == "icon" {
        if let Some(icon) = &r.icon {
            let s = icon.size_pt();
            let iv = NSImageView::imageViewWithImage(&ns_image(icon), mtm);
            iv.setFrame(rect(
                ((w - s.x as f64) / 2.0).floor(),
                ((h - s.y as f64) / 2.0).floor(),
                s.x as f64,
                s.y as f64,
            ));
            iv.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewMinXMargin
                    | NSAutoresizingMaskOptions::ViewMaxXMargin
                    | NSAutoresizingMaskOptions::ViewMinYMargin
                    | NSAutoresizingMaskOptions::ViewMaxYMargin,
            );
            cell.addSubview(&iv);
        }
    } else {
        let i: usize = id.get(1..)?.parse().ok()?;
        let text = r.cells.get(i).map(String::as_str).unwrap_or("");
        let l = label(mtm, text, TextStyle::Body, false);
        l.setFrame(rect(3.0, ((h - 17.0) / 2.0).floor(), w - 6.0, 17.0));
        l.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        if data.cols.get(i).is_some_and(|c| c.right) {
            l.setAlignment(NSTextAlignment::Right);
        }
        cell.addSubview(&l);
        unsafe { cell.setTextField(Some(&l)) };
    }
    Some(Retained::into_super(cell))
}

fn side_cell(
    mtm: MainThreadMarker,
    column: Option<&NSTableColumn>,
    row: NSInteger,
) -> Option<Retained<NSView>> {
    let item = ST.with(|s| s.borrow().side.get(usize::try_from(row).ok()?).cloned())?;
    let w = column.map(|c| c.width()).unwrap_or(180.0).max(120.0);
    let h = 28.0;
    let cell = cell_view(mtm, w, h);
    let iv = NSImageView::initWithFrame(NSImageView::alloc(mtm), rect(4.0, 5.0, 20.0, 18.0));
    if let Some(img) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &ns(item.sf),
        Some(&ns(item.label)),
    ) {
        iv.setImage(Some(&img));
    }
    iv.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewMaxXMargin
            | NSAutoresizingMaskOptions::ViewMinYMargin
            | NSAutoresizingMaskOptions::ViewMaxYMargin,
    );
    let tf = NSTextField::labelWithString(&ns(item.label), mtm);
    tf.setFrame(rect(30.0, 5.0, w - 30.0 - 36.0, 18.0));
    tf.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable
            | NSAutoresizingMaskOptions::ViewMinYMargin
            | NSAutoresizingMaskOptions::ViewMaxYMargin,
    );
    cell.addSubview(&iv);
    cell.addSubview(&tf);
    unsafe {
        cell.setImageView(Some(&iv));
        cell.setTextField(Some(&tf));
    }
    if let Some(b) = &item.badge {
        let bl = NSTextField::labelWithString(&ns(b), mtm);
        bl.setFont(Some(&font(TextStyle::Caption)));
        bl.setTextColor(Some(&NSColor::secondaryLabelColor()));
        bl.setAlignment(NSTextAlignment::Right);
        bl.setFrame(rect(w - 34.0, 6.0, 28.0, 16.0));
        bl.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        cell.addSubview(&bl);
    }
    Some(Retained::into_super(cell))
}

// --------------------------------------------------------------- controls

enum W {
    Label(Retained<NSTextField>),
    Button(Retained<NSButton>),
    Popup(Retained<NSPopUpButton>),
    Field(Retained<NSTextField>),
    Slider(Retained<NSSlider>),
    Level(Retained<NSProgressIndicator>),
    Img(Retained<NSImageView>),
    Canvas(Retained<CanvasView>),
    Table(Retained<NSScrollView>, Retained<NSTableView>),
    Panel(Retained<NSBox>),
}

#[derive(Clone)]
struct H {
    w: Rc<W>,
    tag: isize,
}

impl H {
    fn view(&self) -> &NSView {
        match &*self.w {
            W::Label(v) | W::Field(v) => v,
            W::Button(v) => v,
            W::Popup(v) => v,
            W::Slider(v) => v,
            W::Level(v) => v,
            W::Img(v) => v,
            W::Canvas(v) => v,
            W::Table(v, _) => v,
            W::Panel(v) => v,
        }
    }
}

struct Ops<'a> {
    mtm: MainThreadMarker,
    parent: &'a NSView,
    del: &'a Delegate,
    dark: bool,
}

impl Ops<'_> {
    fn target(&self, c: &NSControl, action: Sel) {
        unsafe {
            c.setTarget(Some(any(self.del)));
            c.setAction(Some(action));
        }
    }

    fn style_label(l: &NSTextField, style: TextStyle, c: Option<Color32>, center: bool) {
        l.setFont(Some(&font(style)));
        l.setTextColor(Some(&text_color(style, c)));
        l.setAlignment(if center {
            NSTextAlignment::Center
        } else {
            NSTextAlignment::Left
        });
    }

    fn style_button(b: &NSButton, kind: BtnKind, enabled: bool) {
        match kind {
            BtnKind::Primary => {
                b.setBezelColor(Some(&NSColor::controlAccentColor()));
            }
            BtnKind::Link => {
                b.setBordered(false);
                b.setContentTintColor(Some(&NSColor::linkColor()));
            }
            BtnKind::Normal => {}
        }
        b.setEnabled(enabled);
    }

    fn popup_items(p: &NSPopUpButton, items: &[String], sel: usize) {
        p.removeAllItems();
        for it in items {
            p.addItemWithTitle(&ns(it));
        }
        if sel < items.len() {
            p.selectItemAtIndex(sel as isize);
        }
    }
}

impl Controls for Ops<'_> {
    type Handle = H;

    fn create(&mut self, key: &str, leaf: &Leaf) -> H {
        let mtm = self.mtm;
        let tag = new_tag(key);
        let w = match leaf {
            Leaf::Text {
                text,
                style,
                wrap,
                color,
                center,
            } => {
                let l = label(mtm, text, *style, *wrap);
                Self::style_label(&l, *style, *color, *center);
                W::Label(l)
            }
            Leaf::Button {
                label,
                kind,
                enabled,
            } => {
                let b = unsafe {
                    NSButton::buttonWithTitle_target_action(
                        &ns(label),
                        Some(any(self.del)),
                        Some(sel!(buttonClicked:)),
                        mtm,
                    )
                };
                Self::style_button(&b, *kind, *enabled);
                b.setTag(tag);
                W::Button(b)
            }
            Leaf::Check { label, on, enabled } => {
                let b = unsafe {
                    NSButton::checkboxWithTitle_target_action(
                        &ns(label),
                        Some(any(self.del)),
                        Some(sel!(checkToggled:)),
                        mtm,
                    )
                };
                b.setState(if *on {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                b.setEnabled(*enabled);
                b.setTag(tag);
                W::Button(b)
            }
            Leaf::Choice {
                items,
                sel,
                enabled,
            } => {
                let p = NSPopUpButton::initWithFrame_pullsDown(
                    NSPopUpButton::alloc(mtm),
                    rect(0.0, 0.0, 120.0, 24.0),
                    false,
                );
                Self::popup_items(&p, items, *sel);
                p.setEnabled(*enabled);
                p.setTag(tag);
                self.target(&p, sel!(popupChanged:));
                W::Popup(p)
            }
            Leaf::Entry { text, hint, search } => {
                let f: Retained<NSTextField> = if *search {
                    let s = NSSearchField::initWithFrame(
                        NSSearchField::alloc(mtm),
                        rect(0.0, 0.0, 200.0, 22.0),
                    );
                    s.setSendsWholeSearchString(true);
                    unsafe { s.setDelegate(Some(ProtocolObject::from_ref(self.del))) };
                    Retained::into_super(s)
                } else {
                    let f = NSTextField::textFieldWithString(&ns(""), mtm);
                    unsafe { f.setDelegate(Some(ProtocolObject::from_ref(self.del))) };
                    f
                };
                f.setStringValue(&ns(text));
                f.setPlaceholderString(Some(&ns(hint)));
                f.setTag(tag);
                self.target(&f, sel!(fieldSubmitted:));
                W::Field(f)
            }
            Leaf::Slider { value } => {
                let s = unsafe {
                    NSSlider::sliderWithValue_minValue_maxValue_target_action(
                        *value as f64,
                        0.0,
                        1.0,
                        Some(any(self.del)),
                        Some(sel!(sliderMoved:)),
                        mtm,
                    )
                };
                s.setContinuous(true);
                s.setTag(tag);
                W::Slider(s)
            }
            Leaf::Level { value } => {
                let p = NSProgressIndicator::initWithFrame(
                    NSProgressIndicator::alloc(mtm),
                    rect(0.0, 0.0, 100.0, 12.0),
                );
                p.setStyle(NSProgressIndicatorStyle::Bar);
                p.setIndeterminate(false);
                p.setControlSize(NSControlSize::Small);
                p.setMinValue(0.0);
                p.setMaxValue(1.0);
                p.setDoubleValue(*value as f64);
                W::Level(p)
            }
            Leaf::Image(img) => {
                let iv = NSImageView::imageViewWithImage(&ns_image(img), mtm);
                iv.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
                W::Img(iv)
            }
            Leaf::Canvas(id) => W::Canvas(CanvasView::new(mtm, key, *id)),
            Leaf::Table { data, sel } => {
                ST.with(|s| s.borrow_mut().tables.insert(tag, data.clone()));
                let tv = NSTableView::initWithFrame(
                    NSTableView::alloc(mtm),
                    rect(0.0, 0.0, 400.0, 240.0),
                );
                tv.setStyle(NSTableViewStyle::FullWidth);
                tv.setIntercellSpacing(NSSize::new(8.0, 0.0));
                tv.setUsesAlternatingRowBackgroundColors(true);
                tv.setColumnAutoresizingStyle(
                    NSTableViewColumnAutoresizingStyle::NoColumnAutoresizing,
                );
                tv.setRowHeight(row_height(data));
                tv.setTag(tag);
                add_columns(mtm, &tv, data);
                unsafe {
                    tv.setDataSource(Some(ProtocolObject::from_ref(self.del)));
                    tv.setDelegate(Some(ProtocolObject::from_ref(self.del)));
                    tv.setTarget(Some(any(self.del)));
                    tv.setDoubleAction(Some(sel!(tableActivated:)));
                }
                let sv = NSScrollView::initWithFrame(
                    NSScrollView::alloc(mtm),
                    rect(0.0, 0.0, 400.0, 240.0),
                );
                sv.setDocumentView(Some(&tv));
                sv.setHasVerticalScroller(true);
                sv.setAutohidesScrollers(true);
                sv.setBorderType(NSBorderType::BezelBorder);
                tv.reloadData();
                select_row(&tv, *sel);
                W::Table(sv, tv)
            }
            Leaf::Panel(PanelStyle::Separator) => {
                let b = NSBox::initWithFrame(NSBox::alloc(mtm), rect(0.0, 0.0, 10.0, 1.0));
                b.setBoxType(NSBoxType::Separator);
                W::Panel(b)
            }
            Leaf::Panel(style) => {
                let (fill, border) = panel_colors(*style, self.dark);
                W::Panel(styled_box(mtm, &fill, &border, 10.0))
            }
        };
        let h = H { w: Rc::new(w), tag };
        if matches!(leaf, Leaf::Panel(s) if *s != PanelStyle::Separator) {
            // Card backgrounds go underneath everything else.
            self.parent.addSubview_positioned_relativeTo(
                h.view(),
                NSWindowOrderingMode::Below,
                None,
            );
        } else {
            self.parent.addSubview(h.view());
        }
        h
    }

    fn update(&mut self, h: &H, old: &Leaf, new: &Leaf) {
        match (&*h.w, new) {
            (
                W::Label(l),
                Leaf::Text {
                    text,
                    style,
                    color,
                    center,
                    ..
                },
            ) => {
                l.setStringValue(&ns(text));
                Self::style_label(l, *style, *color, *center);
            }
            (
                W::Button(b),
                Leaf::Button {
                    label,
                    kind,
                    enabled,
                },
            ) => {
                b.setTitle(&ns(label));
                Self::style_button(b, *kind, *enabled);
            }
            (W::Button(b), Leaf::Check { label, on, enabled }) => {
                b.setTitle(&ns(label));
                b.setState(if *on {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                b.setEnabled(*enabled);
            }
            (
                W::Popup(p),
                Leaf::Choice {
                    items,
                    sel,
                    enabled,
                },
            ) => {
                let same_items = matches!(old, Leaf::Choice { items: o, .. } if o == items);
                if same_items {
                    p.selectItemAtIndex(*sel as isize);
                } else {
                    Self::popup_items(p, items, *sel);
                }
                p.setEnabled(*enabled);
            }
            (W::Field(f), Leaf::Entry { text, hint, .. }) => {
                // Never overwrite what the user is typing.
                if f.currentEditor().is_none() && f.stringValue().to_string() != *text {
                    f.setStringValue(&ns(text));
                }
                f.setPlaceholderString(Some(&ns(hint)));
            }
            (W::Slider(s), Leaf::Slider { value }) => {
                if (s.doubleValue() - *value as f64).abs() > 0.001 {
                    s.setDoubleValue(*value as f64);
                }
            }
            (W::Level(p), Leaf::Level { value }) => p.setDoubleValue(*value as f64),
            (W::Img(iv), Leaf::Image(img)) => iv.setImage(Some(&ns_image(img))),
            (W::Table(sv, tv), Leaf::Table { data, sel }) => {
                ST.with(|s| s.borrow_mut().tables.insert(h.tag, data.clone()));
                let (old_cols, old_version) = match old {
                    Leaf::Table { data: o, .. } => (Some(o.cols.clone()), o.version),
                    _ => (None, u64::MAX),
                };
                if old_cols.as_ref() != Some(&data.cols) {
                    clear_columns(tv);
                    add_columns(self.mtm, tv, data);
                    fit_columns(tv, data, sv.frame().size.width);
                }
                tv.setRowHeight(row_height(data));
                if old_version != data.version {
                    tv.reloadData();
                }
                select_row(tv, *sel);
            }
            (W::Panel(b), Leaf::Panel(style)) if *style != PanelStyle::Separator => {
                let (fill, border) = panel_colors(*style, self.dark);
                b.setFillColor(&fill);
                b.setBorderColor(&border);
            }
            _ => {}
        }
    }

    fn place(&mut self, h: &H, r: Rect) {
        let fr = ns_rect(r);
        match &*h.w {
            W::Label(l) if l.alignment() == NSTextAlignment::Center => {
                // Centred text may use a little more room than measured
                // without truncating; the label is transparent.
                l.setFrame(rect(
                    fr.origin.x - 6.0,
                    fr.origin.y,
                    fr.size.width + 12.0,
                    fr.size.height,
                ));
                l.setPreferredMaxLayoutWidth(fr.size.width);
                return;
            }
            _ => h.view().setFrame(fr),
        }
        match &*h.w {
            W::Label(l) => l.setPreferredMaxLayoutWidth(fr.size.width),
            W::Table(_, tv) => {
                let data = ST.with(|s| s.borrow().tables.get(&h.tag).cloned());
                if let Some(d) = data {
                    fit_columns(tv, &d, fr.size.width);
                }
            }
            W::Canvas(c) => c.ivars().stale.set(true),
            _ => {}
        }
    }

    fn set_tip(&mut self, h: &H, tip: Option<&str>) {
        let t = tip.map(ns);
        h.view().setToolTip(t.as_deref());
    }

    fn destroy(&mut self, h: H) {
        h.view().removeFromSuperview();
        ST.with(|s| {
            let mut s = s.borrow_mut();
            s.tags.remove(&h.tag);
            s.tables.remove(&h.tag);
        });
    }
}

// ------------------------------------------------------------ measuring

struct Meter {
    button: Retained<NSButton>,
    link: Retained<NSButton>,
    check: Retained<NSButton>,
    popup: Retained<NSPopUpButton>,
}

impl Meter {
    fn new(mtm: MainThreadMarker) -> Meter {
        let link = unsafe { NSButton::buttonWithTitle_target_action(&ns(""), None, None, mtm) };
        link.setBordered(false);
        Meter {
            button: unsafe { NSButton::buttonWithTitle_target_action(&ns(""), None, None, mtm) },
            link,
            check: unsafe { NSButton::checkboxWithTitle_target_action(&ns(""), None, None, mtm) },
            popup: NSPopUpButton::initWithFrame_pullsDown(
                NSPopUpButton::alloc(mtm),
                rect(0.0, 0.0, 100.0, 24.0),
                false,
            ),
        }
    }

    fn cell_size(c: &NSControl) -> NSSize {
        c.cell()
            .map(|c| c.cellSize())
            .unwrap_or(NSSize::new(80.0, 22.0))
    }
}

impl Metrics for Meter {
    fn measure(&mut self, leaf: &Leaf, max_w: f32) -> Vec2 {
        match leaf {
            Leaf::Text {
                text, style, wrap, ..
            } => {
                let one = text_size(text, *style, None);
                let natural = one.width.ceil() + LABEL_PAD + 1.0;
                let w = natural.min(max_w.max(1.0) as f64);
                let h = if *wrap && natural > w {
                    text_size(text, *style, Some(w - LABEL_PAD - 1.0)).height
                } else {
                    one.height
                };
                Vec2::new(w as f32, h.ceil() as f32 + 1.0)
            }
            Leaf::Button { label, kind, .. } => {
                if *kind == BtnKind::Link {
                    self.link.setTitle(&ns(label));
                    let s = Self::cell_size(&self.link);
                    Vec2::new(s.width as f32 + 4.0, (s.height as f32).max(20.0))
                } else {
                    self.button.setTitle(&ns(label));
                    let s = Self::cell_size(&self.button);
                    Vec2::new(
                        (s.width as f32 + 8.0).max(64.0),
                        (s.height as f32).max(22.0),
                    )
                }
            }
            Leaf::Check { label, .. } => {
                self.check.setTitle(&ns(label));
                let s = Self::cell_size(&self.check);
                Vec2::new(s.width as f32 + 4.0, (s.height as f32).max(20.0))
            }
            Leaf::Choice { items, sel, .. } => {
                Ops::popup_items(&self.popup, items, *sel);
                let mut w: f32 = 60.0;
                let mut h: f32 = 22.0;
                for i in 0..items.len() {
                    self.popup.selectItemAtIndex(i as isize);
                    let s = Self::cell_size(&self.popup);
                    w = w.max(s.width as f32);
                    h = h.max(s.height as f32);
                }
                Vec2::new(w + 6.0, h)
            }
            Leaf::Entry { .. } => Vec2::new(220.0, 22.0),
            Leaf::Slider { .. } => Vec2::new(160.0, 22.0),
            Leaf::Level { .. } => Vec2::new(120.0, 12.0),
            Leaf::Image(img) => img.size_pt(),
            Leaf::Canvas(_) => Vec2::new(200.0, 120.0),
            Leaf::Table { .. } => Vec2::new(400.0, 240.0),
            Leaf::Panel(PanelStyle::Separator) => Vec2::new(max_w, 1.0),
            Leaf::Panel(_) => Vec2::ZERO,
        }
    }
}

// --------------------------------------------------------------- windows

struct SettingsWin {
    window: Retained<NSWindow>,
    scroll: Retained<NSScrollView>,
    doc: Retained<Flip>,
    rec: Reconciler<H>,
    size: (f64, f64),
}

struct Toast {
    view: Retained<Flip>,
    icon: Retained<NSImageView>,
    title: Retained<NSTextField>,
    body: Retained<NSTextField>,
    note: Option<Note>,
    until: Option<Instant>,
}

struct Gui {
    mtm: MainThreadMarker,
    del: Retained<Delegate>,
    shell: Shell,
    window: Retained<NSWindow>,
    side_view: Retained<Flip>,
    side_scroll: Retained<NSScrollView>,
    side_table: Retained<NSTableView>,
    festive: Retained<Flip>,
    festive_icon: Retained<NSImageView>,
    festive_label: Retained<NSTextField>,
    content: Retained<Flip>,
    info: Retained<NSBox>,
    info_label: Retained<NSTextField>,
    scroll: Retained<NSScrollView>,
    page_view: Retained<Flip>,
    search: Retained<NSSearchField>,
    search_item: Retained<NSSearchToolbarItem>,
    fav: Retained<NSToolbarItem>,
    refresh: Retained<NSToolbarItem>,
    places: Retained<NSMenuToolbarItem>,
    toast: Toast,
    rec: Reconciler<H>,
    meter: Meter,
    settings: Option<SettingsWin>,
    size: (f64, f64),
    page: Option<Page>,
    dirty: bool,
    ticks: u64,
    side_sig: Vec<(Page, Option<String>)>,
    places_sig: Option<Vec<String>>,
    festive_on: bool,
    status: Option<(String, bool)>,
}

impl Gui {
    fn look(&self) -> Look {
        let app = NSApplication::sharedApplication(self.mtm);
        let names =
            unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
        let dark = app
            .effectiveAppearance()
            .bestMatchFromAppearancesWithNames(&names)
            .is_some_and(|n| n.isEqualToString(unsafe { NSAppearanceNameDarkAqua }));
        let accent = color32(&NSColor::controlAccentColor()).unwrap_or(if dark {
            Color32::from_rgb(0x0A, 0x84, 0xFF)
        } else {
            Color32::from_rgb(0x00, 0x7A, 0xFF)
        });
        let reduce_motion = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        Look {
            dark,
            accent,
            reduce_motion,
        }
    }

    fn scale(&self) -> f32 {
        (self.window.backingScaleFactor() as f32).max(1.0)
    }

    fn apply_appearance(&self) {
        let app = NSApplication::sharedApplication(self.mtm);
        let ap = match self.shell.core.settings.appearance {
            Appearance::Auto => None,
            Appearance::Light => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }),
            Appearance::Dark => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }),
        };
        app.setAppearance(ap.as_deref());
    }

    /// Position the fixed parts of the window (status bar, page, pop-up,
    /// sidebar footer).
    fn layout_chrome(&mut self) {
        let b = self.content.bounds().size;
        let top = self.content.safeAreaInsets().top;
        let mut y = top;
        let info_on = self.status.is_some();
        self.info.setHidden(!info_on);
        self.info_label.setHidden(!info_on);
        if info_on {
            self.info.setFrame(rect(-1.0, y, b.width + 2.0, INFO_H));
            self.info_label
                .setFrame(rect(16.0, y + (INFO_H - 17.0) / 2.0, b.width - 32.0, 17.0));
            y += INFO_H;
        }
        self.scroll.setFrame(rect(0.0, y, b.width, b.height - y));
        self.toast
            .view
            .setFrame(rect(b.width - TOAST_W - 16.0, y + 12.0, TOAST_W, TOAST_H));

        let sb = self.side_view.bounds().size;
        let stop = self.side_view.safeAreaInsets().top;
        let foot = if self.festive_on { FESTIVE_H } else { 0.0 };
        self.side_scroll
            .setFrame(rect(0.0, stop, sb.width, sb.height - stop - foot));
        self.side_table.sizeLastColumnToFit();
        self.festive.setHidden(!self.festive_on);
        self.festive
            .setFrame(rect(0.0, sb.height - FESTIVE_H, sb.width, FESTIVE_H));
    }

    fn chrome(&mut self) {
        let tb = self.shell.toolbar();
        self.window.setTitle(&ns(&tb.title));
        self.window.setSubtitle(&ns(&tb.subtitle));
        if self.search.currentEditor().is_none()
            && self.search.stringValue().to_string() != tb.search
        {
            self.search.setStringValue(&ns(&tb.search));
        }
        let fav_on = tb.favorite == Some(true);
        self.fav
            .setImage(symbol(if fav_on { "star.fill" } else { "star" }).as_deref());
        self.fav.setEnabled(tb.favorite.is_some());
        self.fav.setToolTip(Some(&ns(if fav_on {
            "Remove from favorites"
        } else {
            "Save as a favorite"
        })));
        self.refresh.setToolTip(Some(&ns(if tb.loading {
            "Loading…"
        } else {
            "Refresh (⌘R)"
        })));
        if self.places_sig.as_ref() != Some(&tb.places) {
            self.places_menu(&tb.places);
            self.places_sig = Some(tb.places.clone());
        }

        // Sidebar
        let items = self.shell.sidebar();
        let sig: Vec<(Page, Option<String>)> =
            items.iter().map(|i| (i.page, i.badge.clone())).collect();
        set_updating(true);
        if sig != self.side_sig {
            ST.with(|s| {
                s.borrow_mut().side = items
                    .iter()
                    .map(|i| SideRow {
                        sf: i.page.symbol().sf,
                        label: i.label,
                        badge: i.badge.clone(),
                    })
                    .collect();
            });
            self.side_table.reloadData();
            self.side_sig = sig;
        }
        let sel = items.iter().position(|i| i.page == self.shell.page);
        if let Some(i) = sel {
            if self.side_table.selectedRow() != i as isize {
                self.side_table.selectRowIndexes_byExtendingSelection(
                    &NSIndexSet::indexSetWithIndex(i),
                    false,
                );
            }
        }
        set_updating(false);

        // Holiday footer
        match self.shell.festive() {
            Some(f) => {
                self.festive_icon.setImage(Some(&ns_image(&f.icon)));
                self.festive_label.setStringValue(&ns(f.greeting));
                let tint = if self.shell.look.dark {
                    // Lighter in dark mode so the greeting stays readable.
                    let l = |v: u8| v + ((255 - v) as f32 * 0.4) as u8;
                    Color32::from_rgb(l(f.tint.r()), l(f.tint.g()), l(f.tint.b()))
                } else {
                    f.tint
                };
                self.festive_label.setTextColor(Some(&color(tint)));
                self.festive_on = true;
            }
            None => self.festive_on = false,
        }

        // Status bar
        let status = self.shell.status();
        if status != self.status {
            if let Some((msg, err)) = &status {
                self.info_label.setStringValue(&ns(msg));
                let c = if *err {
                    NSColor::systemRedColor()
                } else {
                    NSColor::controlAccentColor()
                };
                self.info.setFillColor(&c.colorWithAlphaComponent(0.14));
                self.info.setBorderColor(&c.colorWithAlphaComponent(0.3));
            }
            self.status = status;
        }
        self.layout_chrome();
    }

    fn places_menu(&self, places: &[String]) {
        let mtm = self.mtm;
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns("Places"));
        if places.is_empty() {
            menu.addItem(&menu_item(mtm, "No saved places", None, "", None));
        }
        for (i, p) in places.iter().enumerate() {
            let it = menu_item(mtm, p, Some(sel!(placeChosen:)), "", Some(&self.del));
            it.setTag(i as isize);
            menu.addItem(&it);
        }
        self.places.setMenu(&menu);
    }

    fn page_size(&self) -> (f64, f64) {
        let s = self.scroll.contentSize();
        (s.width, s.height)
    }

    fn rebuild(&mut self) {
        self.layout_chrome();
        let (w, h) = self.page_size();
        if w < 50.0 || h < 50.0 {
            self.dirty = true;
            return;
        }
        self.dirty = false;
        self.size = (w, h);
        if self.shell.page == Page::Settings {
            self.shell.page = Page::Overview;
        }
        self.shell.width = w as f32;
        self.shell.scale = self.scale();
        let page = self.shell.page;
        let node = self.shell.build();
        let (placed, ch) = layout_page(&mut self.meter, &node, w as f32, h as f32, page.scrolls());
        set_updating(true);
        let mut ops = Ops {
            mtm: self.mtm,
            parent: &self.page_view,
            del: &self.del,
            dark: self.shell.look.dark,
        };
        if self.page != Some(page) {
            self.rec.clear(&mut ops);
        }
        self.rec.sync(&mut ops, &placed);
        set_updating(false);
        drop(placed);
        drop(node);
        self.page_view
            .setFrameSize(NSSize::new(w, (ch as f64).max(h)));
        self.scroll.setHasVerticalScroller(page.scrolls());
        if self.page != Some(page) {
            self.page_view.scrollPoint(NSPoint::new(0.0, 0.0));
            self.page = Some(page);
        }
        self.paint_canvases(true);
        if self.settings.is_some() {
            self.rebuild_settings();
        }
    }

    fn open_settings(&mut self) {
        if let Some(s) = &self.settings {
            s.window.makeKeyAndOrderFront(None);
            return;
        }
        let mtm = self.mtm;
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(0.0, 0.0, 640.0, 720.0),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&ns("Settings"));
        window.setContentMinSize(NSSize::new(480.0, 360.0));
        window.setTabbingMode(NSWindowTabbingMode::Disallowed);
        window.setDelegate(Some(ProtocolObject::from_ref(&*self.del)));
        let scroll =
            NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, 0.0, 640.0, 720.0));
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        let doc = Flip::new(mtm, rect(0.0, 0.0, 640.0, 720.0));
        scroll.setDocumentView(Some(&doc));
        window.setContentView(Some(&scroll));
        window.center();
        window.setFrameAutosaveName(&ns("WeatherSettings"));
        ST.with(|s| s.borrow_mut().settings_window = Retained::as_ptr(&window) as usize);
        self.settings = Some(SettingsWin {
            window: window.clone(),
            scroll,
            doc,
            rec: Reconciler::default(),
            size: (0.0, 0.0),
        });
        self.rebuild_settings();
        window.makeKeyAndOrderFront(None);
    }

    fn close_settings(&mut self) {
        if let Some(mut s) = self.settings.take() {
            set_updating(true);
            let mut ops = Ops {
                mtm: self.mtm,
                parent: &s.doc,
                del: &self.del,
                dark: self.shell.look.dark,
            };
            s.rec.clear(&mut ops);
            set_updating(false);
            ST.with(|st| st.borrow_mut().settings_window = 0);
        }
    }

    fn rebuild_settings(&mut self) {
        let Some(s) = self.settings.as_mut() else {
            return;
        };
        let size = s.scroll.contentSize();
        let (w, h) = (size.width, size.height);
        if w < 50.0 || h < 50.0 {
            return;
        }
        s.size = (w, h);
        let main_w = self.shell.width;
        self.shell.width = w as f32 - 40.0;
        let root = col(18.0, self.shell.settings_page()).pad(20.0);
        self.shell.width = main_w;
        let (placed, ch) = layout_page(&mut self.meter, &root, w as f32, h as f32, true);
        set_updating(true);
        let mut ops = Ops {
            mtm: self.mtm,
            parent: &s.doc,
            del: &self.del,
            dark: self.shell.look.dark,
        };
        s.rec.sync(&mut ops, &placed);
        set_updating(false);
        s.doc.setFrameSize(NSSize::new(w, (ch as f64).max(h)));
    }

    fn paint_canvases(&mut self, all: bool) {
        let mut todo: Vec<(Retained<CanvasView>, Vec2)> = Vec::new();
        for (_, h) in self.rec.keys() {
            if let W::Canvas(c) = &*h.w {
                let fr = c.frame().size;
                let s = Vec2::new(fr.width as f32, fr.height as f32);
                if s.x < 2.0 || s.y < 2.0 {
                    continue;
                }
                let id = c.ivars().id;
                let anim_ok = id != CanvasId::Scene || self.ticks % 2 == 0;
                if c.ivars().stale.get() || all || (anim_ok && self.shell.canvas_wants_frame(id)) {
                    c.ivars().stale.set(false);
                    todo.push((c.clone(), s));
                }
            }
        }
        for (c, s) in todo {
            let id = c.ivars().id;
            let (img, fx) = self.shell.canvas_frame(id, s);
            c.set_image(make_image(&img));
            if id != CanvasId::HourlyChart {
                use eframe::egui::CursorIcon as C;
                c.ivars().cursor.set(match self.shell.canvas_cursor(id) {
                    C::Grab => 1,
                    C::Grabbing => 2,
                    C::PointingHand => 3,
                    _ => 0,
                });
            }
            self.effects(fx);
        }
    }

    fn report_windows(&self) {
        let mut wins = vec![("main", self.window.clone())];
        if let Some(s) = &self.settings {
            wins.push(("settings", s.window.clone()));
        }
        for (name, w) in wins {
            let Some(screen) = w.screen() else { continue };
            let sh = screen.frame().size.height;
            let f = w.frame();
            super::report_window(
                name,
                f.origin.x,
                sh - f.origin.y - f.size.height,
                f.size.width,
                f.size.height,
            );
        }
    }

    fn focus_search(&self) {
        self.search_item.beginSearchInteraction();
        self.window.makeFirstResponder(Some(&self.search));
    }

    fn show_toast(&mut self, note: Note) {
        let t = &mut self.toast;
        t.title.setStringValue(&ns(&note.title));
        t.body.setStringValue(&ns(&note.body));
        let (sym, tint) = if note.severe {
            (
                "exclamationmark.triangle.fill",
                NSColor::systemOrangeColor(),
            )
        } else if note.event.is_some() {
            ("globe.americas.fill", NSColor::controlAccentColor())
        } else {
            ("cloud.sun.rain.fill", NSColor::controlAccentColor())
        };
        t.icon.setImage(symbol(sym).as_deref());
        t.icon.setContentTintColor(Some(&tint));
        t.until = if note.severe {
            None
        } else {
            Some(Instant::now() + Duration::from_secs(7))
        };
        t.note = Some(note);
        t.view.setHidden(false);
    }

    fn hide_toast(&mut self) {
        self.toast.view.setHidden(true);
        self.toast.note = None;
        self.toast.until = None;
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
                    if std::env::var_os("WEATHER_DEBUG").is_some() {
                        eprintln!("notify os={os} popup={popup}: {} {}", note.title, note.body);
                    }
                    if os {
                        if let Err(e) = notify::send_native(&note.title, &note.body, note.severe) {
                            self.show_toast(Note {
                                title: "Notifications unavailable".into(),
                                body: e,
                                severe: false,
                                is_alert: false,
                                event: None,
                                update: false,
                            });
                        }
                    }
                    if popup {
                        self.show_toast(note);
                    }
                    if sound {
                        NSBeep();
                    }
                }
                Effect::OpenUrl(url) => {
                    if let Some(u) = NSURL::URLWithString(&ns(&url)) {
                        NSWorkspace::sharedWorkspace().openURL(&u);
                    }
                }
                Effect::Relaunch => app_core::relaunch(),
                Effect::Restart(path) => app_core::restart(&path),
                Effect::SettingsWindow => self.open_settings(),
                Effect::FocusSearch => self.focus_search(),
            }
        }
    }

    fn process(&mut self) {
        let q = ST.with(|s| {
            let mut s = s.borrow_mut();
            s.posted = false;
            std::mem::take(&mut s.queue)
        });
        for (k, ev) in q {
            match k.as_str() {
                "@settings" => self.open_settings(),
                "@settings-closed" => self.close_settings(),
                "@find" => self.focus_search(),
                "@toast-close" => self.hide_toast(),
                "@toast-show" => {
                    if let Some(n) = self.toast.note.clone() {
                        if self.shell.open_note(&n) {
                            self.open_settings();
                        }
                        self.hide_toast();
                        self.dirty = true;
                        self.chrome();
                        self.window.makeKeyAndOrderFront(None);
                    }
                }
                "page:Settings" => self.open_settings(),
                _ => {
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
            }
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
            let scale = self.scale();
            let restyle = self.shell.set_look(look);
            if restyle || (scale - self.shell.scale).abs() > 0.01 {
                IMAGES.with(|m| m.borrow_mut().clear());
                // Recreate controls so card colours and icons follow the look.
                self.page = None;
                if let Some(s) = self.settings.as_mut() {
                    set_updating(true);
                    let mut ops = Ops {
                        mtm: self.mtm,
                        parent: &s.doc,
                        del: &self.del,
                        dark: look.dark,
                    };
                    s.rec.clear(&mut ops);
                    set_updating(false);
                }
                self.dirty = true;
                self.side_sig.clear();
                self.chrome();
            }
            if self.ticks % 20 == 0 {
                self.report_windows();
            }
            if let Some(until) = self.toast.until {
                if Instant::now() >= until {
                    self.hide_toast();
                }
            }
        }
        let size = self.page_size();
        if size != self.size {
            self.dirty = true;
        }
        if self.dirty {
            self.rebuild();
        } else {
            self.paint_canvases(false);
            let resized = self.settings.as_ref().is_some_and(|s| {
                let c = s.scroll.contentSize();
                (c.width, c.height) != s.size
            });
            if resized {
                self.rebuild_settings();
            }
        }
    }
}

// --------------------------------------------------------------- building

fn menu_item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<Sel>,
    key: &str,
    target: Option<&Delegate>,
) -> Retained<NSMenuItem> {
    let it = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &ns(title),
            action,
            &ns(key),
        )
    };
    if let Some(t) = target {
        unsafe { it.setTarget(Some(any(t))) };
    }
    it
}

fn submenu(
    mtm: MainThreadMarker,
    bar: &NSMenu,
    title: &str,
    items: Vec<Retained<NSMenuItem>>,
) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns(title));
    for it in &items {
        menu.addItem(it);
    }
    let holder = menu_item(mtm, title, None, "", None);
    holder.setSubmenu(Some(&menu));
    bar.addItem(&holder);
    menu
}

fn build_menu(mtm: MainThreadMarker, del: &Delegate) {
    let app = NSApplication::sharedApplication(mtm);
    let bar = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns(""));
    let sep = || NSMenuItem::separatorItem(mtm);
    let with_mods = |it: Retained<NSMenuItem>, m: NSEventModifierFlags| {
        it.setKeyEquivalentModifierMask(m);
        it
    };

    // Application menu
    let services = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns("Services"));
    let services_item = menu_item(mtm, "Services", None, "", None);
    services_item.setSubmenu(Some(&services));
    submenu(
        mtm,
        &bar,
        "Weather",
        vec![
            menu_item(
                mtm,
                "About Weather",
                Some(sel!(orderFrontStandardAboutPanel:)),
                "",
                None,
            ),
            sep(),
            menu_item(mtm, "Settings…", Some(sel!(openSettings:)), ",", Some(del)),
            sep(),
            services_item,
            sep(),
            menu_item(mtm, "Hide Weather", Some(sel!(hide:)), "h", None),
            with_mods(
                menu_item(
                    mtm,
                    "Hide Others",
                    Some(sel!(hideOtherApplications:)),
                    "h",
                    None,
                ),
                NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            ),
            menu_item(
                mtm,
                "Show All",
                Some(sel!(unhideAllApplications:)),
                "",
                None,
            ),
            sep(),
            menu_item(mtm, "Quit Weather", Some(sel!(terminate:)), "q", None),
        ],
    );
    app.setServicesMenu(Some(&services));

    // Edit menu (text field shortcuts need it)
    submenu(
        mtm,
        &bar,
        "Edit",
        vec![
            menu_item(mtm, "Undo", Some(sel!(undo:)), "z", None),
            with_mods(
                menu_item(mtm, "Redo", Some(sel!(redo:)), "z", None),
                NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            ),
            sep(),
            menu_item(mtm, "Cut", Some(sel!(cut:)), "x", None),
            menu_item(mtm, "Copy", Some(sel!(copy:)), "c", None),
            menu_item(mtm, "Paste", Some(sel!(paste:)), "v", None),
            menu_item(mtm, "Select All", Some(sel!(selectAll:)), "a", None),
            sep(),
            menu_item(mtm, "Find Place…", Some(sel!(findPlace:)), "f", Some(del)),
        ],
    );

    // View menu
    let mut view_items = vec![
        menu_item(mtm, "Refresh", Some(sel!(refreshClicked:)), "r", Some(del)),
        menu_item(
            mtm,
            "My Location",
            Some(sel!(locateClicked:)),
            "l",
            Some(del),
        ),
        sep(),
    ];
    for (i, p) in Page::ALL.iter().enumerate() {
        if *p == Page::Settings {
            continue;
        }
        let it = menu_item(
            mtm,
            p.label(),
            Some(sel!(showPage:)),
            &(i + 1).to_string(),
            Some(del),
        );
        it.setTag(i as isize);
        view_items.push(it);
    }
    view_items.push(sep());
    view_items.push(with_mods(
        menu_item(mtm, "Show Sidebar", Some(sel!(toggleSidebar:)), "s", None),
        NSEventModifierFlags::Command | NSEventModifierFlags::Control,
    ));
    view_items.push(with_mods(
        menu_item(
            mtm,
            "Enter Full Screen",
            Some(sel!(toggleFullScreen:)),
            "f",
            None,
        ),
        NSEventModifierFlags::Command | NSEventModifierFlags::Control,
    ));
    submenu(mtm, &bar, "View", view_items);

    // Window menu
    let window_menu = submenu(
        mtm,
        &bar,
        "Window",
        vec![
            menu_item(mtm, "Minimize", Some(sel!(performMiniaturize:)), "m", None),
            menu_item(mtm, "Zoom", Some(sel!(performZoom:)), "", None),
            menu_item(mtm, "Close", Some(sel!(performClose:)), "w", None),
            sep(),
            menu_item(
                mtm,
                "Bring All to Front",
                Some(sel!(arrangeInFront:)),
                "",
                None,
            ),
        ],
    );
    app.setMainMenu(Some(&bar));
    app.setWindowsMenu(Some(&window_menu));
}

fn toolbar_item(
    mtm: MainThreadMarker,
    id: &str,
    label: &str,
    sym: &str,
    action: Sel,
    del: &Delegate,
) -> Retained<NSToolbarItem> {
    let it = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), &ns(id));
    it.setLabel(&ns(label));
    it.setToolTip(Some(&ns(label)));
    it.setImage(symbol(sym).as_deref());
    it.setBordered(true);
    unsafe {
        it.setTarget(Some(any(del)));
        it.setAction(Some(action));
    }
    it
}

pub fn run(initial: Option<String>) -> Result<i32, String> {
    let mtm = MainThreadMarker::new().ok_or("The System look must start on the main thread.")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let del = Delegate::new(mtm);
    DEL.with(|d| {
        let _ = d.set(del.clone());
    });
    build_menu(mtm, &del);

    // ---- toolbar items
    let search_item = NSSearchToolbarItem::initWithItemIdentifier(
        NSSearchToolbarItem::alloc(mtm),
        &ns(TB_SEARCH),
    );
    let search = search_item.searchField();
    search.setPlaceholderString(Some(&ns("City, ZIP code or lat,lon")));
    search.setSendsWholeSearchString(true);
    search.setTag(SEARCH_TAG);
    unsafe {
        search.setDelegate(Some(ProtocolObject::from_ref(&*del)));
        search.setTarget(Some(any(&del)));
        search.setAction(Some(sel!(fieldSubmitted:)));
    }
    search_item.setPreferredWidthForSearchField(240.0);
    let here = toolbar_item(
        mtm,
        TB_HERE,
        "My Location",
        "location",
        sel!(locateClicked:),
        &del,
    );
    here.setToolTip(Some(&ns("My location (⌘L)")));
    let fav = toolbar_item(mtm, TB_FAV, "Favorite", "star", sel!(favClicked:), &del);
    let refresh = toolbar_item(
        mtm,
        TB_REFRESH,
        "Refresh",
        "arrow.clockwise",
        sel!(refreshClicked:),
        &del,
    );
    let places =
        NSMenuToolbarItem::initWithItemIdentifier(NSMenuToolbarItem::alloc(mtm), &ns(TB_PLACES));
    places.setLabel(&ns("Places"));
    places.setToolTip(Some(&ns("Favorite places")));
    places.setImage(symbol("list.bullet").as_deref());
    places.setShowsIndicator(true);
    ITEMS.with(|m| {
        let mut m = m.borrow_mut();
        m.insert(TB_SEARCH.into(), Retained::into_super(search_item.clone()));
        m.insert(TB_HERE.into(), here);
        m.insert(TB_FAV.into(), fav.clone());
        m.insert(TB_REFRESH.into(), refresh.clone());
        m.insert(TB_PLACES.into(), Retained::into_super(places.clone()));
    });

    // ---- sidebar
    let side_view = Flip::new(mtm, rect(0.0, 0.0, 220.0, 800.0));
    let side_table =
        NSTableView::initWithFrame(NSTableView::alloc(mtm), rect(0.0, 0.0, 220.0, 600.0));
    side_table.setStyle(NSTableViewStyle::SourceList);
    side_table.setHeaderView(None);
    side_table.setTag(SIDE_TAG);
    side_table.setAllowsEmptySelection(false);
    side_table.setRowHeight(28.0);
    let side_col = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &ns("side"));
    side_col.setResizingMask(NSTableColumnResizingOptions::AutoresizingMask);
    side_table.addTableColumn(&side_col);
    side_table.setColumnAutoresizingStyle(
        NSTableViewColumnAutoresizingStyle::FirstColumnOnlyAutoresizingStyle,
    );
    unsafe {
        side_table.setDataSource(Some(ProtocolObject::from_ref(&*del)));
        side_table.setDelegate(Some(ProtocolObject::from_ref(&*del)));
    }
    let side_scroll =
        NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, 0.0, 220.0, 600.0));
    side_scroll.setDocumentView(Some(&side_table));
    side_scroll.setDrawsBackground(false);
    side_scroll.setHasVerticalScroller(true);
    side_scroll.setAutohidesScrollers(true);
    side_scroll.setAutomaticallyAdjustsContentInsets(false);
    side_view.addSubview(&side_scroll);
    let festive = Flip::new(mtm, rect(0.0, 0.0, 220.0, FESTIVE_H));
    let festive_icon =
        NSImageView::initWithFrame(NSImageView::alloc(mtm), rect(16.0, 11.0, 18.0, 18.0));
    let festive_label = label(mtm, "", TextStyle::Strong, false);
    festive_label.setFrame(rect(42.0, 11.0, 170.0, 18.0));
    festive_label.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    festive.addSubview(&festive_icon);
    festive.addSubview(&festive_label);
    festive.setHidden(true);
    side_view.addSubview(&festive);

    // ---- content
    let content = Flip::new(mtm, rect(0.0, 0.0, 960.0, 800.0));
    let scroll =
        NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, 0.0, 960.0, 800.0));
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setAutomaticallyAdjustsContentInsets(false);
    let page_view = Flip::new(mtm, rect(0.0, 0.0, 960.0, 800.0));
    scroll.setDocumentView(Some(&page_view));
    content.addSubview(&scroll);
    let info = styled_box(mtm, &NSColor::clearColor(), &NSColor::clearColor(), 0.0);
    info.setHidden(true);
    content.addSubview(&info);
    let info_label = label(mtm, "", TextStyle::Body, false);
    info_label.setHidden(true);
    content.addSubview(&info_label);

    // In-window notification pop-up, styled like a macOS notification.
    let toast_view = Flip::new(mtm, rect(0.0, 0.0, TOAST_W, TOAST_H));
    toast_view.setWantsLayer(true);
    let shadow = NSShadow::new();
    shadow.setShadowBlurRadius(14.0);
    shadow.setShadowOffset(NSSize::new(0.0, -3.0));
    shadow.setShadowColor(Some(&NSColor::blackColor().colorWithAlphaComponent(0.28)));
    toast_view.setShadow(Some(&shadow));
    let toast_bg = styled_box(
        mtm,
        &NSColor::windowBackgroundColor().colorWithAlphaComponent(0.97),
        &NSColor::separatorColor(),
        14.0,
    );
    toast_bg.setFrame(rect(0.0, 0.0, TOAST_W, TOAST_H));
    toast_view.addSubview(&toast_bg);
    let toast_icon =
        NSImageView::initWithFrame(NSImageView::alloc(mtm), rect(14.0, 16.0, 30.0, 30.0));
    toast_icon.setSymbolConfiguration(Some(
        &NSImageSymbolConfiguration::configurationWithPointSize_weight(22.0, unsafe {
            NSFontWeightRegular
        }),
    ));
    toast_view.addSubview(&toast_icon);
    let toast_title = label(mtm, "", TextStyle::Strong, false);
    toast_title.setFrame(rect(56.0, 12.0, TOAST_W - 56.0 - 40.0, 18.0));
    toast_view.addSubview(&toast_title);
    let toast_body = label(mtm, "", TextStyle::Secondary, true);
    toast_body.setMaximumNumberOfLines(2);
    toast_body.setFrame(rect(56.0, 31.0, TOAST_W - 56.0 - 14.0, 34.0));
    toast_view.addSubview(&toast_body);
    let show = unsafe {
        NSButton::buttonWithTitle_target_action(
            &ns("Show"),
            Some(any(&del)),
            Some(sel!(buttonClicked:)),
            mtm,
        )
    };
    show.setBordered(false);
    show.setContentTintColor(Some(&NSColor::controlAccentColor()));
    show.setTag(TOAST_SHOW_TAG);
    show.setFrame(rect(TOAST_W - 70.0, TOAST_H - 26.0, 60.0, 20.0));
    toast_view.addSubview(&show);
    let close = unsafe {
        NSButton::buttonWithTitle_target_action(
            &ns(""),
            Some(any(&del)),
            Some(sel!(buttonClicked:)),
            mtm,
        )
    };
    close.setBordered(false);
    close.setImage(symbol("xmark").as_deref());
    close.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    close.setTag(TOAST_CLOSE_TAG);
    close.setToolTip(Some(&ns("Close")));
    close.setFrame(rect(TOAST_W - 30.0, 10.0, 20.0, 20.0));
    toast_view.addSubview(&close);
    toast_view.setHidden(true);
    content.addSubview(&toast_view);

    // ---- split view and window
    let split = NSSplitViewController::new(mtm);
    let side_vc = NSViewController::new(mtm);
    side_vc.setView(&side_view);
    let side_item = NSSplitViewItem::sidebarWithViewController(&side_vc);
    side_item.setMinimumThickness(190.0);
    side_item.setMaximumThickness(300.0);
    side_item.setCanCollapse(true);
    let content_vc = NSViewController::new(mtm);
    content_vc.setView(&content);
    let content_item = NSSplitViewItem::splitViewItemWithViewController(&content_vc);
    split.addSplitViewItem(&side_item);
    split.addSplitViewItem(&content_item);

    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::FullSizeContentView;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect(0.0, 0.0, 1180.0, 800.0),
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&ns("Weather"));
    window.setTabbingMode(NSWindowTabbingMode::Disallowed);
    window.setContentViewController(Some(&split));
    window.setContentMinSize(NSSize::new(760.0, 560.0));
    let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &ns("WeatherToolbar"));
    toolbar.setDelegate(Some(ProtocolObject::from_ref(&*del)));
    toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
    toolbar.setAllowsUserCustomization(false);
    window.setToolbar(Some(&toolbar));
    window.setToolbarStyle(NSWindowToolbarStyle::Unified);
    window.setDelegate(Some(ProtocolObject::from_ref(&*del)));
    window.setContentSize(NSSize::new(1180.0, 800.0));
    window.center();
    window.setFrameAutosaveName(&ns("WeatherMain"));
    ST.with(|s| s.borrow_mut().main_window = Retained::as_ptr(&window) as usize);

    // ---- state
    let core = Core::new(Arc::new(|| {}));
    let mut shell = Shell::new(core, true);
    if !shell.core.cfg.extra.contains_key("gui.delivery") {
        // The System look uses OS notifications by default.
        shell.core.settings.delivery = crate::settings::Delivery::System;
    }
    let start_page = Page::from_env();
    if let Some(p) = start_page.filter(|p| *p != Page::Settings) {
        shell.page = p;
    }
    let gui = Gui {
        mtm,
        del: del.clone(),
        shell,
        window: window.clone(),
        side_view,
        side_scroll,
        side_table,
        festive,
        festive_icon,
        festive_label,
        content,
        info,
        info_label,
        scroll,
        page_view,
        search,
        search_item,
        fav,
        refresh,
        places,
        toast: Toast {
            view: toast_view,
            icon: toast_icon,
            title: toast_title,
            body: toast_body,
            note: None,
            until: None,
        },
        rec: Reconciler::default(),
        meter: Meter::new(mtm),
        settings: None,
        size: (0.0, 0.0),
        page: None,
        dirty: true,
        ticks: 0,
        side_sig: Vec::new(),
        places_sig: None,
        festive_on: false,
        status: None,
    };
    GUI.with(|g| *g.borrow_mut() = Some(gui));
    with_gui(|g| {
        g.apply_appearance();
        let look = g.look();
        g.shell.set_look(look);
        g.shell.scale = g.scale();
        g.shell.core.start(initial);
        g.chrome();
    });
    if start_page == Some(Page::Settings) {
        push("@settings", Ev::Click);
    }

    let timer = unsafe {
        NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
            0.05,
            any(&del),
            sel!(tick:),
            None,
            true,
        )
    };
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };

    window.makeKeyAndOrderFront(None);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    app.run();
    Ok(0)
}
