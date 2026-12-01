//! Invariant checks. Problems are reported for the user to fix, never repaired silently.

use std::collections::BTreeMap;
use std::fmt;

use crate::model::{Id, Tree};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    /// A partnership that doesn't have exactly two different, existing people.
    BadPartnership(Id),
    /// Two live partnership records for the same pair.
    DuplicatePartnership(Id, Id),
    /// A parent set whose child or a parent doesn't exist, or with no or more than two parents.
    BadParentSet(Id),
    /// A person listed as their own parent.
    OwnParent(Id),
    /// A child with more than three parent sets, or two sets sharing a rank.
    BadRanks(Id),
    /// A dangling photo, media person or custom-field reference on this record.
    DanglingReference(Id),
    BadMediaPath(Id),
    MissingMediaFile(Id),
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Issue::BadPartnership(id) => write!(f, "partnership {id} doesn't join two people"),
            Issue::DuplicatePartnership(a, b) => {
                write!(f, "partnerships {a} and {b} join the same two people")
            }
            Issue::BadParentSet(id) => write!(f, "parent set {id} refers to missing people"),
            Issue::OwnParent(id) => write!(f, "person {id} is listed as their own parent"),
            Issue::BadRanks(id) => write!(f, "person {id} has conflicting parent sets"),
            Issue::DanglingReference(id) => write!(f, "record {id} refers to something missing"),
            Issue::BadMediaPath(id) => write!(f, "media {id} has an unsafe file name"),
            Issue::MissingMediaFile(id) => write!(f, "media {id} is missing its file"),
        }
    }
}

pub fn validate(tree: &Tree) -> Vec<Issue> {
    let mut issues = Vec::new();
    let alive = |id: &Id| tree.person(*id).is_some();

    let mut pairs: BTreeMap<(Id, Id), Id> = BTreeMap::new();
    for (id, p) in tree.partnerships.iter().filter(|(_, p)| !p.meta.deleted) {
        match p.people.as_slice() {
            [a, b] if a != b && alive(a) && alive(b) => {
                let key = if a < b { (*a, *b) } else { (*b, *a) };
                if let Some(first) = pairs.insert(key, *id) {
                    issues.push(Issue::DuplicatePartnership(first, *id));
                }
            }
            _ => issues.push(Issue::BadPartnership(*id)),
        }
    }

    let mut ranks: BTreeMap<Id, Vec<u8>> = BTreeMap::new();
    for (id, s) in tree.parent_sets.iter().filter(|(_, s)| !s.meta.deleted) {
        let Some(child) = s.child.filter(alive) else {
            issues.push(Issue::BadParentSet(*id));
            continue;
        };
        if s.parents.is_empty() || s.parents.len() > 2 || !s.parents.iter().all(alive) {
            issues.push(Issue::BadParentSet(*id));
        }
        if s.parents.contains(&child) {
            issues.push(Issue::OwnParent(child));
        }
        ranks.entry(child).or_default().push(s.rank);
    }
    for (child, mut r) in ranks {
        r.sort_unstable();
        let unique = r.windows(2).all(|w| w[0] != w[1]);
        if r.len() > 3 || !unique || r.iter().any(|&x| !(1..=3).contains(&x)) {
            issues.push(Issue::BadRanks(child));
        }
    }

    for (id, person) in tree.living_people() {
        let bad_photo = person
            .photo
            .is_some_and(|m| tree.media.get(&m).is_none_or(|m| m.meta.deleted));
        let bad_field = person.custom.keys().any(|f| !tree.fields.contains_key(f));
        if bad_photo || bad_field {
            issues.push(Issue::DanglingReference(*id));
        }
    }
    for (id, m) in tree.media.iter().filter(|(_, m)| !m.meta.deleted) {
        if !m.people.iter().all(alive) {
            issues.push(Issue::DanglingReference(*id));
        }
    }
    issues
}
