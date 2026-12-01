//! The `.bloodline` container: a zip holding `mimetype`, `tree.json` and `media/…`.
//! See `docs/format.md` ("Container", "Saving").

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::model::Tree;
use crate::validate::{Issue, validate};
use crate::{FORMAT_NAME, FORMAT_VERSION, MIME_TYPE};

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("this is not a Bloodline file: {0}")]
    NotBloodline(String),
    #[error("the file is damaged: {0}")]
    Damaged(String),
    #[error(
        "this file was made by a newer version of Bloodline (format {0}); update the app to edit it"
    )]
    TooNew(u32),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<zip::result::ZipError> for FileError {
    fn from(e: zip::result::ZipError) -> Self {
        match e {
            zip::result::ZipError::Io(e) => FileError::Io(e),
            e => FileError::Damaged(e.to_string()),
        }
    }
}

/// A tree plus the media files it references, keyed by their path inside the zip.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub tree: Tree,
    pub media: BTreeMap<String, Vec<u8>>,
}

/// The result of opening a file.
#[derive(Debug)]
pub struct Opened {
    pub document: Document,
    /// True when the file's format version is newer than this build: show it, don't save it.
    pub read_only: bool,
    /// Problems found in the file. They are reported to the user, never silently repaired.
    pub issues: Vec<Issue>,
}

// ---- tree.json ------------------------------------------------------------------------------

/// Serialises a tree exactly as `docs/format.md` requires: sorted keys, two-space indentation,
/// a trailing newline, and tombstones reduced to `created`, `modified` and `deleted`.
pub fn tree_to_json(tree: &Tree) -> String {
    let mut value = serde_json::to_value(tree).expect("a tree always serialises");
    for collection in ["fields", "people", "partnerships", "parentSets", "media"] {
        if let Some(Value::Object(records)) = value.get_mut(collection) {
            for record in records.values_mut() {
                if let Value::Object(fields) = record
                    && fields.get("deleted") == Some(&Value::Bool(true))
                {
                    fields.retain(|k, _| matches!(k.as_str(), "created" | "modified" | "deleted"));
                }
            }
        }
    }
    let mut json = serde_json::to_string_pretty(&value).expect("a value always serialises");
    json.push('\n');
    json
}

/// Parses `tree.json`. Returns the tree and whether it must be opened read-only.
pub fn tree_from_json(json: &str) -> Result<(Tree, bool), FileError> {
    let value: Value = serde_json::from_str(json.strip_prefix('\u{feff}').unwrap_or(json))
        .map_err(|e| FileError::Damaged(format!("tree.json: {e}")))?;
    if value.get("format").and_then(Value::as_str) != Some(FORMAT_NAME) {
        return Err(FileError::NotBloodline(
            "tree.json has no \"format\": \"bloodline\"".into(),
        ));
    }
    let version = value
        .get("version")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| FileError::Damaged("tree.json has no valid \"version\"".into()))?;
    let read_only = version > FORMAT_VERSION;
    let mut tree: Tree =
        serde_json::from_value(value).map_err(|e| FileError::Damaged(format!("tree.json: {e}")))?;
    if !read_only {
        // Migrations from older versions go here. Version 1 is the first.
        tree.version = FORMAT_VERSION;
    }
    Ok((tree, read_only))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// ---- The zip --------------------------------------------------------------------------------

fn options(method: CompressionMethod) -> SimpleFileOptions {
    // A fixed timestamp and permissions make the output depend only on the content, so saving
    // an unchanged tree gives an identical file and sync services see no change.
    SimpleFileOptions::default()
        .compression_method(method)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644)
}

/// Writes a document as a `.bloodline` zip. Media files not referenced by a live media record
/// are left out.
pub fn write<W: Write + Seek>(document: &Document, out: W) -> Result<(), FileError> {
    let mut zip = ZipWriter::new(out);
    zip.start_file("mimetype", options(CompressionMethod::Stored))?;
    zip.write_all(MIME_TYPE.as_bytes())?;
    zip.start_file("tree.json", options(CompressionMethod::Deflated))?;
    zip.write_all(tree_to_json(&document.tree).as_bytes())?;
    let mut files: Vec<&str> = document
        .tree
        .media
        .values()
        .filter(|m| !m.meta.deleted && document.media.contains_key(&m.file))
        .map(|m| m.file.as_str())
        .collect();
    files.sort_unstable();
    files.dedup();
    for name in files {
        zip.start_file(name, options(CompressionMethod::Stored))?;
        zip.write_all(&document.media[name])?;
    }
    zip.finish()?;
    Ok(())
}

pub fn to_bytes(document: &Document) -> Result<Vec<u8>, FileError> {
    let mut out = Cursor::new(Vec::new());
    write(document, &mut out)?;
    Ok(out.into_inner())
}

fn safe_entry_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.split('/').any(|part| part == ".." || part == ".")
}

/// Reads a `.bloodline` zip.
pub fn read<R: Read + Seek>(input: R) -> Result<Opened, FileError> {
    let mut zip = ZipArchive::new(input)
        .map_err(|e| FileError::NotBloodline(format!("not a zip archive ({e})")))?;

    let mut mimetype = String::new();
    zip.by_name("mimetype")
        .map_err(|_| FileError::NotBloodline("no mimetype entry".into()))?
        .read_to_string(&mut mimetype)?;
    if mimetype.trim() != MIME_TYPE {
        return Err(FileError::NotBloodline(format!("mimetype is {mimetype:?}")));
    }

    let mut json = String::new();
    zip.by_name("tree.json")
        .map_err(|_| FileError::Damaged("no tree.json".into()))?
        .read_to_string(&mut json)?;
    let (tree, read_only) = tree_from_json(&json)?;
    let mut issues = validate(&tree);

    let mut media = BTreeMap::new();
    for (id, record) in &tree.media {
        if record.meta.deleted {
            continue;
        }
        if !safe_entry_name(&record.file) {
            issues.push(Issue::BadMediaPath(*id));
            continue;
        }
        match zip.by_name(&record.file) {
            Ok(mut entry) => {
                let mut bytes = Vec::with_capacity(entry.size() as usize);
                entry.read_to_end(&mut bytes)?;
                media.insert(record.file.clone(), bytes);
            }
            Err(_) => issues.push(Issue::MissingMediaFile(*id)),
        }
    }

    Ok(Opened {
        document: Document { tree, media },
        read_only,
        issues,
    })
}

pub fn from_bytes(bytes: &[u8]) -> Result<Opened, FileError> {
    read(Cursor::new(bytes))
}

// ---- Files on disk --------------------------------------------------------------------------

pub fn open(path: &Path) -> Result<Opened, FileError> {
    read(fs::File::open(path)?)
}

/// Saves atomically: write a temporary file beside the target, flush it to disk, then rename
/// it over the target. A crash at any point leaves either the old or the new file, whole.
pub fn save(document: &Document, path: &Path) -> Result<(), FileError> {
    let bytes = to_bytes(document)?;
    let tmp = temp_path(path);
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            // Persist the rename itself. Not every platform can open a directory; that's fine.
            if let Ok(dir) = fs::File::open(dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Media, Meta, Person, Timestamp};
    use uuid::Uuid;

    fn sample() -> Document {
        let now = Timestamp::from_millis(1_764_556_000_000);
        let mut tree = Tree::new(Uuid::from_u128(1), "Test", now);
        let mut mary = Person {
            meta: Meta::new(now),
            ..Person::default()
        };
        mary.name.given = "Mary".into();
        mary.birth.date = Some("1968-07-14".parse().unwrap());
        mary.extra
            .insert("fromTheFuture".into(), serde_json::json!({"x": [1, 2]}));
        mary.photo = Some(Uuid::from_u128(3));
        tree.people.insert(Uuid::from_u128(2), mary);
        let photo = b"\xff\xd8not really a jpeg".to_vec();
        tree.media.insert(
            Uuid::from_u128(3),
            Media {
                meta: Meta::new(now),
                file: "media/00000000-0000-0000-0000-000000000003.jpg".into(),
                mime: "image/jpeg".into(),
                people: vec![Uuid::from_u128(2)],
                sha256: sha256_hex(&photo),
                ..Media::default()
            },
        );
        let media = BTreeMap::from([(
            "media/00000000-0000-0000-0000-000000000003.jpg".to_owned(),
            photo,
        )]);
        Document { tree, media }
    }

    #[test]
    fn round_trip_is_byte_identical() {
        let doc = sample();
        let bytes = to_bytes(&doc).unwrap();
        let opened = from_bytes(&bytes).unwrap();
        assert!(!opened.read_only);
        assert!(opened.issues.is_empty(), "{:?}", opened.issues);
        assert_eq!(opened.document, doc);
        assert_eq!(to_bytes(&opened.document).unwrap(), bytes);
    }

    #[test]
    fn mimetype_is_first_and_stored() {
        let bytes = to_bytes(&sample()).unwrap();
        // A local file header for "mimetype", stored (method 0), at offset 0.
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0);
        assert_eq!(&bytes[30..38], b"mimetype");
        assert_eq!(&bytes[38..38 + MIME_TYPE.len()], MIME_TYPE.as_bytes());
    }

    #[test]
    fn json_is_sorted_and_omits_empties() {
        let json = tree_to_json(&sample().tree);
        assert!(json.ends_with("}\n"));
        assert!(!json.contains("null") && !json.contains("\"\""));
        let created = json.find("\"created\"").unwrap();
        assert!(json.find("\"format\"").unwrap() > created, "keys sorted");
        assert!(json.contains("\"fromTheFuture\""), "unknown keys kept");
        assert!(json.contains("\"created\": \"2025-12-01T02:26:40.000Z\""));
    }

    #[test]
    fn tombstones_keep_only_meta() {
        let mut doc = sample();
        let id = Uuid::from_u128(2);
        let now = Timestamp::from_millis(1_764_556_100_000);
        let t = {
            use crate::model::Record;
            doc.tree.people[&id].tombstone(now)
        };
        doc.tree.people.insert(id, t);
        let json = tree_to_json(&doc.tree);
        assert!(json.contains("\"deleted\": true"));
        assert!(!json.contains("Mary") && !json.contains("fromTheFuture"));
    }

    #[test]
    fn newer_versions_open_read_only() {
        let mut json = tree_to_json(&sample().tree);
        json = json.replace("\"version\": 1", "\"version\": 7");
        let (_, read_only) = tree_from_json(&json).unwrap();
        assert!(read_only);
    }

    #[test]
    fn rejects_other_files() {
        assert!(matches!(
            from_bytes(b"hello"),
            Err(FileError::NotBloodline(_))
        ));
        assert!(matches!(
            tree_from_json("{\"format\": \"other\"}"),
            Err(FileError::NotBloodline(_))
        ));
    }

    #[test]
    fn unsafe_entry_names() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "media/../../x",
            "media\\x",
            "./x",
        ] {
            assert!(!safe_entry_name(bad), "{bad:?}");
        }
        assert!(safe_entry_name("media/abc.jpg"));
    }

    #[test]
    fn atomic_save_and_open() {
        let dir = std::env::temp_dir().join(format!("bloodline-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Family.bloodline");
        let doc = sample();
        save(&doc, &path).unwrap();
        save(&doc, &path).unwrap();
        assert!(!temp_path(&path).exists());
        assert_eq!(open(&path).unwrap().document, doc);
        fs::remove_dir_all(&dir).unwrap();
    }
}
