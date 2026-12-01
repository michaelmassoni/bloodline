//! Importers from other formats. Each produces a new [`crate::Document`].

pub mod familyscript;

use std::path::Path;

use crate::edit::IdSource;
use crate::file::{Document, FileError};
use crate::gedcom;
use crate::model::Timestamp;

/// A finished import, ready to open.
#[derive(Debug)]
pub struct Imported {
    pub document: Document,
    /// Media files (photos) found and attached.
    pub media: usize,
    /// Things that could not be imported exactly, in words for the user.
    pub warnings: Vec<String>,
}

/// The file kinds that can be imported, by extension.
pub const EXTENSIONS: &[&str] = &["txt", "ged", "gdz"];

/// Imports a Family Echo FamilyScript (`.txt`), GEDCOM (`.ged`) or GEDZIP (`.gdz`) file,
/// attaching photos found beside it (or inside a GEDZIP). The tree is named after the file's
/// title, or the file name.
pub fn from_path(path: &Path, ids: &mut IdSource, now: Timestamp) -> Result<Imported, FileError> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let bytes = std::fs::read(path)?;
    let dir = path.parent().unwrap_or(Path::new(".")).to_owned();
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Family".into());
    let mut imported = match ext.as_str() {
        "txt" => {
            let text = String::from_utf8_lossy(&bytes);
            let mut r = familyscript::import(&text, "", ids, now);
            let media = familyscript::attach_images(&mut r, ids, now, |id| {
                std::fs::read(dir.join(format!("image-{id}.jpg"))).ok()
            });
            r.document.tree.name = r.title.unwrap_or(stem);
            Imported {
                document: r.document,
                media,
                warnings: r.warnings,
            }
        }
        "ged" | "gdz" => {
            let mut r = if ext == "gdz" {
                gedcom::import::import_gedzip(&bytes, ids, now)?
            } else {
                let mut r = gedcom::import::import(&bytes, ids, now);
                gedcom::import::attach_media(&mut r, ids, now, |p| {
                    let rel = p.trim_start_matches("file://");
                    let candidate = Path::new(rel);
                    let full = if candidate.is_absolute() {
                        candidate.to_owned()
                    } else {
                        dir.join(rel)
                    };
                    std::fs::read(full).ok()
                });
                r
            };
            let media = r.document.tree.media.len();
            r.document.tree.name = r.title.take().unwrap_or(stem);
            Imported {
                document: r.document,
                media,
                warnings: r.warnings,
            }
        }
        _ => {
            return Err(FileError::NotBloodline(format!(
                "can't import .{ext} files (use .txt, .ged or .gdz)"
            )));
        }
    };
    if imported.document.tree.people.is_empty() {
        imported.warnings.push("The file contains no people".into());
    }
    Ok(imported)
}
