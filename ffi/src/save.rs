//! Saving safely through SAF when a sync service also changes the file (`format.md`, "Saving"
//! and "Merging"). The app reads the file's current bytes and hands them over; the session
//! merges in anything another device changed since it last read or wrote the file, keeps the
//! replaced version as a backup, and returns the bytes to write.

use bloodline_core::merge::{self, Conflict, Pick};
use bloodline_core::{Document, Tree, file, sync};

use crate::{BloodlineError, Session, State};

/// Another device's version, waiting for the user to choose between conflicting changes.
pub(crate) struct Pending {
    theirs: Document,
    base: Option<Tree>,
    conflicts: Vec<Conflict>,
    fingerprint: String,
}

/// A field both devices changed differently, worded for the review dialog.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ConflictInfo {
    /// "Mary Smith".
    pub who: String,
    /// "Birth date".
    pub what: String,
    /// This device's value.
    pub ours: String,
    /// The other device's value.
    pub theirs: String,
    /// Whether the merge currently keeps the other device's value.
    pub theirs_chosen: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SyncResult {
    /// Nobody else changed the file.
    UpToDate,
    /// Another device's changes were merged in; `changed` when the tree looks different now.
    Merged { changed: bool },
    /// Both changed the same things: the user picks with [`Session::resolve`] (or
    /// [`Session::postpone`]) before anything is saved.
    Conflicts { conflicts: Vec<ConflictInfo> },
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SaveStep {
    /// Write these bytes, then call [`Session::saved`] with them. `merged` when another
    /// device's changes were merged in first.
    Write { bytes: Vec<u8>, merged: bool },
    /// Settle these first (see [`SyncResult::Conflicts`]), then save again.
    Conflicts { conflicts: Vec<ConflictInfo> },
}

fn file_error(e: impl ToString) -> BloodlineError {
    BloodlineError::File {
        reason: e.to_string(),
    }
}

#[uniffi::export]
impl Session {
    /// Brings in changes another device made to the file, given its current bytes. Call it
    /// when the app comes back to the foreground, and it is called before every save.
    pub fn sync_with(&self, on_disk: Vec<u8>) -> Result<SyncResult, BloodlineError> {
        let mut st = self.state();
        sync_with(&mut st, &on_disk)
    }

    /// Settles the conflicts from the last [`Session::sync_with`] or [`Session::prepare_save`]:
    /// `take_theirs[i]` keeps the other device's value for conflict `i`.
    pub fn resolve(&self, take_theirs: Vec<bool>) -> Result<(), BloodlineError> {
        let mut st = self.state();
        let Some(pending) = st.pending.take() else {
            return Ok(());
        };
        let mut picks = pending.conflicts.clone();
        for (c, theirs) in picks.iter_mut().zip(take_theirs) {
            c.pick = if theirs { Pick::Theirs } else { Pick::Ours };
        }
        let merged = merge::apply_picks(
            pending.base.as_ref(),
            st.editor.tree(),
            &pending.theirs.tree,
            &picks,
        )
        .map_err(file_error)?;
        apply(&mut st, pending.theirs, merged.tree, pending.fingerprint).map(|_| ())
    }

    /// Leaves the conflicts for later. Nothing is saved until they are settled.
    pub fn postpone(&self) {
        self.state().pending = None;
    }

    /// Gets ready to save over the file whose current bytes are `on_disk` (empty for a new
    /// file). Merges first if another device changed it, and keeps `on_disk` as a backup named
    /// with `stamp` (for example `20261202-101500`).
    pub fn prepare_save(
        &self,
        on_disk: Vec<u8>,
        stamp: String,
    ) -> Result<SaveStep, BloodlineError> {
        let mut st = self.state();
        if st.editor.is_read_only() {
            return Err(BloodlineError::File {
                reason: "This file is from a newer Bloodline, so it can't be saved here".into(),
            });
        }
        let mut merged = false;
        if !on_disk.is_empty() {
            match sync_with(&mut st, &on_disk)? {
                SyncResult::UpToDate => {}
                SyncResult::Merged { .. } => merged = true,
                SyncResult::Conflicts { conflicts } => {
                    return Ok(SaveStep::Conflicts { conflicts });
                }
            }
            if let Some(root) = &st.root {
                let _ = sync::backup(root, st.editor.tree().id, &on_disk, &stamp);
            }
        }
        let bytes = file::to_bytes(st.editor.document()).map_err(file_error)?;
        Ok(SaveStep::Write { bytes, merged })
    }

    /// Records that `bytes` (from [`SaveStep::Write`]) are now the file's contents.
    pub fn saved(&self, bytes: Vec<u8>) {
        let mut st = self.state();
        st.editor.mark_saved();
        st.fingerprint = Some(sync::fingerprint(&bytes));
        let tree = st.editor.tree().clone();
        if let Some(root) = &st.root {
            let _ = sync::store_base(root, &tree);
        }
        st.base = Some(tree);
    }
}

fn sync_with(st: &mut State, on_disk: &[u8]) -> Result<SyncResult, BloodlineError> {
    let fingerprint = sync::fingerprint(on_disk);
    if st.fingerprint.as_deref() == Some(fingerprint.as_str()) {
        return Ok(SyncResult::UpToDate);
    }
    let theirs = file::from_bytes(on_disk).map_err(file_error)?.document;
    let base = st.base.clone();
    let merged = merge::merge(base.as_ref(), st.editor.tree(), &theirs.tree).map_err(file_error)?;
    if merged.conflicts.is_empty() {
        let changed = apply(st, theirs, merged.tree, fingerprint)?;
        return Ok(SyncResult::Merged { changed });
    }
    let conflicts = merged
        .conflicts
        .iter()
        .map(|c| {
            let (who, what, ours, theirs) = merge::describe(&merged.tree, c);
            ConflictInfo {
                who,
                what,
                ours,
                theirs,
                theirs_chosen: c.pick == Pick::Theirs,
            }
        })
        .collect();
    st.pending = Some(Pending {
        theirs,
        base,
        conflicts: merged.conflicts,
        fingerprint,
    });
    Ok(SyncResult::Conflicts { conflicts })
}

/// Puts a finished merge into the open tree (one undo step) and remembers the file's version as
/// the new base. Returns whether the tree changed.
fn apply(
    st: &mut State,
    theirs: Document,
    merged: Tree,
    fingerprint: String,
) -> Result<bool, BloodlineError> {
    let was_dirty = st.editor.is_dirty();
    let unchanged = st.editor.tree() == &merged;
    if !unchanged {
        let media = merge::merge_media(st.editor.document(), &theirs);
        st.editor
            .apply_merged(merged, media)
            .map_err(|e| file_error(format!("Couldn't merge: {e}")))?;
    }
    st.fingerprint = Some(fingerprint);
    if let Some(root) = &st.root {
        let _ = sync::store_base(root, &theirs.tree);
    }
    if !was_dirty && st.editor.tree() == &theirs.tree {
        st.editor.mark_saved();
    }
    st.base = Some(theirs.tree);
    Ok(!unchanged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewRelative, TextField};

    fn write(s: &Session, on_disk: Vec<u8>) -> Vec<u8> {
        match s.prepare_save(on_disk, "stamp".into()).unwrap() {
            SaveStep::Write { bytes, .. } => {
                s.saved(bytes.clone());
                bytes
            }
            SaveStep::Conflicts { .. } => panic!("unexpected conflicts"),
        }
    }

    #[test]
    fn saves_and_merges_changes_from_another_device() {
        let dir = tempdir();
        let root = Some(dir.to_string_lossy().into_owned());
        let a = Session::create("Family".into(), root.clone());
        let me = a.start_person().unwrap();
        a.set_text(me.clone(), TextField::Given, "Jane".into())
            .unwrap();
        assert!(a.history().unsaved);
        let v1 = write(&a, Vec::new());
        assert!(!a.history().unsaved);
        assert_eq!(a.sync_with(v1.clone()).unwrap(), SyncResult::UpToDate);

        // Another device opens the same file and adds a father.
        let b = Session::open(v1.clone(), None).unwrap();
        b.add_relative(me.clone(), NewRelative::Father).unwrap();
        let v2 = write(&b, v1.clone());

        // This device changed something else meanwhile; saving merges both.
        a.set_text(me.clone(), TextField::Surname, "Hale".into())
            .unwrap();
        let SaveStep::Write { bytes, merged } = a.prepare_save(v2.clone(), "s".into()).unwrap()
        else {
            panic!("expected a write");
        };
        assert!(merged);
        a.saved(bytes.clone());
        let d = a.details(me.clone()).unwrap();
        assert_eq!(d.name, "Jane Hale");
        assert_eq!(d.parent_sets.len(), 1);
        // The replaced version was kept as a backup.
        assert!(std::fs::read_dir(dir.join("backups")).unwrap().count() > 0);

        // Both change the same field: nothing is saved until the user picks.
        let c = Session::open(bytes.clone(), None).unwrap();
        c.set_text(me.clone(), TextField::Given, "Janet".into())
            .unwrap();
        let v3 = write(&c, bytes);
        a.set_text(me.clone(), TextField::Given, "Jenny".into())
            .unwrap();
        let SaveStep::Conflicts { conflicts } = a.prepare_save(v3.clone(), "s".into()).unwrap()
        else {
            panic!("expected conflicts");
        };
        assert_eq!(conflicts.len(), 1);
        assert_eq!(
            (conflicts[0].ours.as_str(), conflicts[0].theirs.as_str()),
            ("Jenny", "Janet")
        );
        a.resolve(vec![true]).unwrap();
        assert_eq!(a.details(me.clone()).unwrap().name, "Janet Hale");
        write(&a, v3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_another_tree() {
        let a = Session::create("A".into(), None);
        let b = Session::create("B".into(), None);
        let SaveStep::Write { bytes, .. } = b.prepare_save(Vec::new(), "s".into()).unwrap() else {
            panic!()
        };
        assert!(matches!(
            a.sync_with(bytes),
            Err(BloodlineError::File { .. })
        ));
    }

    fn tempdir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "bloodline-ffi-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
