//! Bloodline core: everything both apps share.
//!
//! The data model, the `.bloodline` file format, edit commands with undo, the relationship
//! engine, the tree layout and import/export live here. The desktop (GTK4) and Android
//! (Compose, via UniFFI) apps only draw what this crate computes. See `docs/`.

pub mod calendar;
pub mod date;
pub mod describe;
pub mod edit;
pub mod file;
pub mod gedcom;
pub mod import;
pub mod index;
pub mod layout;
pub mod merge;
pub mod model;
pub mod photo;
pub mod relationship;
pub mod svg;
pub mod sync;
pub mod validate;

pub use date::{DatePoint, FuzzyDate};
pub use edit::{EditError, Editor, Relative};
pub use file::{Document, FileError, Opened};
pub use model::{Id, Tree};

/// The `format` value at the top of every `tree.json`.
pub const FORMAT_NAME: &str = "bloodline";

/// The newest `tree.json` version this build reads and writes. See `docs/format.md`.
pub const FORMAT_VERSION: u32 = 1;

/// The contents of the `mimetype` entry stored first in every `.bloodline` zip.
pub const MIME_TYPE: &str = "application/vnd.bloodline+zip";
