//! Renders a [`Layout`] as a standalone SVG document, for export, printing and checking layouts.

use std::fmt::Write;

use crate::layout::{Layout, LineKind, Role};
use crate::model::Gender;

const PAD: f64 = 24.0;

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Shortens text to roughly fit `width` at `size` px, adding an ellipsis.
fn fit(s: &str, width: f64, size: f64) -> String {
    let max = (width / (size * 0.56)).floor() as usize;
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn fill(gender: Option<Gender>, colour: &str) -> String {
    if colour.starts_with('#') && colour.len() == 7 {
        return colour.to_owned();
    }
    match gender {
        Some(Gender::Female) => "#fbe3ec",
        Some(Gender::Male) => "#dfeaf8",
        Some(Gender::Other) => "#eee6f6",
        None => "#efefef",
    }
    .to_owned()
}

pub fn render(layout: &Layout) -> String {
    let (w, h) = (layout.width + 2.0 * PAD, layout.height + 2.0 * PAD);
    let mut s = String::new();
    let _ = writeln!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="sans-serif">"#
    );
    s.push_str("<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n");
    let _ = writeln!(s, r#"<g transform="translate({PAD} {PAD})">"#);

    for line in &layout.lines {
        let (stroke, dash, width) = match line.kind {
            LineKind::Partner => ("#555", "", 2.0),
            LineKind::ExPartner => ("#999", "6 4", 2.0),
            LineKind::Child => ("#555", "", 1.5),
            LineKind::ChildOther => ("#555", "4 3", 1.5),
            LineKind::GhostLink => ("#bbb", "2 4", 1.0),
        };
        let points: Vec<String> = line
            .points
            .iter()
            .map(|(x, y)| format!("{x},{y}"))
            .collect();
        let dash = if dash.is_empty() {
            String::new()
        } else {
            format!(r#" stroke-dasharray="{dash}""#)
        };
        let _ = writeln!(
            s,
            r#"<polyline points="{}" fill="none" stroke="{stroke}" stroke-width="{width}"{dash}/>"#,
            points.join(" ")
        );
    }

    for b in &layout.boxes {
        let (stroke, sw) = match b.role {
            Role::Focus => ("#222", 3.0),
            Role::Ghost => ("#aaa", 1.0),
            _ => ("#777", 1.0),
        };
        let opacity = if b.role == Role::Ghost { 0.55 } else { 1.0 };
        let text = if b.deceased { "#555" } else { "#111" };
        let cx = b.x + b.width / 2.0;
        let _ = writeln!(
            s,
            r#"<g opacity="{opacity}"><title>{}</title><rect x="{}" y="{}" width="{}" height="{}" rx="8" fill="{}" stroke="{stroke}" stroke-width="{sw}"/>"#,
            escape(format!("{} {}", b.given, b.surname).trim()),
            b.x,
            b.y,
            b.width,
            b.height,
            fill(b.gender, &b.colour),
        );
        let mut y = b.y + 22.0;
        for (t, size, weight) in [
            (&b.given, 14.0, "600"),
            (&b.surname, 14.0, "600"),
            (&b.years, 12.0, "400"),
            (&b.label, 12.0, "400"),
        ] {
            if !t.is_empty() {
                let style = if std::ptr::eq(t, &b.label) {
                    r#" font-style="italic""#
                } else {
                    ""
                };
                let _ = writeln!(
                    s,
                    r#"<text x="{cx}" y="{y}" font-size="{size}" font-weight="{weight}" text-anchor="middle" fill="{text}"{style}>{}</text>"#,
                    escape(&fit(t, b.width - 12.0, size))
                );
            }
            y += size + 4.0;
        }
        s.push_str("</g>\n");
    }
    s.push_str("</g>\n</svg>\n");
    s
}
