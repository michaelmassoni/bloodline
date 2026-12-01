//! Merging two versions of a tree that were edited separately (another device, a sync
//! conflict copy). See `docs/format.md` ("Merging").
//!
//! The merge works on the JSON form of the tree, so every record type (and keys this version
//! doesn't know) merges the same way: per record, then per field. With a base (the version both
//! sides started from) it is a three-way merge: a change made on only one side wins, and only
//! the same field changed differently on both sides is a conflict. Without a base, the side
//! that changed a record more recently wins and every difference is listed for review.

use serde_json::{Map, Value};

use crate::file::{Document, FileError, tree_from_json, tree_to_json};
use crate::model::{Id, Tree};
use crate::validate::{Issue, validate};

/// Which version a conflict currently uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Ours,
    Theirs,
}

/// A field both sides changed differently, or a record deleted on one side and edited on the
/// other (then `path` is empty).
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    /// `people`, `partnerships`, `parentSets`, `fields`, `media`, or `""` for tree-level keys.
    pub collection: String,
    pub id: Option<Id>,
    /// The key path inside the record (or tree), e.g. `["birth", "date"]`.
    pub path: Vec<String>,
    /// `None` means absent (or, for a whole record, deleted).
    pub ours: Option<Value>,
    pub theirs: Option<Value>,
    /// The version the merged tree currently holds.
    pub pick: Pick,
}

#[derive(Debug)]
pub struct Merged {
    /// The merged tree, using each conflict's current `pick`.
    pub tree: Tree,
    pub conflicts: Vec<Conflict>,
    /// Problems in the merged tree, for the user to fix (never repaired silently).
    pub issues: Vec<Issue>,
}

#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    #[error("these are different family trees, so they can't be merged")]
    DifferentTrees,
    #[error(transparent)]
    File(#[from] FileError),
}

const COLLECTIONS: [&str; 5] = ["fields", "people", "partnerships", "parentSets", "media"];

fn deleted(v: &Value) -> bool {
    v.get("deleted") == Some(&Value::Bool(true))
}

fn modified(v: &Value) -> &str {
    v.get("modified").and_then(Value::as_str).unwrap_or("")
}

struct Ctx<'a> {
    collection: &'a str,
    id: Option<Id>,
    /// Without a base, which side wins a differing field.
    newer: Pick,
    conflicts: &'a mut Vec<Conflict>,
}

impl Ctx<'_> {
    fn conflict(
        &mut self,
        path: &[String],
        ours: Option<&Value>,
        theirs: Option<&Value>,
        pick: Pick,
    ) {
        self.conflicts.push(Conflict {
            collection: self.collection.to_owned(),
            id: self.id,
            path: path.to_vec(),
            ours: ours.cloned(),
            theirs: theirs.cloned(),
            pick,
        });
    }
}

/// Merges one key's values. Returns the merged value (`None` = absent).
fn merge_value(
    ctx: &mut Ctx,
    path: &mut Vec<String>,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    have_base: bool,
) -> Option<Value> {
    if ours == theirs {
        return ours.cloned();
    }
    if have_base {
        if ours == base {
            return theirs.cloned();
        }
        if theirs == base {
            return ours.cloned();
        }
    }
    // Both changed: merge objects key by key, otherwise it's a conflict.
    if let (Some(Value::Object(o)), Some(Value::Object(t))) = (ours, theirs) {
        let b = base.and_then(Value::as_object);
        return Some(Value::Object(merge_object(ctx, path, b, o, t, have_base)));
    }
    let pick = if have_base { Pick::Ours } else { ctx.newer };
    ctx.conflict(path, ours, theirs, pick);
    match pick {
        Pick::Ours => ours.cloned(),
        Pick::Theirs => theirs.cloned(),
    }
}

fn merge_object(
    ctx: &mut Ctx,
    path: &mut Vec<String>,
    base: Option<&Map<String, Value>>,
    ours: &Map<String, Value>,
    theirs: &Map<String, Value>,
    have_base: bool,
) -> Map<String, Value> {
    let mut keys: Vec<&String> = ours.keys().chain(theirs.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut out = Map::new();
    for key in keys {
        // Record metadata is bookkeeping, not content: keep the latest change time.
        if path.is_empty() && key == "modified" {
            let m = [ours.get(key), theirs.get(key)]
                .into_iter()
                .flatten()
                .max_by_key(|v| v.as_str().unwrap_or("").to_owned());
            if let Some(m) = m {
                out.insert(key.clone(), m.clone());
            }
            continue;
        }
        if path.is_empty() && key == "created" {
            if let Some(c) = ours.get(key).or(theirs.get(key)) {
                out.insert(key.clone(), c.clone());
            }
            continue;
        }
        path.push(key.clone());
        let b = base.and_then(|b| b.get(key));
        if let Some(v) = merge_value(ctx, path, b, ours.get(key), theirs.get(key), have_base) {
            out.insert(key.clone(), v);
        }
        path.pop();
    }
    out
}

/// Merges one record (a person, partnership …).
fn merge_record(
    ctx: &mut Ctx,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    have_base: bool,
) -> Option<Value> {
    let (o, t) = match (ours, theirs) {
        (None, None) => return None,
        // Present on one side only: added there (or long-deleted tombstone pruned here).
        (Some(v), None) | (None, Some(v)) => return Some(v.clone()),
        (Some(o), Some(t)) => (o, t),
    };
    if o == t {
        return Some(o.clone());
    }
    let base = base.filter(|_| have_base);
    if let Some(b) = base {
        if o == b {
            return Some(t.clone());
        }
        if t == b {
            return Some(o.clone());
        }
    }
    ctx.newer = if modified(t) > modified(o) {
        Pick::Theirs
    } else {
        Pick::Ours
    };
    match (deleted(o), deleted(t)) {
        (true, true) => Some(if ctx.newer == Pick::Theirs { t } else { o }.clone()),
        // Deleted on one side, edited on the other: keep the edited record unless the user
        // chooses otherwise (losing an edit is worse than keeping a record).
        (true, false) | (false, true) => {
            let pick = if deleted(o) { Pick::Theirs } else { Pick::Ours };
            ctx.conflict(&[], Some(o), Some(t), pick);
            Some(if pick == Pick::Theirs { t } else { o }.clone())
        }
        (false, false) => {
            let mut path = Vec::new();
            match (o, t) {
                (Value::Object(om), Value::Object(tm)) => Some(Value::Object(merge_object(
                    ctx,
                    &mut path,
                    base.and_then(Value::as_object),
                    om,
                    tm,
                    base.is_some(),
                ))),
                _ => merge_value(ctx, &mut path, base, Some(o), Some(t), base.is_some()),
            }
        }
    }
}

fn to_value(tree: &Tree) -> Value {
    serde_json::from_str(&tree_to_json(tree)).expect("tree JSON is valid")
}

fn from_value(v: &Value) -> Result<Tree, MergeError> {
    let json = serde_json::to_string(v).expect("a value serialises");
    Ok(tree_from_json(&json)?.0)
}

/// Merges `theirs` into `ours`. `base` is the version both started from, when known.
pub fn merge(base: Option<&Tree>, ours: &Tree, theirs: &Tree) -> Result<Merged, MergeError> {
    if ours.id != theirs.id {
        return Err(MergeError::DifferentTrees);
    }
    let base = base.filter(|b| b.id == ours.id).map(to_value);
    let (o, t) = (to_value(ours), to_value(theirs));
    let empty = Map::new();
    let obj = |v: &Value| v.as_object().cloned().unwrap_or_default();
    let (om, tm) = (obj(&o), obj(&t));
    let bm = base.as_ref().map(obj);
    let have_base = bm.is_some();
    let mut conflicts = Vec::new();
    let mut out = Map::new();

    let mut keys: Vec<&String> = om.keys().chain(tm.keys()).collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let bv = bm.as_ref().and_then(|b| b.get(key));
        if COLLECTIONS.contains(&key.as_str()) {
            let (oc, tc) = (
                om.get(key).and_then(Value::as_object).unwrap_or(&empty),
                tm.get(key).and_then(Value::as_object).unwrap_or(&empty),
            );
            let bc = bv.and_then(Value::as_object);
            let mut ids: Vec<&String> = oc.keys().chain(tc.keys()).collect();
            ids.sort();
            ids.dedup();
            let mut records = Map::new();
            for id in ids {
                let mut ctx = Ctx {
                    collection: key,
                    id: id.parse().ok(),
                    newer: Pick::Ours,
                    conflicts: &mut conflicts,
                };
                let b = bc.and_then(|c| c.get(id));
                if let Some(r) = merge_record(&mut ctx, b, oc.get(id), tc.get(id), have_base) {
                    records.insert(id.clone(), r);
                }
            }
            if !records.is_empty() {
                out.insert(key.clone(), Value::Object(records));
            }
        } else {
            let mut ctx = Ctx {
                collection: "",
                id: None,
                newer: Pick::Ours,
                conflicts: &mut conflicts,
            };
            let mut path = vec![key.clone()];
            if let Some(v) =
                merge_value(&mut ctx, &mut path, bv, om.get(key), tm.get(key), have_base)
            {
                out.insert(key.clone(), v);
            }
        }
    }
    let tree = from_value(&Value::Object(out))?;
    let issues = validate(&tree);
    Ok(Merged {
        tree,
        conflicts,
        issues,
    })
}

/// Rebuilds the merged tree from the merge inputs with each conflict's `pick` applied.
/// (Re-running the merge keeps this simple and exact.)
pub fn apply_picks(
    base: Option<&Tree>,
    ours: &Tree,
    theirs: &Tree,
    picks: &[Conflict],
) -> Result<Merged, MergeError> {
    let mut merged = merge(base, ours, theirs)?;
    let mut value = to_value(&merged.tree);
    for c in picks {
        let chosen = match c.pick {
            Pick::Ours => &c.ours,
            Pick::Theirs => &c.theirs,
        };
        set_path(&mut value, c, chosen.clone());
    }
    merged.tree = from_value(&value)?;
    merged.issues = validate(&merged.tree);
    for (m, p) in merged.conflicts.iter_mut().zip(picks) {
        m.pick = p.pick;
    }
    Ok(merged)
}

fn set_path(root: &mut Value, c: &Conflict, value: Option<Value>) {
    let mut keys: Vec<String> = Vec::new();
    if !c.collection.is_empty() {
        keys.push(c.collection.clone());
        if let Some(id) = c.id {
            keys.push(id.to_string());
        }
    }
    keys.extend(c.path.iter().cloned());
    let Some((last, parents)) = keys.split_last() else {
        return;
    };
    let mut node = root;
    for k in parents {
        if !node.get(k).is_some_and(Value::is_object)
            && let Some(obj) = node.as_object_mut()
        {
            obj.insert(k.clone(), Value::Object(Map::new()));
        }
        node = node.get_mut(k).expect("just inserted");
    }
    if let Some(obj) = node.as_object_mut() {
        match value {
            Some(v) => {
                obj.insert(last.clone(), v);
            }
            None => {
                obj.remove(last);
            }
        }
    }
}

/// Merges the media files of two documents into one map (files are named by their record's
/// id, so the same name means the same file).
pub fn merge_media(
    ours: &Document,
    theirs: &Document,
) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut media = ours.media.clone();
    for (name, bytes) in &theirs.media {
        media.entry(name.clone()).or_insert_with(|| bytes.clone());
    }
    media
}

// ---- Describing conflicts -------------------------------------------------------------------

/// What a conflict is about and the two values, in words for the review dialog:
/// `("Mary Smith", "Birth date", "14 July 1968", "15 July 1968")`.
pub fn describe(tree: &Tree, c: &Conflict) -> (String, String, String, String) {
    let name = |id: &Id| {
        tree.people
            .get(id)
            .map(|p| p.display_name())
            .unwrap_or_else(|| "Someone".into())
    };
    let who = match (c.collection.as_str(), c.id) {
        ("people", Some(id)) => name(&id),
        ("partnerships", Some(id)) => tree
            .partnerships
            .get(&id)
            .map(|p| p.people.iter().map(name).collect::<Vec<_>>().join(" and "))
            .unwrap_or_default(),
        ("parentSets", Some(id)) => tree
            .parent_sets
            .get(&id)
            .and_then(|s| s.child)
            .map(|c| format!("Parents of {}", name(&c)))
            .unwrap_or_default(),
        ("fields", _) => "Custom field".into(),
        ("media", _) => "Photo or file".into(),
        _ => "Tree".into(),
    };
    let what = if c.path.is_empty() {
        "Deleted on one device, changed on the other".to_owned()
    } else {
        field_label(&c.path)
    };
    let show = |v: &Option<Value>| -> String {
        match v {
            None if c.path.is_empty() => "Deleted".into(),
            None => "(empty)".into(),
            Some(v) if c.path.is_empty() => {
                if deleted(v) {
                    "Deleted".into()
                } else {
                    "Kept, with changes".into()
                }
            }
            Some(Value::String(s)) if c.path.last().is_some_and(|k| k == "date") => s
                .parse::<crate::FuzzyDate>()
                .map(|d| d.to_human())
                .unwrap_or_else(|_| s.clone()),
            Some(Value::String(s)) => s.clone(),
            Some(Value::Bool(true)) => "Yes".into(),
            Some(Value::Bool(false)) => "No".into(),
            Some(other) => other.to_string(),
        }
    };
    (who, what, show(&c.ours), show(&c.theirs))
}

fn field_label(path: &[String]) -> String {
    let p: Vec<&str> = path.iter().map(String::as_str).collect();
    let words = match p.as_slice() {
        ["name", "given"] => "Given names",
        ["name", "surname"] => "Surname",
        ["name", "birthSurname"] => "Surname at birth",
        ["name", "birthGiven"] => "Given names at birth",
        ["name", "nickname"] => "Nickname",
        ["birth", "date"] => "Birth date",
        ["birth", "place"] => "Birth place",
        ["death", "date"] => "Death date",
        ["death", "place"] => "Death place",
        ["burial", "date"] => "Burial date",
        ["burial", "place"] => "Burial place",
        ["gender"] => "Gender",
        ["deceased"] => "Deceased",
        ["photo"] => "Photo",
        ["current"] => "Current partner",
        ["kind"] => "Type",
        ["parents"] => "Parents",
        ["bio", "notes"] => "Notes",
        ["bio", k] | ["contact", k] => return capitalise_words(k),
        ["events", e, "date"] => return format!("{} date", capitalise_words(e)),
        ["events", e, "place"] => return format!("{} place", capitalise_words(e)),
        _ => return capitalise_words(&p.join(" ")),
    };
    words.to_owned()
}

/// "homePhone" → "Home phone".
fn capitalise_words(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i == 0 {
            out.extend(c.to_uppercase());
        } else if c.is_uppercase() {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Clock, Editor, IdSource, Relative};
    use crate::model::Timestamp;

    /// Two editors on copies of the same starting tree, with different id ranges and clocks.
    fn fork() -> (Tree, Editor, Editor, Id) {
        let (mut e, me) = Editor::new_tree(
            "T",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        );
        let mum = e.add_relative(me, Relative::Parent, None).unwrap();
        let mut p = e.tree().people[&me].clone();
        p.name.given = "Ann".into();
        e.update_person(me, p).unwrap();
        let _ = mum;
        let base = e.tree().clone();
        let mk = |ids: u128, t: i64| {
            let mut ed = Editor::new(e.document().clone(), false);
            ed.ids = IdSource::Sequential(ids);
            ed.clock = Clock::Stepping(Timestamp::from_millis(t));
            ed
        };
        (base, mk(1000, 100_000), mk(2000, 200_000), me)
    }

    fn set(e: &mut Editor, id: Id, f: impl FnOnce(&mut crate::model::Person)) {
        let mut p = e.tree().people[&id].clone();
        f(&mut p);
        e.update_person(id, p).unwrap();
    }

    #[test]
    fn separate_edits_combine_without_conflicts() {
        let (base, mut a, mut b, me) = fork();
        set(&mut a, me, |p| p.birth.place = "Melbourne".into());
        set(&mut b, me, |p| p.name.surname = "Lee".into());
        let sis = a.add_relative(me, Relative::Sibling, None).unwrap();
        let son = b
            .add_relative(me, Relative::Child { with: None }, None)
            .unwrap();
        let m = merge(Some(&base), a.tree(), b.tree()).unwrap();
        assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
        assert!(m.issues.is_empty(), "{:?}", m.issues);
        let p = &m.tree.people[&me];
        assert_eq!(
            (p.birth.place.as_str(), p.name.surname.as_str()),
            ("Melbourne", "Lee")
        );
        assert!(m.tree.person(sis).is_some() && m.tree.person(son).is_some());
    }

    #[test]
    fn same_field_is_a_conflict_and_picks_apply() {
        let (base, mut a, mut b, me) = fork();
        set(&mut a, me, |p| {
            p.birth.date = Some("1968-07-14".parse().unwrap())
        });
        set(&mut b, me, |p| {
            p.birth.date = Some("1968-07-15".parse().unwrap())
        });
        let m = merge(Some(&base), a.tree(), b.tree()).unwrap();
        assert_eq!(m.conflicts.len(), 1);
        let c = &m.conflicts[0];
        assert_eq!(c.path, ["birth", "date"]);
        assert_eq!(
            m.tree.people[&me].birth.date.unwrap().to_string(),
            "1968-07-14",
            "ours by default"
        );
        let (who, what, ours, theirs) = describe(&m.tree, c);
        assert_eq!((who.as_str(), what.as_str()), ("Ann", "Birth date"));
        assert_eq!(
            (ours.as_str(), theirs.as_str()),
            ("14 July 1968", "15 July 1968")
        );
        let mut picks = m.conflicts.clone();
        picks[0].pick = Pick::Theirs;
        let m2 = apply_picks(Some(&base), a.tree(), b.tree(), &picks).unwrap();
        assert_eq!(
            m2.tree.people[&me].birth.date.unwrap().to_string(),
            "1968-07-15"
        );
    }

    #[test]
    fn delete_against_edit_keeps_the_edit() {
        let (base, mut a, mut b, me) = fork();
        let mum = a.tree().parent_sets_of(me)[0].1.parents[0];
        a.delete_person(mum).unwrap();
        set(&mut b, mum, |p| p.name.given = "Mum".into());
        let m = merge(Some(&base), a.tree(), b.tree()).unwrap();
        assert!(
            m.conflicts
                .iter()
                .any(|c| c.path.is_empty() && c.pick == Pick::Theirs)
        );
        assert_eq!(
            m.tree.person(mum).map(|p| p.name.given.as_str()),
            Some("Mum")
        );
    }

    #[test]
    fn deletes_on_one_side_apply() {
        let (base, mut a, b, me) = fork();
        let mum = a.tree().parent_sets_of(me)[0].1.parents[0];
        a.delete_person(mum).unwrap();
        let m = merge(Some(&base), a.tree(), b.tree()).unwrap();
        assert!(m.conflicts.is_empty());
        assert!(m.tree.person(mum).is_none());
        assert!(m.issues.is_empty(), "{:?}", m.issues);
    }

    #[test]
    fn without_a_base_newer_wins_and_differences_are_listed() {
        let (_, mut a, mut b, me) = fork();
        set(&mut a, me, |p| p.name.nickname = "A".into());
        set(&mut b, me, |p| p.name.nickname = "B".into()); // b's clock is later
        let m = merge(None, a.tree(), b.tree()).unwrap();
        assert_eq!(m.tree.people[&me].name.nickname, "B");
        assert_eq!(m.conflicts.len(), 1);
        assert_eq!(m.conflicts[0].pick, Pick::Theirs);
    }

    #[test]
    fn different_trees_refused() {
        let (_, a, _, _) = fork();
        let (other, _) = Editor::new_tree("X", IdSource::Sequential(99_999), Clock::System);
        assert!(matches!(
            merge(None, a.tree(), other.tree()),
            Err(MergeError::DifferentTrees)
        ));
    }

    #[test]
    fn merging_identical_trees_changes_nothing() {
        let (base, a, _, _) = fork();
        let m = merge(Some(&base), a.tree(), a.tree()).unwrap();
        assert_eq!(&m.tree, a.tree());
        assert!(m.conflicts.is_empty());
    }
}
