//! The tree canvas: draws a core `Layout` and handles pan, zoom, click-to-focus and the
//! animated slide when the focus changes. It computes no layout itself.
//!
//! Each box is drawn once into its own GSK render node and cached by its contents; the lines are
//! one node per layout, made of plain rectangles. A frame only places these cached nodes with the
//! view transform, so panning, zooming and the focus animation cost almost nothing, and the GPU
//! draws only native primitives (colour, border, texture and text nodes).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use bloodline_core::Id;
use bloodline_core::layout::{Layout, LineKind, PHOTO_SIZE, PHOTO_SPACE, PersonBox, Role};
use bloodline_core::model::Gender;
use gtk::{gdk, glib, graphene, gsk, pango};

const ANIMATION_US: f64 = 260_000.0;
const MIN_SCALE: f64 = 0.15;
const MAX_SCALE: f64 = 3.0;

struct Animation {
    /// Where each person's box started, in the new layout's coordinates.
    from: HashMap<Id, (f64, f64)>,
    start_us: Option<i64>,
    progress: f64,
}

#[derive(Default)]
pub struct State {
    layout: Layout,
    scale: f64,
    /// Screen position = world position × scale + offset.
    offset: (f64, f64),
    size: (f64, f64),
    animation: Option<Animation>,
    drag_start: (f64, f64),
    dragged: bool,
    pinch_start: f64,
    pointer: (f64, f64),
    on_select: Option<Rc<dyn Fn(Id)>>,
    /// Decoded profile photos, by media id (media files never change once stored).
    photos: HashMap<Id, gdk::Texture>,
    /// All connector lines, drawn in world coordinates; `None` when they must be rebuilt.
    lines: Option<gsk::RenderNode>,
    /// Each box drawn at the origin, by everything its drawing depends on.
    boxes: HashMap<BoxKey, gsk::RenderNode>,
}

impl State {
    fn to_world(&self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - self.offset.0) / self.scale,
            (y - self.offset.1) / self.scale,
        )
    }

    fn zoom_at(&mut self, factor: f64, (px, py): (f64, f64)) {
        let new = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        let (wx, wy) = self.to_world(px, py);
        self.scale = new;
        self.offset = (px - wx * new, py - wy * new);
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TreeCanvas {
        pub state: RefCell<State>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TreeCanvas {
        const NAME: &'static str = "BloodlineTreeCanvas";
        type Type = super::TreeCanvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for TreeCanvas {}

    impl WidgetImpl for TreeCanvas {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let mut s = self.state.borrow_mut();
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            let dark = adw::StyleManager::default().is_dark();
            let p = palette(dark);
            snapshot.append_color(&p.background, &graphene::Rect::new(0.0, 0.0, w, h));
            compose(&mut s, &widget, snapshot, dark);
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            // Keep the centre of the view fixed when the canvas changes size.
            let mut s = self.state.borrow_mut();
            let (w, h) = (f64::from(width), f64::from(height));
            s.offset.0 += (w - s.size.0) / 2.0;
            s.offset.1 += (h - s.size.1) / 2.0;
            s.size = (w, h);
        }
    }
}

glib::wrapper! {
    pub struct TreeCanvas(ObjectSubclass<imp::TreeCanvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

#[derive(Clone)]
pub struct Canvas {
    pub area: TreeCanvas,
}

fn ease(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(3)
}

impl Canvas {
    pub fn new() -> Self {
        let area: TreeCanvas = glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .property("focusable", true)
            .property("overflow", gtk::Overflow::Hidden)
            .build();
        area.update_property(&[gtk::accessible::Property::Label("Family tree")]);
        area.imp().state.borrow_mut().scale = 1.0;
        let canvas = Self { area };
        canvas.connect();
        canvas
    }

    fn state(&self) -> std::cell::RefMut<'_, State> {
        self.area.imp().state.borrow_mut()
    }

    /// Decodes any profile photos the document has that aren't cached yet.
    pub fn sync_photos(&self, document: &bloodline_core::Document) {
        let mut s = self.state();
        let mut changed = false;
        for p in document.tree.living_people().map(|(_, p)| p) {
            let Some(mid) = p.photo else { continue };
            if s.photos.contains_key(&mid) {
                continue;
            }
            let Some(bytes) = document
                .tree
                .media
                .get(&mid)
                .and_then(|m| document.media.get(&m.file))
            else {
                continue;
            };
            if let Ok(t) = gdk::Texture::from_bytes(&glib::Bytes::from(bytes)) {
                s.photos.insert(mid, t);
                changed = true;
            }
        }
        if changed {
            s.boxes.clear();
        }
    }

    pub fn on_select(&self, f: impl Fn(Id) + 'static) {
        self.state().on_select = Some(Rc::new(f));
    }

    fn connect(&self) {
        // Rebuild with the right colours when the system switches between light and dark.
        let w = self.area.downgrade();
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(area) = w.upgrade() {
                {
                    let mut s = area.imp().state.borrow_mut();
                    s.lines = None;
                    s.boxes.clear();
                }
                area.queue_draw();
            }
        });

        let drag = gtk::GestureDrag::new();
        let w = self.area.downgrade();
        drag.connect_drag_begin(move |_, _, _| {
            if let Some(area) = w.upgrade() {
                let mut s = area.imp().state.borrow_mut();
                s.drag_start = s.offset;
                s.dragged = false;
            }
        });
        let w = self.area.downgrade();
        drag.connect_drag_update(move |_, dx, dy| {
            let Some(area) = w.upgrade() else { return };
            let mut s = area.imp().state.borrow_mut();
            if dx.hypot(dy) > 4.0 {
                s.dragged = true;
            }
            if s.dragged {
                s.offset = (s.drag_start.0 + dx, s.drag_start.1 + dy);
                drop(s);
                area.queue_draw();
            }
        });
        self.area.add_controller(drag);

        let click = gtk::GestureClick::new();
        let w = self.area.downgrade();
        click.connect_released(move |_, _, x, y| {
            let Some(area) = w.upgrade() else { return };
            area.grab_focus();
            let (hit, callback) = {
                let s = area.imp().state.borrow();
                if s.dragged {
                    return;
                }
                let (wx, wy) = s.to_world(x, y);
                (s.layout.hit(wx, wy).map(|b| b.person), s.on_select.clone())
            };
            if let (Some(person), Some(cb)) = (hit, callback) {
                cb(person);
            }
        });
        self.area.add_controller(click);

        let motion = gtk::EventControllerMotion::new();
        let w = self.area.downgrade();
        motion.connect_motion(move |_, x, y| {
            if let Some(area) = w.upgrade() {
                area.imp().state.borrow_mut().pointer = (x, y);
            }
        });
        self.area.add_controller(motion);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let w = self.area.downgrade();
        scroll.connect_scroll(move |c, dx, dy| {
            let Some(area) = w.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let mut s = area.imp().state.borrow_mut();
            if c.current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK)
            {
                let pointer = s.pointer;
                s.zoom_at((-dy * 0.1).exp(), pointer);
            } else {
                let step = if c.unit() == gdk::ScrollUnit::Wheel {
                    40.0
                } else {
                    1.0
                };
                s.offset.0 -= dx * step;
                s.offset.1 -= dy * step;
            }
            drop(s);
            area.queue_draw();
            glib::Propagation::Stop
        });
        self.area.add_controller(scroll);

        let pinch = gtk::GestureZoom::new();
        let w = self.area.downgrade();
        pinch.connect_begin(move |_, _| {
            if let Some(area) = w.upgrade() {
                let mut s = area.imp().state.borrow_mut();
                s.pinch_start = s.scale;
            }
        });
        let w = self.area.downgrade();
        pinch.connect_scale_changed(move |g, factor| {
            let Some(area) = w.upgrade() else { return };
            let mut s = area.imp().state.borrow_mut();
            let centre = g.bounding_box_center().unwrap_or((0.0, 0.0));
            let want = s.pinch_start * factor;
            let current = s.scale;
            s.zoom_at(want / current, centre);
            drop(s);
            area.queue_draw();
        });
        self.area.add_controller(pinch);
    }

    /// Shows a new layout. With `keep`, the focus box lands where `keep`'s box was on screen
    /// (the clicked box stays under the pointer) and boxes slide from their old places;
    /// otherwise the focus box is centred.
    pub fn set_layout(&self, layout: Layout, focus: Id, keep: Option<Id>) {
        let mut s = self.state();
        let old = std::mem::take(&mut s.layout);
        let (width, height) = (s.size.0.max(1.0), s.size.1.max(1.0));

        let anchor = keep
            .and_then(|k| old.box_of(k))
            .map(|b| (b.x * s.scale + s.offset.0, b.y * s.scale + s.offset.1));
        let old_offset = s.offset;
        if let Some(b) = layout.box_of(focus) {
            s.offset = match anchor {
                Some((sx, sy)) => (sx - b.x * s.scale, sy - b.y * s.scale),
                None => (
                    width / 2.0 - (b.x + b.width / 2.0) * s.scale,
                    height / 2.0 - (b.y + b.height / 2.0) * s.scale,
                ),
            };
        }

        if anchor.is_some() {
            // Old world positions, expressed in the new layout's coordinates.
            let shift = (
                (old_offset.0 - s.offset.0) / s.scale,
                (old_offset.1 - s.offset.1) / s.scale,
            );
            let from = old
                .boxes
                .iter()
                .filter(|b| b.role != Role::Ghost)
                .map(|b| (b.person, (b.x + shift.0, b.y + shift.1)))
                .collect();
            s.animation = Some(Animation {
                from,
                start_us: None,
                progress: 0.0,
            });
            self.area.add_tick_callback(move |area, clock| {
                let mut s = area.imp().state.borrow_mut();
                let Some(anim) = s.animation.as_mut() else {
                    return glib::ControlFlow::Break;
                };
                let now = clock.frame_time();
                let start = *anim.start_us.get_or_insert(now);
                anim.progress = ((now - start) as f64 / ANIMATION_US).min(1.0);
                let done = anim.progress >= 1.0;
                if done {
                    s.animation = None;
                }
                drop(s);
                area.queue_draw();
                if done {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
        s.layout = layout;
        s.lines = None;
        drop(s);
        self.area.queue_draw();
    }

    /// Profiling: drags the view back and forth for `ms` milliseconds, then reports frame times.
    pub fn demo_pan(&self, ms: u64) {
        let start = std::cell::Cell::new(None::<i64>);
        let base = self.state().offset;
        self.area.add_tick_callback(move |area, clock| {
            let now = clock.frame_time();
            let t0 = *start.get().get_or_insert(now);
            start.set(Some(t0));
            let t = (now - t0) as f64 / 1000.0;
            let mut s = area.imp().state.borrow_mut();
            s.offset = (
                base.0 + 300.0 * (t / 250.0).sin(),
                base.1 + 80.0 * (t / 400.0).sin(),
            );
            drop(s);
            area.queue_draw();
            if t < ms as f64 {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
        self.record_frames(ms);
    }

    /// Profiling: records how long frames take over the next `ms` milliseconds.
    pub fn record_frames(&self, ms: u64) {
        let times = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i64>::new()));
        let t = times.clone();
        let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        self.area.add_tick_callback(move |_, clock| {
            t.borrow_mut().push(clock.frame_time());
            if std::time::Instant::now() < until {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
        glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
            let v = times.borrow();
            let gaps: Vec<f64> = v
                .windows(2)
                .map(|w| (w[1] - w[0]) as f64 / 1000.0)
                .collect();
            if !gaps.is_empty() {
                let avg = gaps.iter().sum::<f64>() / gaps.len() as f64;
                let max = gaps.iter().copied().fold(0.0, f64::max);
                let slow = gaps.iter().filter(|g| **g > 20.0).count();
                eprintln!(
                    "[profile] frames: {} in {ms} ms, avg {avg:.1} ms, worst {max:.1} ms, {slow} over 20 ms",
                    gaps.len() + 1
                );
            }
        });
    }

    /// Centres a person's box in the view.
    pub fn centre_on(&self, person: Id) {
        let mut s = self.state();
        if let Some(b) = s.layout.box_of(person).cloned() {
            s.offset = (
                s.size.0 / 2.0 - (b.x + b.width / 2.0) * s.scale,
                s.size.1 / 2.0 - (b.y + b.height / 2.0) * s.scale,
            );
        }
        drop(s);
        self.area.queue_draw();
    }

    pub fn zoom(&self, factor: f64) {
        let mut s = self.state();
        let centre = (s.size.0 / 2.0, s.size.1 / 2.0);
        s.zoom_at(factor, centre);
        drop(s);
        self.area.queue_draw();
    }

    pub fn reset_zoom(&self) {
        let scale = self.state().scale;
        self.zoom(1.0 / scale);
    }
}

// ---- Building the tree node -----------------------------------------------------------------

struct Palette {
    background: gdk::RGBA,
    text: gdk::RGBA,
    dim: gdk::RGBA,
    line: gdk::RGBA,
    border: gdk::RGBA,
    accent: gdk::RGBA,
}

fn rgb(hex: u32) -> gdk::RGBA {
    gdk::RGBA::new(
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        1.0,
    )
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            background: rgb(0x242424),
            text: rgb(0xf0f0f0),
            dim: rgb(0xb0b0b0),
            line: rgb(0x8a8a8a),
            border: rgb(0x6a6a6a),
            accent: rgb(0x78aeed),
        }
    } else {
        Palette {
            background: rgb(0xfafafa),
            text: rgb(0x1a1a1a),
            dim: rgb(0x5e5e5e),
            line: rgb(0x7a7a7a),
            border: rgb(0x9a9a9a),
            accent: rgb(0x1c71d8),
        }
    }
}

fn label_colour(s: &str) -> Option<gdk::RGBA> {
    let hex = match s {
        "pink" => 0xf6c3d5,
        "red" => 0xf2a6a6,
        "orange" => 0xf7c99b,
        "yellow" => 0xf6e7a1,
        "green" => 0xbfe3b4,
        "blue" => 0xb5d0f2,
        "purple" => 0xd3c1ec,
        "white" => 0xffffff,
        "silver" => 0xd8d8d8,
        "gold" => 0xe9d48f,
        "black" => 0x555555,
        s => u32::from_str_radix(s.strip_prefix('#')?, 16).ok()?,
    };
    Some(rgb(hex))
}

fn box_fill(b: &PersonBox, dark: bool) -> gdk::RGBA {
    if let Some(c) = label_colour(&b.colour) {
        return c;
    }
    rgb(match (b.gender, dark) {
        (Some(Gender::Female), false) => 0xfbe3ec,
        (Some(Gender::Male), false) => 0xdfeaf8,
        (Some(Gender::Other), false) => 0xeee6f6,
        (None, false) => 0xefefef,
        (Some(Gender::Female), true) => 0x4d3440,
        (Some(Gender::Male), true) => 0x2f3d50,
        (Some(Gender::Other), true) => 0x3f3552,
        (None, true) => 0x3a3a3a,
    })
}

fn with_alpha(c: &gdk::RGBA, a: f64) -> gdk::RGBA {
    gdk::RGBA::new(c.red(), c.green(), c.blue(), c.alpha() * a as f32)
}

/// Everything a box's drawing depends on: a box is redrawn only when this changes.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct BoxKey {
    person: Id,
    text: [String; 4],
    role: u8,
    colour: String,
    gender: Option<u8>,
    deceased: bool,
    photo: Option<Id>,
    show_photos: bool,
    size: (u32, u32),
    dark: bool,
}

impl BoxKey {
    fn new(b: &PersonBox, show_photos: bool, dark: bool) -> Self {
        Self {
            person: b.person,
            text: [
                b.given.clone(),
                b.surname.clone(),
                b.years.clone(),
                b.label.clone(),
            ],
            role: b.role as u8,
            colour: b.colour.clone(),
            gender: b.gender.map(|g| g as u8),
            deceased: b.deceased,
            photo: b.photo,
            show_photos,
            size: ((b.width as f32).to_bits(), (b.height as f32).to_bits()),
            dark,
        }
    }
}

/// Appends a filled axis-aligned rectangle: the cheapest thing a GPU renderer draws.
fn bar(snap: &gtk::Snapshot, x: f32, y: f32, w: f32, h: f32, colour: &gdk::RGBA) {
    snap.append_color(colour, &graphene::Rect::new(x, y, w, h));
}

/// All connector lines as one node. Orthogonal segments become plain rectangles (dashes as
/// short ones); only the rare diagonal ghost link is a stroked path.
fn lines_node(layout: &Layout, dark: bool) -> Option<gsk::RenderNode> {
    let p = palette(dark);
    let snap = gtk::Snapshot::new();
    for line in &layout.lines {
        let (dash, width, alpha): (&[f32], f32, f64) = match line.kind {
            LineKind::Partner => (&[], 2.0, 1.0),
            LineKind::ExPartner => (&[6.0, 4.0], 2.0, 0.8),
            LineKind::Child => (&[], 1.5, 1.0),
            LineKind::ChildOther => (&[4.0, 3.0], 1.5, 1.0),
            LineKind::GhostLink => (&[2.0, 4.0], 1.0, 0.5),
        };
        let colour = with_alpha(&p.line, alpha);
        for seg in line.points.windows(2) {
            let ((x1, y1), (x2, y2)) = (
                (seg[0].0 as f32, seg[0].1 as f32),
                (seg[1].0 as f32, seg[1].1 as f32),
            );
            let horizontal = (y1 - y2).abs() < 0.01;
            let vertical = (x1 - x2).abs() < 0.01;
            if !horizontal && !vertical {
                let b = gsk::PathBuilder::new();
                b.move_to(x1, y1);
                b.line_to(x2, y2);
                let stroke = gsk::Stroke::new(width);
                stroke.set_dash(dash);
                snap.append_stroke(&b.to_path(), &stroke, &colour);
                continue;
            }
            let half = width / 2.0;
            let (start, end) = if horizontal {
                (x1.min(x2), x1.max(x2))
            } else {
                (y1.min(y2), y1.max(y2))
            };
            // Overlap the ends by half the width so corners join cleanly.
            let mut pieces = Vec::new();
            if dash.is_empty() {
                pieces.push((start - half, end + half));
            } else {
                let mut at = start;
                let mut i = 0;
                while at < end {
                    let len = dash[i % dash.len()];
                    if i % 2 == 0 {
                        pieces.push((at, (at + len).min(end)));
                    }
                    at += len;
                    i += 1;
                }
            }
            for (a, b) in pieces {
                if horizontal {
                    bar(&snap, a, y1 - half, b - a, width, &colour);
                } else {
                    bar(&snap, x1 - half, a, width, b - a, &colour);
                }
            }
        }
    }
    snap.to_node()
}

/// One person's box, drawn at the origin.
fn box_node(
    b: &PersonBox,
    widget: &TreeCanvas,
    dark: bool,
    photos: &HashMap<Id, gdk::Texture>,
    show_photos: bool,
) -> Option<gsk::RenderNode> {
    let p = palette(dark);
    let snap = gtk::Snapshot::new();
    let rect = graphene::Rect::new(0.0, 0.0, b.width as f32, b.height as f32);
    let rounded = gsk::RoundedRect::from_rect(rect, 8.0);
    snap.push_rounded_clip(&rounded);
    snap.append_color(&box_fill(b, dark), &rect);
    snap.pop();
    let (border, bw) = if b.role == Role::Focus {
        (p.accent, 3.0)
    } else {
        (p.border, 1.0)
    };
    snap.append_border(&rounded, &[bw; 4], &[border; 4]);

    let base_font = widget
        .pango_context()
        .font_description()
        .unwrap_or_default();
    let font = |size: f64, bold: bool, italic: bool| {
        let mut d = base_font.clone();
        d.set_absolute_size(size * f64::from(pango::SCALE));
        d.set_weight(if bold {
            pango::Weight::Semibold
        } else {
            pango::Weight::Normal
        });
        d.set_style(if italic {
            pango::Style::Italic
        } else {
            pango::Style::Normal
        });
        d
    };
    let text = if label_colour(&b.colour).is_some() {
        rgb(0x1a1a1a)
    } else {
        p.text
    };
    let mut ty = 8.0;
    if show_photos {
        draw_photo(&snap, widget, photos, b, dark, &font(18.0, true, false));
        ty += PHOTO_SPACE;
    }
    for (t, f, size, colour) in [
        (&b.given, font(13.5, true, false), 13.5, text),
        (&b.surname, font(13.5, true, false), 13.5, text),
        (
            &b.years,
            font(11.5, false, false),
            11.5,
            if b.deceased { p.dim } else { text },
        ),
        (&b.label, font(11.5, false, true), 11.5, p.dim),
    ] {
        if !t.is_empty() {
            let layout = widget.create_pango_layout(Some(t));
            layout.set_font_description(Some(&f));
            layout.set_width(((b.width - 12.0) * f64::from(pango::SCALE)) as i32);
            layout.set_ellipsize(pango::EllipsizeMode::End);
            layout.set_alignment(pango::Alignment::Center);
            snap.save();
            snap.translate(&graphene::Point::new(6.0, ty as f32));
            snap.append_layout(&layout, &colour);
            snap.restore();
        }
        ty += size + 5.0;
    }
    snap.to_node()
}

/// The round photo at the top of a box, or the person's initials when there is none.
fn draw_photo(
    snap: &gtk::Snapshot,
    widget: &TreeCanvas,
    photos: &HashMap<Id, gdk::Texture>,
    b: &PersonBox,
    dark: bool,
    font: &pango::FontDescription,
) {
    let size = PHOTO_SIZE as f32;
    let (left, top) = (((b.width - PHOTO_SIZE) / 2.0) as f32, 8.0);
    let circle = graphene::Rect::new(left, top, size, size);
    let rounded = gsk::RoundedRect::from_rect(circle, size / 2.0);
    match b.photo.and_then(|m| photos.get(&m)) {
        Some(texture) => {
            // Cover the circle, cropping the longer side.
            let (tw, th) = (texture.width() as f32, texture.height() as f32);
            let scale = (size / tw).max(size / th);
            let (w, h) = (tw * scale, th * scale);
            let rect = graphene::Rect::new(left + (size - w) / 2.0, top + (size - h) / 2.0, w, h);
            snap.push_rounded_clip(&rounded);
            snap.append_texture(texture, &rect);
            snap.pop();
        }
        None => {
            snap.push_rounded_clip(&rounded);
            snap.append_color(
                &with_alpha(&rgb(0xffffff), if dark { 0.12 } else { 0.6 }),
                &circle,
            );
            snap.pop();
            let text = bloodline_core::svg::initials(b);
            if !text.is_empty() {
                let layout = widget.create_pango_layout(Some(&text));
                layout.set_font_description(Some(font));
                layout.set_width((PHOTO_SIZE * f64::from(pango::SCALE)) as i32);
                layout.set_alignment(pango::Alignment::Center);
                let (_, h) = layout.pixel_size();
                snap.save();
                snap.translate(&graphene::Point::new(left, top + (size - h as f32) / 2.0));
                let colour = if dark { rgb(0xd0d0d0) } else { rgb(0x555555) };
                snap.append_layout(&layout, &colour);
                snap.restore();
            }
        }
    }
}

/// Draws a frame: the cached lines and boxes, placed with the view transform. During the
/// focus animation boxes move between their old and new places, which costs nothing extra.
fn compose(s: &mut State, widget: &TreeCanvas, snapshot: &gtk::Snapshot, dark: bool) {
    if s.lines.is_none() {
        s.lines = crate::timed("build lines", || lines_node(&s.layout, dark));
    }
    let show_photos = s.layout.show_photos;
    let keys: Vec<BoxKey> = s
        .layout
        .boxes
        .iter()
        .map(|b| BoxKey::new(b, show_photos, dark))
        .collect();
    let missing: Vec<usize> = (0..keys.len())
        .filter(|i| !s.boxes.contains_key(&keys[*i]))
        .collect();
    if !missing.is_empty() {
        let start = std::time::Instant::now();
        for i in &missing {
            if let Some(node) = box_node(&s.layout.boxes[*i], widget, dark, &s.photos, show_photos)
            {
                s.boxes.insert(keys[*i].clone(), node);
            }
        }
        if crate::profiling() {
            eprintln!(
                "[profile] build {} boxes: {:.2} ms",
                missing.len(),
                start.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
    // Forget boxes no longer needed once the cache grows well past the current view.
    if s.boxes.len() > keys.len() * 4 + 64 {
        let keep: std::collections::HashSet<&BoxKey> = keys.iter().collect();
        s.boxes.retain(|k, _| keep.contains(k));
    }

    let progress = s.animation.as_ref().map_or(1.0, |a| ease(a.progress));
    let (vx0, vy0) = s.to_world(0.0, 0.0);
    let (vx1, vy1) = s.to_world(s.size.0, s.size.1);
    snapshot.save();
    snapshot.translate(&graphene::Point::new(s.offset.0 as f32, s.offset.1 as f32));
    snapshot.scale(s.scale as f32, s.scale as f32);
    if let Some(lines) = &s.lines {
        if progress < 1.0 {
            snapshot.push_opacity(progress);
            snapshot.append_node(lines);
            snapshot.pop();
        } else {
            snapshot.append_node(lines);
        }
    }
    for (b, key) in s.layout.boxes.iter().zip(&keys) {
        let (mut x, mut y) = (b.x, b.y);
        let mut alpha = if b.role == Role::Ghost { 0.5 } else { 1.0 };
        if let Some(anim) = &s.animation {
            match anim.from.get(&b.person).filter(|_| b.role != Role::Ghost) {
                Some((fx, fy)) => {
                    x = fx + (b.x - fx) * progress;
                    y = fy + (b.y - fy) * progress;
                }
                None => alpha *= progress,
            }
        }
        if x + b.width < vx0 || x > vx1 || y + b.height < vy0 || y > vy1 {
            continue;
        }
        let Some(node) = s.boxes.get(key) else {
            continue;
        };
        snapshot.save();
        snapshot.translate(&graphene::Point::new(x as f32, y as f32));
        if alpha < 1.0 {
            snapshot.push_opacity(alpha);
            snapshot.append_node(node);
            snapshot.pop();
        } else {
            snapshot.append_node(node);
        }
        snapshot.restore();
    }
    snapshot.restore();
}
