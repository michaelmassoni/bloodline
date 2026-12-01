//! Paper output: draws a core `Layout` with cairo (always in light colours) for printing and
//! for PDF and PNG export.

use std::collections::HashMap;
use std::path::Path;

use bloodline_core::layout::{Layout, LineKind, PHOTO_SIZE, PHOTO_SPACE, PersonBox, Role};
use bloodline_core::model::Gender;
use bloodline_core::{Document, Id};
use gtk::prelude::*;
use gtk::{gdk, glib, pango};

/// Margin around the tree in PDF and PNG exports, in layout units.
pub const MARGIN: f64 = 24.0;

type Rgb = (f64, f64, f64);

fn rgb(hex: u32) -> Rgb {
    (
        f64::from((hex >> 16) & 0xff) / 255.0,
        f64::from((hex >> 8) & 0xff) / 255.0,
        f64::from(hex & 0xff) / 255.0,
    )
}

fn fill_of(b: &PersonBox) -> Rgb {
    let named = match b.colour.as_str() {
        "pink" => Some(0xf6c3d5),
        "red" => Some(0xf2a6a6),
        "orange" => Some(0xf7c99b),
        "yellow" => Some(0xf6e7a1),
        "green" => Some(0xbfe3b4),
        "blue" => Some(0xb5d0f2),
        "purple" => Some(0xd3c1ec),
        "white" => Some(0xffffff),
        "silver" => Some(0xd8d8d8),
        "gold" => Some(0xe9d48f),
        "black" => Some(0x555555),
        c => c
            .strip_prefix('#')
            .and_then(|h| u32::from_str_radix(h, 16).ok()),
    };
    rgb(named.unwrap_or(match b.gender {
        Some(Gender::Female) => 0xfbe3ec,
        Some(Gender::Male) => 0xdfeaf8,
        Some(Gender::Other) => 0xeee6f6,
        None => 0xefefef,
    }))
}

/// Decodes the profile photos a layout shows into cairo surfaces.
pub fn photo_surfaces(layout: &Layout, document: &Document) -> HashMap<Id, cairo::ImageSurface> {
    let mut out = HashMap::new();
    for mid in layout.boxes.iter().filter_map(|b| b.photo) {
        if out.contains_key(&mid) {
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
        let Ok(texture) = gdk::Texture::from_bytes(&glib::Bytes::from(bytes)) else {
            continue;
        };
        let (w, h) = (texture.width(), texture.height());
        let Ok(stride) = cairo::Format::ARgb32.stride_for_width(w as u32) else {
            continue;
        };
        let mut data = vec![0u8; stride as usize * h as usize];
        // GDK's default memory format is premultiplied BGRA, which is cairo's ARGB32 here.
        texture.download(&mut data, stride as usize);
        let Ok(full) =
            cairo::ImageSurface::create_for_data(data, cairo::Format::ARgb32, w, h, stride)
        else {
            continue;
        };
        // Photos print 52 units across: keep 4× that, so PDFs stay small but sharp.
        let target = PHOTO_SIZE * 4.0;
        let s = (target / f64::from(w)).max(target / f64::from(h)).min(1.0);
        let (sw, sh) = (
            (f64::from(w) * s).ceil() as i32,
            (f64::from(h) * s).ceil() as i32,
        );
        let Ok(small) = cairo::ImageSurface::create(cairo::Format::ARgb32, sw, sh) else {
            continue;
        };
        if let Ok(cr) = cairo::Context::new(&small) {
            cr.scale(s, s);
            let _ = cr.set_source_surface(&full, 0.0, 0.0);
            cr.source().set_filter(cairo::Filter::Best);
            let _ = cr.paint();
        }
        out.insert(mid, small);
    }
    out
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}

/// Draws the layout in its own coordinates (the caller sets up any transform).
pub fn draw(cr: &cairo::Context, layout: &Layout, photos: &HashMap<Id, cairo::ImageSurface>) {
    let set = |c: Rgb| cr.set_source_rgb(c.0, c.1, c.2);
    for line in &layout.lines {
        let (dash, width, colour): (&[f64], f64, u32) = match line.kind {
            LineKind::Partner => (&[], 2.0, 0x555555),
            LineKind::ExPartner => (&[6.0, 4.0], 2.0, 0x888888),
            LineKind::Child => (&[], 1.5, 0x555555),
            LineKind::ChildOther => (&[4.0, 3.0], 1.5, 0x555555),
            LineKind::GhostLink => (&[2.0, 4.0], 1.0, 0xaaaaaa),
        };
        set(rgb(colour));
        cr.set_line_width(width);
        cr.set_dash(dash, 0.0);
        for (i, (x, y)) in line.points.iter().enumerate() {
            if i == 0 {
                cr.move_to(*x, *y);
            } else {
                cr.line_to(*x, *y);
            }
        }
        let _ = cr.stroke();
    }
    cr.set_dash(&[], 0.0);

    let font = |size: f64, bold: bool, italic: bool| {
        let mut d = pango::FontDescription::from_string("Sans");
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
    let text = |s: &str, f: &pango::FontDescription, x: f64, y: f64, width: f64, colour: Rgb| {
        let l = pangocairo::functions::create_layout(cr);
        l.set_font_description(Some(f));
        l.set_text(s);
        l.set_width((width * f64::from(pango::SCALE)) as i32);
        l.set_ellipsize(pango::EllipsizeMode::End);
        l.set_alignment(pango::Alignment::Center);
        cr.move_to(x, y);
        set(colour);
        pangocairo::functions::show_layout(cr, &l);
        l.pixel_size().1
    };

    for b in &layout.boxes {
        cr.save().ok();
        if b.role == Role::Ghost {
            cr.push_group();
        }
        rounded(cr, b.x, b.y, b.width, b.height, 8.0);
        set(fill_of(b));
        let _ = cr.fill_preserve();
        let (border, bw) = if b.role == Role::Focus {
            (0x222222, 3.0)
        } else {
            (0x888888, 1.0)
        };
        set(rgb(border));
        cr.set_line_width(bw);
        let _ = cr.stroke();

        let mut ty = b.y + 8.0;
        if layout.show_photos {
            let r = PHOTO_SIZE / 2.0;
            let (cx, cy) = (b.x + b.width / 2.0, b.y + 8.0 + r);
            cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
            match b.photo.and_then(|m| photos.get(&m)) {
                Some(surface) => {
                    cr.save().ok();
                    cr.clip();
                    let (w, h) = (f64::from(surface.width()), f64::from(surface.height()));
                    let s = (PHOTO_SIZE / w).max(PHOTO_SIZE / h);
                    cr.translate(cx - w * s / 2.0, cy - h * s / 2.0);
                    cr.scale(s, s);
                    let _ = cr.set_source_surface(surface, 0.0, 0.0);
                    let _ = cr.paint();
                    cr.restore().ok();
                }
                None => {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.6);
                    let _ = cr.fill();
                    let initials = bloodline_core::svg::initials(b);
                    text(
                        &initials,
                        &font(18.0, true, false),
                        cx - r,
                        cy - 12.0,
                        PHOTO_SIZE,
                        rgb(0x555555),
                    );
                }
            }
            ty += PHOTO_SPACE;
        }
        let dark_text = rgb(0x1a1a1a);
        let dim = rgb(0x5e5e5e);
        for (t, f, size, colour) in [
            (&b.given, font(13.5, true, false), 13.5, dark_text),
            (&b.surname, font(13.5, true, false), 13.5, dark_text),
            (
                &b.years,
                font(11.5, false, false),
                11.5,
                if b.deceased { dim } else { dark_text },
            ),
            (&b.label, font(11.5, false, true), 11.5, dim),
        ] {
            if !t.is_empty() {
                text(t, &f, b.x + 6.0, ty, b.width - 12.0, colour);
            }
            ty += size + 5.0;
        }
        if b.role == Role::Ghost {
            let _ = cr.pop_group_to_source();
            let _ = cr.paint_with_alpha(0.5);
        }
        cr.restore().ok();
    }
}

/// Writes the tree as a one-page vector PDF sized to fit it.
pub fn export_pdf(layout: &Layout, document: &Document, path: &Path) -> Result<(), cairo::Error> {
    let (w, h) = (layout.width + 2.0 * MARGIN, layout.height + 2.0 * MARGIN);
    let surface = cairo::PdfSurface::new(w, h, path)?;
    let cr = cairo::Context::new(&surface)?;
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.paint()?;
    cr.translate(MARGIN, MARGIN);
    draw(&cr, layout, &photo_surfaces(layout, document));
    surface.finish();
    Ok(())
}

/// Writes the tree as a PNG at twice the layout's size (sharp on screens and in print).
pub fn export_png(layout: &Layout, document: &Document, path: &Path) -> Result<(), String> {
    let scale = 2.0;
    let (w, h) = (layout.width + 2.0 * MARGIN, layout.height + 2.0 * MARGIN);
    let surface = cairo::ImageSurface::create(
        cairo::Format::ARgb32,
        (w * scale).ceil() as i32,
        (h * scale).ceil() as i32,
    )
    .map_err(|e| e.to_string())?;
    let cr = cairo::Context::new(&surface).map_err(|e| e.to_string())?;
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.paint().map_err(|e| e.to_string())?;
    cr.scale(scale, scale);
    cr.translate(MARGIN, MARGIN);
    draw(&cr, layout, &photo_surfaces(layout, document));
    drop(cr);
    let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    surface.write_to_png(&mut file).map_err(|e| e.to_string())
}

/// Prints the tree: fitted onto one page, or at a readable size across as many pages as needed.
pub fn print(
    window: &impl IsA<gtk::Window>,
    layout: Layout,
    document: &Document,
) -> Result<(), glib::Error> {
    use std::cell::Cell;
    use std::rc::Rc;

    let photos = Rc::new(photo_surfaces(&layout, document));
    let layout = Rc::new(layout);
    let op = gtk::PrintOperation::new();
    op.set_job_name("Family tree");
    op.set_embed_page_setup(true);
    let setup = gtk::PageSetup::new();
    if layout.width > layout.height {
        setup.set_orientation(gtk::PageOrientation::Landscape);
    }
    op.set_default_page_setup(Some(&setup));

    // A tab in the print dialog: fit to one page, or poster across pages.
    let poster = Rc::new(Cell::new(false));
    let p = poster.clone();
    op.connect_create_custom_widget(move |op| {
        op.set_custom_tab_label(Some("Tree"));
        let fit = gtk::CheckButton::with_label("Fit the tree on one page");
        let across = gtk::CheckButton::with_label("Print at a readable size across several pages");
        across.set_group(Some(&fit));
        fit.set_active(!p.get());
        across.set_active(p.get());
        let p2 = p.clone();
        across.connect_toggled(move |b| p2.set(b.is_active()));
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 12);
        bx.set_margin_top(18);
        bx.set_margin_start(18);
        bx.append(&fit);
        bx.append(&across);
        Some(bx.upcast())
    });

    // Layout units per point when printing across pages: boxes about 3.4 cm wide.
    const POSTER_SCALE: f64 = 0.6;
    let tree_size = (layout.width + 2.0 * MARGIN, layout.height + 2.0 * MARGIN);
    let p = poster.clone();
    op.connect_begin_print(move |op, ctx| {
        let pages = if p.get() {
            let (pw, ph) = (ctx.width(), ctx.height());
            let cols = (tree_size.0 * POSTER_SCALE / pw).ceil().max(1.0);
            let rows = (tree_size.1 * POSTER_SCALE / ph).ceil().max(1.0);
            (cols * rows) as i32
        } else {
            1
        };
        op.set_n_pages(pages);
    });
    let p = poster;
    op.connect_draw_page(move |_, ctx, page| {
        let cr = ctx.cairo_context();
        let (pw, ph) = (ctx.width(), ctx.height());
        if p.get() {
            let cols = (tree_size.0 * POSTER_SCALE / pw).ceil().max(1.0) as i32;
            let (col, row) = (page % cols, page / cols);
            cr.translate(-f64::from(col) * pw, -f64::from(row) * ph);
            cr.scale(POSTER_SCALE, POSTER_SCALE);
        } else {
            let s = (pw / tree_size.0).min(ph / tree_size.1);
            cr.translate((pw - tree_size.0 * s) / 2.0, (ph - tree_size.1 * s) / 2.0);
            cr.scale(s, s);
        }
        cr.translate(MARGIN, MARGIN);
        draw(&cr, &layout, &photos);
    });
    op.run(gtk::PrintOperationAction::PrintDialog, Some(window))?;
    Ok(())
}
