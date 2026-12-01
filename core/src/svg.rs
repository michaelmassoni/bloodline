//! Renders a [`Layout`] as a standalone SVG document, for export, printing and checking layouts.

use std::fmt::Write;

use crate::file::Document;
use crate::layout::{Layout, LineKind, Role};
use crate::layout::{PHOTO_SIZE, PHOTO_SPACE, PersonBox};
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

/// Renders the layout. With a document, profile photos are embedded in the SVG.
pub fn render(layout: &Layout, document: Option<&Document>) -> String {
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
        if layout.show_photos {
            photo(&mut s, b, document);
            y += PHOTO_SPACE;
        }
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

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Initials for a box without a photo: "Mary Alice" "Smith" → "MS".
pub fn initials(b: &PersonBox) -> String {
    [&b.given, &b.surname]
        .iter()
        .filter_map(|s| s.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

/// The round photo (or initials) at the top of a box.
fn photo(s: &mut String, b: &PersonBox, document: Option<&Document>) {
    let r = PHOTO_SIZE / 2.0;
    let (cx, cy) = (b.x + b.width / 2.0, b.y + 8.0 + r);
    let data = b.photo.zip(document).and_then(|(id, doc)| {
        let m = doc.tree.media.get(&id)?;
        Some((m.mime.clone(), doc.media.get(&m.file)?))
    });
    match data {
        Some((mime, bytes)) => {
            let clip = format!("clip-{}", b.person.simple());
            let _ = writeln!(
                s,
                r#"<clipPath id="{clip}"><circle cx="{cx}" cy="{cy}" r="{r}"/></clipPath><image href="data:{mime};base64,{}" x="{}" y="{}" width="{PHOTO_SIZE}" height="{PHOTO_SIZE}" preserveAspectRatio="xMidYMid slice" clip-path="url(#{clip})"/>"#,
                base64(bytes),
                cx - r,
                cy - r,
            );
        }
        None => {
            let _ = writeln!(
                s,
                r##"<circle cx="{cx}" cy="{cy}" r="{r}" fill="#ffffff" fill-opacity="0.6"/><text x="{cx}" y="{}" font-size="18" font-weight="600" text-anchor="middle" fill="#555">{}</text>"##,
                cy + 6.0,
                escape(&initials(b))
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_rfc4648() {
        for (input, want) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(super::base64(input.as_bytes()), want);
        }
    }
}
