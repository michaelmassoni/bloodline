//! A read-only index of who is whose parent, child and partner, so the layout and the
//! relationship engine don't scan the whole tree for every lookup. Build one per view: it takes
//! about a millisecond for thousands of people. It dereferences to the [`Tree`], and its lookups
//! return exactly what the tree's own methods of the same names return.

use std::collections::HashMap;
use std::ops::Deref;

use crate::model::{Id, ParentSet, Partnership, Tree};

pub struct Index<'a> {
    tree: &'a Tree,
    /// Live parent sets by child, sorted by (rank, id).
    by_child: HashMap<Id, Vec<(Id, &'a ParentSet)>>,
    /// Live parent sets by each of their parents.
    by_parent: HashMap<Id, Vec<(Id, &'a ParentSet)>>,
    /// Live partnerships by each of the two people.
    by_person: HashMap<Id, Vec<(Id, &'a Partnership)>>,
}

impl<'a> Index<'a> {
    pub fn new(tree: &'a Tree) -> Self {
        let mut by_child: HashMap<Id, Vec<(Id, &ParentSet)>> = HashMap::new();
        let mut by_parent: HashMap<Id, Vec<(Id, &ParentSet)>> = HashMap::new();
        for (id, s) in tree.parent_sets.iter().filter(|(_, s)| !s.meta.deleted) {
            if let Some(child) = s.child {
                by_child.entry(child).or_default().push((*id, s));
            }
            for p in &s.parents {
                by_parent.entry(*p).or_default().push((*id, s));
            }
        }
        for sets in by_child.values_mut() {
            sets.sort_by_key(|(id, s)| (s.rank, *id));
        }
        let mut by_person: HashMap<Id, Vec<(Id, &Partnership)>> = HashMap::new();
        for (id, p) in tree.partnerships.iter().filter(|(_, p)| !p.meta.deleted) {
            for person in &p.people {
                by_person.entry(*person).or_default().push((*id, p));
            }
        }
        Self {
            tree,
            by_child,
            by_parent,
            by_person,
        }
    }

    pub fn tree(&self) -> &'a Tree {
        self.tree
    }

    /// Live parent sets of a child, by rank.
    pub fn parent_sets_of(&self, child: Id) -> Vec<(Id, &'a ParentSet)> {
        self.by_child.get(&child).cloned().unwrap_or_default()
    }

    /// Live parent sets in which `parent` is a parent.
    pub fn child_sets_of(&self, parent: Id) -> Vec<(Id, &'a ParentSet)> {
        self.by_parent.get(&parent).cloned().unwrap_or_default()
    }

    /// Live partnerships involving `person`.
    pub fn partnerships_of(&self, person: Id) -> Vec<(Id, &'a Partnership)> {
        self.by_person.get(&person).cloned().unwrap_or_default()
    }

    /// The live partnership between two people, if any.
    pub fn partnership_between(&self, a: Id, b: Id) -> Option<(Id, &'a Partnership)> {
        self.by_person
            .get(&a)?
            .iter()
            .find(|(_, p)| p.other(a) == Some(b))
            .copied()
    }
}

impl Deref for Index<'_> {
    type Target = Tree;

    fn deref(&self) -> &Tree {
        self.tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Clock, Editor, IdSource, Relative};
    use crate::model::Timestamp;

    #[test]
    fn matches_the_tree_lookups() {
        let (mut e, me) = Editor::new_tree(
            "T",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        );
        let mum = e.add_relative(me, Relative::Parent, None).unwrap();
        let dad = e.add_relative(me, Relative::Parent, None).unwrap();
        let sib = e.add_relative(me, Relative::Sibling, None).unwrap();
        let wife = e
            .add_relative(me, Relative::Partner { current: true }, None)
            .unwrap();
        let ex = e
            .add_relative(me, Relative::Partner { current: false }, None)
            .unwrap();
        e.delete_person(ex).unwrap();
        let t = e.tree();
        let idx = Index::new(t);
        for p in [me, mum, dad, sib, wife, ex] {
            assert_eq!(idx.parent_sets_of(p), t.parent_sets_of(p));
            let mut a = idx.child_sets_of(p);
            let mut b = t.child_sets_of(p);
            a.sort_by_key(|(id, _)| *id);
            b.sort_by_key(|(id, _)| *id);
            assert_eq!(a, b);
            assert_eq!(idx.partnerships_of(p), t.partnerships_of(p));
            assert_eq!(idx.partnership_between(me, p), t.partnership_between(me, p));
        }
    }
}
