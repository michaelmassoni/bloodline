//! Working safely with a file that a sync service (OpenCloud, Nextcloud, Syncthing) also
//! changes: the private copy of the last-synced version (the merge base), rolling backups, and
//! finding the conflict copies sync services leave beside the file. See `docs/format.md`
//! ("Saving", "Merging").
//!
//! Everything here lives under an app-private `root` directory, one folder per tree id, so it
//! follows the tree wherever its file is moved or renamed.

use std::fs;
use std::path::{Path, PathBuf};

use crate::file::{sha256_hex, tree_from_json, tree_to_json};
use crate::model::{Id, Tree};

/// How many backups to keep per tree.
pub const KEEP_BACKUPS: usize = 10;

/// A file's identity at a moment: the SHA-256 of its bytes. Comparing fingerprints tells
/// whether something else changed the file (timestamps are unreliable across devices).
pub fn fingerprint(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

/// The fingerprint of a file on disk, or `None` if it can't be read.
pub fn fingerprint_of(path: &Path) -> Option<String> {
    fs::read(path).ok().map(|b| fingerprint(&b))
}

fn tree_dir(root: &Path, kind: &str, tree: Id) -> PathBuf {
    root.join(kind).join(tree.to_string())
}

/// How many earlier in-sync versions to remember per tree.
pub const KEEP_BASES: usize = 5;

/// Remembers `tree` as the latest version this device saw in sync with the file: the base for
/// future merges. The few before it are kept too (see [`base_for_copy`]).
pub fn store_base(root: &Path, tree: &Tree) -> std::io::Result<()> {
    let dir = tree_dir(root, "bases", tree.id);
    fs::create_dir_all(&dir)?;
    let json = tree_to_json(tree);
    if load_bases(root, tree.id).first() == Some(tree) {
        return Ok(());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let tmp = dir.join(format!("{stamp:032}.json.tmp"));
    fs::write(&tmp, json)?;
    fs::rename(&tmp, dir.join(format!("{stamp:032}.json")))?;
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    for old in &files[..files.len().saturating_sub(KEEP_BASES)] {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// Remembered in-sync versions, newest first.
pub fn load_bases(root: &Path, tree: Id) -> Vec<Tree> {
    let Ok(entries) = fs::read_dir(tree_dir(root, "bases", tree)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
        .iter()
        .rev()
        .filter_map(|p| fs::read_to_string(p).ok())
        .filter_map(|json| tree_from_json(&json).ok().map(|(t, _)| t))
        .collect()
}

/// The latest version this device saw in sync, if it has one.
pub fn load_base(root: &Path, tree: Id) -> Option<Tree> {
    load_bases(root, tree).into_iter().next()
}

/// The base for merging a conflict copy: the newest remembered version that is neither side.
/// (A conflict copy is often this device's own last save, which is also the newest
/// remembered version; the common starting point is the one before it.)
pub fn base_for_copy(root: &Path, ours: &Tree, theirs: &Tree) -> Option<Tree> {
    load_bases(root, ours.id)
        .into_iter()
        .find(|b| b != ours && b != theirs)
}

/// Copies the file's current contents into the backups and keeps the newest
/// [`KEEP_BACKUPS`]. `stamp` names the backup (for example `20261201-143005`).
pub fn backup(root: &Path, tree: Id, bytes: &[u8], stamp: &str) -> std::io::Result<PathBuf> {
    let dir = tree_dir(root, "backups", tree);
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{stamp}.bloodline"));
    fs::write(&path, bytes)?;
    prune(&dir, KEEP_BACKUPS)?;
    Ok(path)
}

/// Moves a merged conflict copy into the backups (never deletes it).
pub fn stash_conflict_copy(root: &Path, tree: Id, copy: &Path) -> std::io::Result<PathBuf> {
    let dir = tree_dir(root, "backups", tree).join("conflict-copies");
    fs::create_dir_all(&dir)?;
    let target = dir.join(copy.file_name().unwrap_or_default());
    if fs::rename(copy, &target).is_err() {
        // Across file systems: copy, then remove the original.
        fs::copy(copy, &target)?;
        fs::remove_file(copy)?;
    }
    Ok(target)
}

/// The backups folder for a tree.
pub fn backups_dir(root: &Path, tree: Id) -> PathBuf {
    tree_dir(root, "backups", tree)
}

fn prune(dir: &Path, keep: usize) -> std::io::Result<()> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "bloodline"))
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(keep);
    for old in &files[..excess] {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// Conflict copies of `path` that sync services left beside it, oldest name first:
/// Syncthing's `Family.sync-conflict-…bloodline`, Nextcloud/OpenCloud/Dropbox's
/// `Family (conflicted copy …).bloodline`, ownCloud's `Family_conflict-….bloodline`, and
/// similar names that start with the file's name and mention a conflict.
pub fn conflict_copies(path: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem()) else {
        return Vec::new();
    };
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let stem = stem.to_string_lossy().to_lowercase();
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p != path)
        .filter(|p| {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            name.ends_with(".bloodline") && name.starts_with(&stem) && name.contains("conflict")
        })
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Timestamp;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bloodline-sync-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn base_round_trip() {
        let root = temp("base");
        let tree = Tree::new(Id::from_u128(5), "T", Timestamp::from_millis(0));
        assert!(load_base(&root, tree.id).is_none());
        store_base(&root, &tree).unwrap();
        assert_eq!(load_base(&root, tree.id), Some(tree));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn backups_are_pruned() {
        let root = temp("backups");
        let id = Id::from_u128(6);
        for i in 0..13 {
            backup(&root, id, b"x", &format!("2026120{}-{i:02}", i / 10)).unwrap();
        }
        let mut names: Vec<String> = fs::read_dir(backups_dir(&root, id))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), KEEP_BACKUPS);
        assert_eq!(names[0], "20261200-03.bloodline", "the oldest are removed");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finds_conflict_copies() {
        let dir = temp("conflicts");
        let main = dir.join("Family.bloodline");
        for name in [
            "Family.bloodline",
            "Family.sync-conflict-20261201-120000-ABCDEFG.bloodline",
            "Family (conflicted copy 2026-12-01 120000).bloodline",
            "Family_conflict-20261201-120000.bloodline",
            "Other (conflicted copy).bloodline",
            "Family backup.bloodline",
            "Family.sync-conflict-20261201.txt",
        ] {
            fs::write(dir.join(name), b"x").unwrap();
        }
        let found: Vec<String> = conflict_copies(&main)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            found,
            [
                "Family (conflicted copy 2026-12-01 120000).bloodline",
                "Family.sync-conflict-20261201-120000-ABCDEFG.bloodline",
                "Family_conflict-20261201-120000.bloodline",
            ]
        );
        let stashed =
            stash_conflict_copy(&dir.join("app"), Id::from_u128(7), &dir.join(&found[0])).unwrap();
        assert!(stashed.exists() && !dir.join(&found[0]).exists());
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod base_tests {
    use super::*;
    use crate::model::Timestamp;

    #[test]
    fn base_for_copy_skips_either_side() {
        let root = std::env::temp_dir().join(format!("bloodline-bases-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let t = |name: &str| Tree::new(Id::from_u128(9), name, Timestamp::from_millis(0));
        let (v0, ours_save, other) = (t("v0"), t("mine"), t("theirs"));
        store_base(&root, &v0).unwrap();
        store_base(&root, &ours_save).unwrap();
        // The copy is this device's own last save; the file holds the other device's version.
        assert_eq!(base_for_copy(&root, &other, &ours_save), Some(v0.clone()));
        assert_eq!(load_base(&root, v0.id), Some(ours_save));
        for i in 0..8 {
            store_base(&root, &t(&format!("n{i}"))).unwrap();
        }
        assert_eq!(load_bases(&root, v0.id).len(), KEEP_BASES);
        fs::remove_dir_all(root).unwrap();
    }
}
