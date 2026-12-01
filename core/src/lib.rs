//! Bloodline core: everything both apps share.
//!
//! The data model, the `.bloodline` file format, edit commands with undo, the relationship
//! engine, the tree layout and import/export live here. The desktop (GTK4) and Android
//! (Compose, via UniFFI) apps only draw what this crate computes. See `docs/`.

/// The `format` value at the top of every `tree.json`.
pub const FORMAT_NAME: &str = "bloodline";

/// The newest `tree.json` version this build reads and writes. See `docs/format.md`.
pub const FORMAT_VERSION: u32 = 1;

/// The contents of the `mimetype` entry stored first in every `.bloodline` zip.
pub const MIME_TYPE: &str = "application/vnd.bloodline+zip";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_constants() {
        assert_eq!(FORMAT_NAME, "bloodline");
        assert_eq!(FORMAT_VERSION, 1);
        assert!(MIME_TYPE.ends_with("+zip"));
    }
}
