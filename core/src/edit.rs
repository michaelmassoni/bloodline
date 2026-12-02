//! Edit commands with undo and redo.
//!
//! Both apps change a tree only through [`Editor`]. Each command runs as one transaction that
//! records every record's state before and after, so undo and redo restore it exactly (including
//! `modified` timestamps), and the apps share one set of editing rules.

use std::collections::BTreeMap;

use uuid::Uuid;

use crate::file::Document;
use crate::model::{
    CustomField, Gender, Id, Media, Meta, ParentKind, ParentSet, Partnership, Person, Record,
    Settings, Timestamp, Tree, sorted,
};

const MAX_UNDO: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("no such person")]
    NoSuchPerson,
    #[error("no such record")]
    NoSuchRecord,
    #[error("this person already has two parents")]
    TooManyParents,
    #[error("add a parent first, so the sibling has someone in common")]
    NoParents,
    #[error("a parent set holds one or two parents")]
    BadParentCount,
    #[error("a person can't be their own parent or partner")]
    SelfReference,
    #[error("parent set rank must be 1, 2 or 3")]
    BadRank,
    #[error("these two people are already partners")]
    AlreadyPartners,
    #[error("the file is read-only")]
    ReadOnly,
    #[error("that would make someone their own ancestor")]
    OwnAncestor,
    #[error("there is no sibling on that side to swap with")]
    NoSiblingThere,
    #[error("their birth dates already decide the order")]
    OrderSetByDates,
}

/// Where new ids come from: random UUIDv7s normally, sequential ones in tests.
#[derive(Debug, Clone)]
pub enum IdSource {
    Random,
    Sequential(u128),
}

impl IdSource {
    pub fn new_id(&mut self) -> Id {
        match self {
            IdSource::Random => Uuid::now_v7(),
            IdSource::Sequential(n) => {
                *n += 1;
                Uuid::from_u128(*n)
            }
        }
    }
}

/// Where timestamps come from: the system clock normally, a fixed or stepping one in tests.
#[derive(Debug, Clone)]
pub enum Clock {
    System,
    /// Starts at the given time and advances one second per edit.
    Stepping(Timestamp),
}

impl Clock {
    fn now(&mut self) -> Timestamp {
        match self {
            Clock::System => Timestamp::now(),
            Clock::Stepping(t) => {
                *t = Timestamp::from_millis(t.as_millis() + 1000);
                *t
            }
        }
    }
}

// ---- Changes --------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Change {
    Person(Id, Box<(Option<Person>, Option<Person>)>),
    Partnership(Id, Box<(Option<Partnership>, Option<Partnership>)>),
    ParentSet(Id, Box<(Option<ParentSet>, Option<ParentSet>)>),
    Field(Id, Box<(Option<CustomField>, Option<CustomField>)>),
    Media(Id, Box<(Option<Media>, Option<Media>)>),
    Settings(Box<Settings>, Box<Settings>),
}

/// A record type stored in one of the tree's collections.
trait Stored: Record {
    fn map(tree: &mut Tree) -> &mut BTreeMap<Id, Self>;
    fn change(id: Id, before: Option<Self>, after: Option<Self>) -> Change;
}

macro_rules! stored {
    ($t:ty, $field:ident, $variant:ident) => {
        impl Stored for $t {
            fn map(tree: &mut Tree) -> &mut BTreeMap<Id, Self> {
                &mut tree.$field
            }
            fn change(id: Id, before: Option<Self>, after: Option<Self>) -> Change {
                Change::$variant(id, Box::new((before, after)))
            }
        }
    };
}
stored!(Person, people, Person);
stored!(Partnership, partnerships, Partnership);
stored!(ParentSet, parent_sets, ParentSet);
stored!(CustomField, fields, Field);
stored!(Media, media, Media);

fn set<T: Stored>(tree: &mut Tree, id: Id, value: Option<T>) {
    match value {
        Some(v) => {
            T::map(tree).insert(id, v);
        }
        None => {
            T::map(tree).remove(&id);
        }
    }
}

impl Change {
    fn apply(&self, tree: &mut Tree, forward: bool) {
        macro_rules! pick {
            ($id:expr, $b:expr, $a:expr) => {
                set(tree, *$id, if forward { $a.clone() } else { $b.clone() })
            };
        }
        match self {
            Change::Person(id, d) => pick!(id, d.0, d.1),
            Change::Partnership(id, d) => pick!(id, d.0, d.1),
            Change::ParentSet(id, d) => pick!(id, d.0, d.1),
            Change::Field(id, d) => pick!(id, d.0, d.1),
            Change::Media(id, d) => pick!(id, d.0, d.1),
            Change::Settings(b, a) => {
                tree.settings = if forward {
                    (**a).clone()
                } else {
                    (**b).clone()
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ChangeSet {
    seq: u64,
    label: &'static str,
    changes: Vec<Change>,
}

/// One command in progress: applies changes to the tree as it goes and records them.
struct Txn<'a> {
    tree: &'a mut Tree,
    now: Timestamp,
    ids: &'a mut IdSource,
    changes: Vec<Change>,
}

impl Txn<'_> {
    fn new_id(&mut self) -> Id {
        self.ids.new_id()
    }

    /// Stores a record, stamping `modified` (and `created` for a new one).
    fn put<T: Stored>(&mut self, id: Id, mut value: T) {
        let before = T::map(self.tree).get(&id).cloned();
        let deleted = value.meta().deleted;
        // Compare content only: the caller's metadata is replaced either way.
        if let Some(b) = &before {
            *value.meta_mut() = Meta {
                deleted,
                ..b.meta().clone()
            };
            if *b == value {
                return;
            }
        }
        *value.meta_mut() = Meta {
            created: before.as_ref().map_or(self.now, |b| b.meta().created),
            modified: self.now,
            deleted,
        };
        T::map(self.tree).insert(id, value.clone());
        self.changes.push(T::change(id, before, Some(value)));
    }

    /// Sets a record exactly as given (or removes it), without touching its timestamps.
    fn raw<T: Stored>(&mut self, id: Id, value: Option<T>) {
        let before = T::map(self.tree).get(&id).cloned();
        if before == value {
            return;
        }
        set(self.tree, id, value.clone());
        self.changes.push(T::change(id, before, value));
    }

    /// Makes one collection match `new` exactly.
    fn raw_all<T: Stored>(&mut self, new: &BTreeMap<Id, T>) {
        let mut ids: Vec<Id> = T::map(self.tree)
            .keys()
            .chain(new.keys())
            .copied()
            .collect();
        ids.sort();
        ids.dedup();
        for id in ids {
            self.raw(id, new.get(&id).cloned());
        }
    }

    fn delete<T: Stored>(&mut self, id: Id) {
        if let Some(existing) = T::map(self.tree).get(&id).filter(|r| !r.is_deleted()) {
            let t = existing.tombstone(self.now);
            self.put(id, t);
        }
    }

    fn settings(&mut self, settings: Settings) {
        if self.tree.settings != settings {
            let before = std::mem::replace(&mut self.tree.settings, settings.clone());
            self.changes
                .push(Change::Settings(Box::new(before), Box::new(settings)));
        }
    }

    fn new_person(&mut self, gender: Option<Gender>) -> Id {
        self.new_person_named(gender, "")
    }

    /// A new person with only a gender and (possibly empty) surname.
    fn new_person_named(&mut self, gender: Option<Gender>, surname: &str) -> Id {
        let id = self.new_id();
        let mut person = Person {
            gender,
            ..Person::default()
        };
        person.name.surname = surname.to_owned();
        self.put(id, person);
        id
    }

    fn new_parent_set(&mut self, child: Id, parents: Vec<Id>, kind: ParentKind, rank: u8) -> Id {
        let id = self.new_id();
        let set = ParentSet {
            child: Some(child),
            parents: sorted(parents),
            kind: (kind != ParentKind::Biological).then_some(kind),
            rank,
            ..ParentSet::default()
        };
        self.put(id, set);
        id
    }

    fn new_partnership(&mut self, a: Id, b: Id, current: bool) -> Id {
        let id = self.new_id();
        let p = Partnership {
            people: sorted(vec![a, b]),
            current,
            ..Partnership::default()
        };
        self.put(id, p);
        id
    }
}

// ---- Editor ---------------------------------------------------------------------------------

/// The relative to add with [`Editor::add_relative`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relative {
    Parent,
    /// A current partner, or a former one with `current: false`.
    Partner {
        current: bool,
    },
    /// A child, optionally with a co-parent (who should be a partner of the person).
    Child {
        with: Option<Id>,
    },
    Sibling,
}

/// An open document plus its undo history.
pub struct Editor {
    document: Document,
    read_only: bool,
    undo: Vec<ChangeSet>,
    redo: Vec<ChangeSet>,
    next_seq: u64,
    saved_seq: u64,
    pub ids: IdSource,
    pub clock: Clock,
}

impl Editor {
    pub fn new(document: Document, read_only: bool) -> Self {
        Self {
            document,
            read_only,
            undo: Vec::new(),
            redo: Vec::new(),
            next_seq: 1,
            saved_seq: 0,
            ids: IdSource::Random,
            clock: Clock::System,
        }
    }

    /// A new, empty tree with one unnamed person who is the default focus and "me".
    pub fn new_tree(name: &str, mut ids: IdSource, mut clock: Clock) -> (Self, Id) {
        let now = clock.now();
        let mut tree = Tree::new(ids.new_id(), name, now);
        let me = ids.new_id();
        tree.people.insert(
            me,
            Person {
                meta: Meta::new(now),
                ..Person::default()
            },
        );
        tree.settings.default_focus = Some(me);
        tree.settings.me = Some(me);
        let mut editor = Self::new(
            Document {
                tree,
                media: BTreeMap::new(),
            },
            false,
        );
        editor.ids = ids;
        editor.clock = clock;
        (editor, me)
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn tree(&self) -> &Tree {
        &self.document.tree
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// True when there are changes since the last [`Editor::mark_saved`].
    pub fn is_dirty(&self) -> bool {
        self.undo.last().map_or(0, |c| c.seq) != self.saved_seq
    }

    pub fn mark_saved(&mut self) {
        self.saved_seq = self.undo.last().map_or(0, |c| c.seq);
    }

    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo.last().map(|c| c.label)
    }

    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo.last().map(|c| c.label)
    }

    pub fn undo(&mut self) -> Option<&'static str> {
        let set = self.undo.pop()?;
        for change in set.changes.iter().rev() {
            change.apply(&mut self.document.tree, false);
        }
        let label = set.label;
        self.redo.push(set);
        Some(label)
    }

    pub fn redo(&mut self) -> Option<&'static str> {
        let set = self.redo.pop()?;
        for change in &set.changes {
            change.apply(&mut self.document.tree, true);
        }
        let label = set.label;
        self.undo.push(set);
        Some(label)
    }

    /// Runs one command as a transaction. On error, every change it made is rolled back.
    fn run<T>(
        &mut self,
        label: &'static str,
        f: impl FnOnce(&mut Txn) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        let now = self.clock.now();
        let mut txn = Txn {
            tree: &mut self.document.tree,
            now,
            ids: &mut self.ids,
            changes: Vec::new(),
        };
        let result = f(&mut txn);
        let changes = std::mem::take(&mut txn.changes);
        match result {
            Err(e) => {
                for change in changes.iter().rev() {
                    change.apply(&mut self.document.tree, false);
                }
                Err(e)
            }
            Ok(value) => {
                if !changes.is_empty() {
                    self.undo.push(ChangeSet {
                        seq: self.next_seq,
                        label,
                        changes,
                    });
                    self.next_seq += 1;
                    self.redo.clear();
                    if self.undo.len() > MAX_UNDO {
                        self.undo.remove(0);
                    }
                }
                Ok(value)
            }
        }
    }

    fn require(&self, person: Id) -> Result<(), EditError> {
        self.tree()
            .person(person)
            .map(|_| ())
            .ok_or(EditError::NoSuchPerson)
    }

    // ---- People ---------------------------------------------------------------------------

    /// Adds a person with no relatives (for example, the start of a new branch).
    pub fn add_person(&mut self, gender: Option<Gender>) -> Result<Id, EditError> {
        self.run("Add person", |t| Ok(t.new_person(gender)))
    }

    /// Replaces a person's details. Record metadata is managed by the editor.
    pub fn update_person(&mut self, id: Id, person: Person) -> Result<(), EditError> {
        self.require(id)?;
        self.run("Edit person", |t| {
            t.put(id, person);
            Ok(())
        })
    }

    /// Adds a new, unnamed relative of `of` and returns their id.
    pub fn add_relative(
        &mut self,
        of: Id,
        relative: Relative,
        gender: Option<Gender>,
    ) -> Result<Id, EditError> {
        self.add_relative_named(of, relative, gender, String::new())
    }

    /// What the apps' Add buttons do: [`Editor::add_relative`] with the family's defaults, as
    /// one undo step.
    /// - A new child is also the child of the person's current partner, when there is exactly one.
    /// - New relatives take the family surname: a child the person's surname, a sibling or a
    ///   father the person's birth surname.
    pub fn add_family_member(
        &mut self,
        of: Id,
        relative: Relative,
        gender: Option<Gender>,
    ) -> Result<Id, EditError> {
        let p = self.tree().person(of).ok_or(EditError::NoSuchPerson)?;
        let birth = if p.name.birth_surname.is_empty() {
            &p.name.surname
        } else {
            &p.name.birth_surname
        };
        let surname = match relative {
            Relative::Child { .. } => p.name.surname.clone(),
            Relative::Sibling => birth.clone(),
            Relative::Parent if gender == Some(Gender::Male) => birth.clone(),
            _ => String::new(),
        };
        let relative = match relative {
            Relative::Child { with: None } => {
                let current: Vec<Id> = self
                    .tree()
                    .partnerships_of(of)
                    .into_iter()
                    .filter(|(_, p)| p.current)
                    .filter_map(|(_, p)| p.other(of))
                    .collect();
                Relative::Child {
                    with: (current.len() == 1).then(|| current[0]),
                }
            }
            r => r,
        };
        self.add_relative_named(of, relative, gender, surname)
    }

    /// Makes someone already in the tree a parent of `child` ("Existing parent…"): they join
    /// the child's first parents, keeping that set's kind.
    pub fn add_existing_parent(&mut self, child: Id, parent: Id) -> Result<(), EditError> {
        let (mut parents, kind, description) = self
            .tree()
            .parent_sets_of(child)
            .into_iter()
            .find(|(_, s)| s.rank == 1)
            .map(|(_, s)| (s.parents.clone(), s.kind(), s.kind_description.clone()))
            .unwrap_or((Vec::new(), ParentKind::Biological, String::new()));
        if parents.contains(&parent) {
            return Ok(());
        }
        parents.push(parent);
        self.set_parents(child, 1, parents, kind, description)
    }

    fn add_relative_named(
        &mut self,
        of: Id,
        relative: Relative,
        gender: Option<Gender>,
        surname: String,
    ) -> Result<Id, EditError> {
        self.require(of)?;
        match relative {
            Relative::Parent => self.run("Add parent", |t| {
                let primary = t
                    .tree
                    .parent_sets_of(of)
                    .into_iter()
                    .find(|(_, s)| s.rank == 1);
                match primary.map(|(id, s)| (id, s.clone())) {
                    Some((_, s)) if s.parents.len() >= 2 => Err(EditError::TooManyParents),
                    Some((set_id, mut s)) => {
                        let parent = t.new_person_named(gender, &surname);
                        let other = s.parents.first().copied();
                        s.parents = sorted([s.parents, vec![parent]].concat());
                        t.put(set_id, s);
                        // Two parents of the same child are partners unless the user says otherwise.
                        if let Some(other) = other
                            && t.tree.partnership_between(other, parent).is_none()
                        {
                            t.new_partnership(other, parent, true);
                        }
                        Ok(parent)
                    }
                    None => {
                        let parent = t.new_person_named(gender, &surname);
                        let rank = next_free_rank(t.tree, of).ok_or(EditError::BadRank)?;
                        t.new_parent_set(of, vec![parent], ParentKind::Biological, rank);
                        Ok(parent)
                    }
                }
            }),
            Relative::Partner { current } => self.run("Add partner", |t| {
                let partner = t.new_person_named(gender, &surname);
                t.new_partnership(of, partner, current);
                Ok(partner)
            }),
            Relative::Child { with } => {
                if let Some(w) = with {
                    self.require(w)?;
                    if w == of {
                        return Err(EditError::SelfReference);
                    }
                }
                self.run("Add child", |t| {
                    let child = t.new_person_named(gender, &surname);
                    let parents = [Some(of), with].into_iter().flatten().collect();
                    t.new_parent_set(child, parents, ParentKind::Biological, 1);
                    Ok(child)
                })
            }
            Relative::Sibling => self.run("Add sibling", |t| {
                let (_, primary) = t
                    .tree
                    .parent_sets_of(of)
                    .into_iter()
                    .find(|(_, s)| s.rank == 1)
                    .ok_or(EditError::NoParents)?;
                let (parents, kind) = (primary.parents.clone(), primary.kind());
                let sibling = t.new_person_named(gender, &surname);
                t.new_parent_set(sibling, parents, kind, 1);
                Ok(sibling)
            }),
        }
    }

    /// Deletes a person, their partnerships and the parent sets they are the child of, and
    /// removes them from parent sets where they are a parent.
    pub fn delete_person(&mut self, id: Id) -> Result<(), EditError> {
        self.require(id)?;
        self.run("Delete person", |t| {
            let partnerships: Vec<Id> =
                t.tree.partnerships_of(id).iter().map(|(p, _)| *p).collect();
            for p in partnerships {
                t.delete::<Partnership>(p);
            }
            let own_sets: Vec<Id> = t.tree.parent_sets_of(id).iter().map(|(s, _)| *s).collect();
            for set_id in own_sets {
                t.delete::<ParentSet>(set_id);
            }
            let as_parent: Vec<(Id, ParentSet)> = t
                .tree
                .child_sets_of(id)
                .into_iter()
                .map(|(i, s)| (i, s.clone()))
                .collect();
            for (set_id, mut s) in as_parent {
                s.parents.retain(|p| *p != id);
                if s.parents.is_empty() {
                    t.delete::<ParentSet>(set_id);
                } else {
                    t.put(set_id, s);
                }
            }
            let attached: Vec<(Id, Media)> = t
                .tree
                .media
                .iter()
                .filter(|(_, m)| !m.meta.deleted && m.people.contains(&id))
                .map(|(i, m)| (*i, m.clone()))
                .collect();
            for (media_id, mut m) in attached {
                m.people.retain(|p| *p != id);
                t.put(media_id, m);
            }
            let mut settings = t.tree.settings.clone();
            if settings.default_focus == Some(id) {
                settings.default_focus = None;
            }
            if settings.me == Some(id) {
                settings.me = None;
            }
            t.settings(settings);
            t.delete::<Person>(id);
            Ok(())
        })
    }

    // ---- Partnerships ---------------------------------------------------------------------

    /// Makes two existing people partners ("Add partner already on tree").
    pub fn link_partners(&mut self, a: Id, b: Id, current: bool) -> Result<Id, EditError> {
        self.require(a)?;
        self.require(b)?;
        if a == b {
            return Err(EditError::SelfReference);
        }
        if self.tree().partnership_between(a, b).is_some() {
            return Err(EditError::AlreadyPartners);
        }
        self.run("Link partners", |t| Ok(t.new_partnership(a, b, current)))
    }

    pub fn update_partnership(&mut self, id: Id, mut p: Partnership) -> Result<(), EditError> {
        let existing = self
            .tree()
            .partnerships
            .get(&id)
            .filter(|p| !p.meta.deleted)
            .ok_or(EditError::NoSuchRecord)?;
        p.people = existing.people.clone(); // who the partnership joins never changes
        self.run("Edit partnership", |t| {
            t.put(id, p);
            Ok(())
        })
    }

    pub fn delete_partnership(&mut self, id: Id) -> Result<(), EditError> {
        self.run("Remove partnership", |t| {
            t.delete::<Partnership>(id);
            Ok(())
        })
    }

    // ---- Parents --------------------------------------------------------------------------

    /// Sets a child's parent set at `rank` (1 to 3) to these one or two parents; no parents
    /// removes the set. This is the sidebar's "Set parents".
    pub fn set_parents(
        &mut self,
        child: Id,
        rank: u8,
        parents: Vec<Id>,
        kind: ParentKind,
        kind_description: String,
    ) -> Result<(), EditError> {
        self.require(child)?;
        if !(1..=3).contains(&rank) {
            return Err(EditError::BadRank);
        }
        let parents = sorted(parents);
        if parents.len() > 2 {
            return Err(EditError::BadParentCount);
        }
        if parents.contains(&child) {
            return Err(EditError::SelfReference);
        }
        for p in &parents {
            self.require(*p)?;
        }
        // A parent can't be one of the child's descendants.
        let mut stack = vec![child];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(x) = stack.pop() {
            if !seen.insert(x) {
                continue;
            }
            for (_, s) in self.tree().child_sets_of(x) {
                if let Some(c) = s.child {
                    if parents.contains(&c) {
                        return Err(EditError::OwnAncestor);
                    }
                    stack.push(c);
                }
            }
        }
        let existing = self
            .tree()
            .parent_sets_of(child)
            .into_iter()
            .find(|(_, s)| s.rank == rank)
            .map(|(id, s)| (id, s.clone()));
        self.run("Set parents", |t| {
            match (existing, parents.is_empty()) {
                (Some((id, _)), true) => t.delete::<ParentSet>(id),
                (None, true) => {}
                (Some((id, mut s)), false) => {
                    s.parents = parents;
                    s.kind = (kind != ParentKind::Biological).then_some(kind);
                    s.kind_description = kind_description;
                    t.put(id, s);
                }
                (None, false) => {
                    let id = t.new_parent_set(child, parents, kind, rank);
                    let mut s = t.tree.parent_sets[&id].clone();
                    s.kind_description = kind_description;
                    t.put(id, s);
                }
            }
            Ok(())
        })
    }

    // ---- Merging --------------------------------------------------------------------------

    /// Replaces the tree with a merged version (see [`crate::merge`]) as one undoable step.
    /// Records are taken exactly as merged; media files are added to the document.
    pub fn apply_merged(
        &mut self,
        tree: Tree,
        media: BTreeMap<String, Vec<u8>>,
    ) -> Result<(), EditError> {
        for (name, bytes) in media {
            self.document.media.entry(name).or_insert(bytes);
        }
        let name = tree.name.clone();
        self.run("Merge changes", |t| {
            t.raw_all(&tree.people);
            t.raw_all(&tree.partnerships);
            t.raw_all(&tree.parent_sets);
            t.raw_all(&tree.fields);
            t.raw_all(&tree.media);
            t.settings(tree.settings.clone());
            Ok(())
        })?;
        self.document.tree.name = name;
        Ok(())
    }

    // ---- Photos ---------------------------------------------------------------------------

    /// Sets a person's profile photo from image bytes (prepared by [`crate::photo::prepare`]).
    /// Returns the new media record's id.
    pub fn set_photo(
        &mut self,
        person: Id,
        photo: crate::photo::Prepared,
    ) -> Result<Id, EditError> {
        self.require(person)?;
        let id = self.ids.new_id();
        let file = format!("media/{id}.jpg");
        let sha256 = crate::file::sha256_hex(&photo.bytes);
        // The bytes live beside the tree; undo only needs the records, because saving writes
        // only files a live media record refers to.
        self.document.media.insert(file.clone(), photo.bytes);
        let old = self.tree().people[&person].photo;
        self.run("Change photo", |t| {
            if let Some(old) = old
                && let Some(m) = t.tree.media.get(&old).cloned()
                && m.people == vec![person]
            {
                t.delete::<Media>(old);
            }
            t.put(
                id,
                Media {
                    file,
                    mime: photo.mime.into(),
                    name: "Photo".into(),
                    people: vec![person],
                    sha256,
                    ..Media::default()
                },
            );
            let mut p = t.tree.people[&person].clone();
            p.photo = Some(id);
            t.put(person, p);
            Ok(id)
        })
    }

    /// Removes a person's profile photo (the file too, unless it is attached elsewhere).
    pub fn remove_photo(&mut self, person: Id) -> Result<(), EditError> {
        self.require(person)?;
        let Some(old) = self.tree().people[&person].photo else {
            return Ok(());
        };
        self.run("Remove photo", |t| {
            if t.tree
                .media
                .get(&old)
                .is_some_and(|m| m.people == vec![person])
            {
                t.delete::<Media>(old);
            }
            let mut p = t.tree.people[&person].clone();
            p.photo = None;
            t.put(person, p);
            Ok(())
        })
    }

    // ---- Tree-wide ------------------------------------------------------------------------

    pub fn update_settings(&mut self, settings: Settings) -> Result<(), EditError> {
        self.run("Change settings", |t| {
            t.settings(settings);
            Ok(())
        })
    }

    /// Renames a custom field.
    pub fn rename_field(&mut self, id: Id, label: String) -> Result<(), EditError> {
        let mut f = self
            .tree()
            .fields
            .get(&id)
            .filter(|f| !f.meta.deleted)
            .cloned()
            .ok_or(EditError::NoSuchRecord)?;
        f.label = label;
        self.run("Rename field", |t| {
            t.put(id, f);
            Ok(())
        })
    }

    /// Moves a person one place earlier (or later) among their siblings, for families whose
    /// birth dates aren't known. Siblings with birth dates are ordered by them instead.
    pub fn move_in_birth_order(&mut self, person: Id, earlier: bool) -> Result<(), EditError> {
        self.require(person)?;
        let order = self.tree().siblings_in_order(person);
        let at = order
            .iter()
            .position(|p| *p == person)
            .ok_or(EditError::NoSuchPerson)?;
        let other = if earlier {
            at.checked_sub(1)
        } else {
            Some(at + 1)
        }
        .and_then(|i| order.get(i).copied())
        .ok_or(EditError::NoSiblingThere)?;
        let dated = |id: Id| {
            self.tree()
                .person(id)
                .and_then(|p| p.birth.date)
                .and_then(|d| d.sort_key())
                .is_some()
        };
        if dated(person) || dated(other) {
            return Err(EditError::OrderSetByDates);
        }
        // Number the undated siblings in their current order, then swap the two.
        let undated: Vec<Id> = order.into_iter().filter(|id| !dated(*id)).collect();
        self.run("Change birth order", |t| {
            for (i, id) in undated.iter().enumerate() {
                let n = if *id == person {
                    undated.iter().position(|x| *x == other).unwrap_or(i)
                } else if *id == other {
                    undated.iter().position(|x| *x == person).unwrap_or(i)
                } else {
                    i
                };
                let mut p = t.tree.people[id].clone();
                p.birth_order = Some(n as f64 + 1.0);
                t.put(*id, p);
            }
            Ok(())
        })
    }

    /// Attaches a file (a certificate, letter, scan …) to a person. Returns the media id.
    pub fn attach_file(
        &mut self,
        person: Id,
        name: String,
        mime: String,
        bytes: Vec<u8>,
    ) -> Result<Id, EditError> {
        self.require(person)?;
        let id = self.ids.new_id();
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_lowercase())
            .filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "bin".into());
        let file = format!("media/{id}.{ext}");
        let sha256 = crate::file::sha256_hex(&bytes);
        self.document.media.insert(file.clone(), bytes);
        self.run("Attach file", |t| {
            t.put(
                id,
                Media {
                    file,
                    mime,
                    name,
                    people: vec![person],
                    sha256,
                    ..Media::default()
                },
            );
            Ok(id)
        })
    }

    /// Detaches a file from a person; a file attached to nobody else is removed.
    pub fn detach_file(&mut self, media: Id, person: Id) -> Result<(), EditError> {
        let mut m = self
            .tree()
            .media
            .get(&media)
            .filter(|m| !m.meta.deleted)
            .cloned()
            .ok_or(EditError::NoSuchRecord)?;
        self.run("Remove file", |t| {
            m.people.retain(|p| *p != person);
            if m.people.is_empty() {
                t.delete::<Media>(media);
            } else {
                t.put(media, m);
            }
            if t.tree
                .people
                .get(&person)
                .is_some_and(|p| p.photo == Some(media))
            {
                let mut p = t.tree.people[&person].clone();
                p.photo = None;
                t.put(person, p);
            }
            Ok(())
        })
    }

    /// Adds a custom field and returns its id.
    pub fn add_field(&mut self, label: String) -> Result<Id, EditError> {
        self.run("Add field", |t| {
            let order = t
                .tree
                .fields
                .values()
                .filter(|f| !f.meta.deleted)
                .filter_map(|f| f.order)
                .fold(0.0, f64::max)
                + 1.0;
            let id = t.new_id();
            t.put(
                id,
                CustomField {
                    label,
                    order: Some(order),
                    ..CustomField::default()
                },
            );
            Ok(id)
        })
    }

    /// Deletes a custom field and every person's value for it.
    pub fn delete_field(&mut self, id: Id) -> Result<(), EditError> {
        self.run("Delete field", |t| {
            let holders: Vec<(Id, Person)> = t
                .tree
                .people
                .iter()
                .filter(|(_, p)| p.custom.contains_key(&id))
                .map(|(i, p)| (*i, p.clone()))
                .collect();
            for (pid, mut p) in holders {
                p.custom.remove(&id);
                t.put(pid, p);
            }
            t.delete::<CustomField>(id);
            Ok(())
        })
    }
}

/// Whether the Add button for `relative` applies to `of`: a parent needs a free place among
/// their first parents, and a sibling needs a parent to share.
pub fn can_add(tree: &Tree, of: Id, relative: Relative) -> bool {
    let parents = tree
        .parent_sets_of(of)
        .into_iter()
        .find(|(_, s)| s.rank == 1)
        .map_or(0, |(_, s)| s.parents.len());
    match relative {
        Relative::Parent => parents < 2,
        Relative::Sibling => parents > 0,
        _ => true,
    }
}

/// People who can't be chosen as an existing partner of `person`: themselves and their
/// partners already.
pub fn not_partner_choices(tree: &Tree, person: Id) -> Vec<Id> {
    std::iter::once(person)
        .chain(
            tree.partnerships_of(person)
                .into_iter()
                .filter_map(|(_, p)| p.other(person)),
        )
        .collect()
}

/// People who can't be chosen as an existing parent of `person`: themselves and their first
/// parents already. (Choosing a descendant is refused by [`Editor::set_parents`].)
pub fn not_parent_choices(tree: &Tree, person: Id) -> Vec<Id> {
    let mut out = vec![person];
    if let Some((_, s)) = tree
        .parent_sets_of(person)
        .into_iter()
        .find(|(_, s)| s.rank == 1)
    {
        out.extend(s.parents.iter().copied());
    }
    out
}

fn next_free_rank(tree: &Tree, child: Id) -> Option<u8> {
    let used: Vec<u8> = tree
        .parent_sets_of(child)
        .iter()
        .map(|(_, s)| s.rank)
        .collect();
    (1..=3).find(|r| !used.contains(r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::validate;

    fn editor() -> (Editor, Id) {
        Editor::new_tree(
            "Test",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(1_700_000_000_000)),
        )
    }

    #[test]
    fn add_parents_makes_them_partners() {
        let (mut e, me) = editor();
        let mum = e
            .add_relative(me, Relative::Parent, Some(Gender::Female))
            .unwrap();
        let dad = e
            .add_relative(me, Relative::Parent, Some(Gender::Male))
            .unwrap();
        let sets = e.tree().parent_sets_of(me);
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].1.parents, sorted(vec![mum, dad]));
        assert_eq!(sets[0].1.rank, 1);
        let (_, p) = e.tree().partnership_between(mum, dad).unwrap();
        assert!(p.current);
        assert_eq!(
            e.add_relative(me, Relative::Parent, None),
            Err(EditError::TooManyParents)
        );
        assert!(validate(e.tree()).is_empty());
    }

    fn named(e: &mut Editor, id: Id, surname: &str, birth_surname: &str) {
        let mut p = e.tree().people[&id].clone();
        p.name.surname = surname.into();
        p.name.birth_surname = birth_surname.into();
        e.update_person(id, p).unwrap();
    }

    #[test]
    fn family_members_take_the_family_surname_in_one_step() {
        let (mut e, me) = editor();
        named(&mut e, me, "Reyes", "Hale");
        let undo_before = e.undo.len();
        let son = e
            .add_family_member(me, Relative::Child { with: None }, Some(Gender::Male))
            .unwrap();
        assert_eq!(e.undo.len(), undo_before + 1, "one undo step");
        assert_eq!(e.tree().people[&son].name.surname, "Reyes");
        assert_eq!(
            e.add_family_member(me, Relative::Sibling, Some(Gender::Female)),
            Err(EditError::NoParents)
        );
        let dad = e
            .add_family_member(me, Relative::Parent, Some(Gender::Male))
            .unwrap();
        assert_eq!(e.tree().people[&dad].name.surname, "Hale");
        let mum = e
            .add_family_member(me, Relative::Parent, Some(Gender::Female))
            .unwrap();
        assert_eq!(e.tree().people[&mum].name.surname, "");
        let sister = e
            .add_family_member(me, Relative::Sibling, Some(Gender::Female))
            .unwrap();
        assert_eq!(e.tree().people[&sister].name.surname, "Hale");
        let partner = e
            .add_family_member(me, Relative::Partner { current: true }, None)
            .unwrap();
        assert_eq!(e.tree().people[&partner].name.surname, "");
        assert_eq!(e.undo_label(), Some("Add partner"));
        e.undo();
        assert!(e.tree().person(partner).is_none());
    }

    #[test]
    fn a_new_child_shares_the_only_current_partner() {
        let (mut e, me) = editor();
        let a = e
            .add_relative(me, Relative::Partner { current: true }, None)
            .unwrap();
        let child = e
            .add_family_member(me, Relative::Child { with: None }, None)
            .unwrap();
        assert_eq!(
            e.tree().parent_sets_of(child)[0].1.parents,
            sorted(vec![me, a])
        );
        // With two current partners it can't tell, so the child has one parent.
        e.add_relative(me, Relative::Partner { current: true }, None)
            .unwrap();
        let other = e
            .add_family_member(me, Relative::Child { with: None }, None)
            .unwrap();
        assert_eq!(e.tree().parent_sets_of(other)[0].1.parents, vec![me]);
    }

    #[test]
    fn add_buttons_and_existing_people() {
        let (mut e, me) = editor();
        assert!(can_add(e.tree(), me, Relative::Parent));
        assert!(!can_add(e.tree(), me, Relative::Sibling));
        let child = e
            .add_relative(me, Relative::Child { with: None }, None)
            .unwrap();
        assert_eq!(
            e.add_existing_parent(me, child),
            Err(EditError::OwnAncestor)
        );
        let mum = e
            .add_relative(me, Relative::Parent, Some(Gender::Female))
            .unwrap();
        assert!(can_add(e.tree(), me, Relative::Sibling));
        assert_eq!(not_parent_choices(e.tree(), me), vec![me, mum]);
        let friend = e.add_person(None).unwrap();
        e.add_existing_parent(me, friend).unwrap();
        assert_eq!(
            e.tree().parent_sets_of(me)[0].1.parents,
            sorted(vec![mum, friend])
        );
        assert!(!can_add(e.tree(), me, Relative::Parent));
        assert_eq!(not_partner_choices(e.tree(), me), vec![me]);
        e.link_partners(me, friend, true).unwrap();
        assert_eq!(not_partner_choices(e.tree(), me), vec![me, friend]);
    }

    #[test]
    fn siblings_share_parents_and_kind() {
        let (mut e, me) = editor();
        assert_eq!(
            e.add_relative(me, Relative::Sibling, None),
            Err(EditError::NoParents)
        );
        assert!(!e.is_dirty(), "a failed command changes nothing");
        let mum = e.add_relative(me, Relative::Parent, None).unwrap();
        e.set_parents(me, 1, vec![mum], ParentKind::Adopted, String::new())
            .unwrap();
        let sib = e.add_relative(me, Relative::Sibling, None).unwrap();
        let (_, s) = e.tree().parent_sets_of(sib)[0];
        assert_eq!(s.parents, vec![mum]);
        assert_eq!(s.kind(), ParentKind::Adopted);
    }

    #[test]
    fn children_and_partners() {
        let (mut e, me) = editor();
        let wife = e
            .add_relative(me, Relative::Partner { current: true }, None)
            .unwrap();
        let kid = e
            .add_relative(me, Relative::Child { with: Some(wife) }, None)
            .unwrap();
        assert_eq!(
            e.tree().parent_sets_of(kid)[0].1.parents,
            sorted(vec![me, wife])
        );
        assert_eq!(
            e.link_partners(me, wife, true),
            Err(EditError::AlreadyPartners)
        );
        assert_eq!(
            e.add_relative(me, Relative::Child { with: Some(me) }, None),
            Err(EditError::SelfReference)
        );
    }

    #[test]
    fn undo_redo_restores_exactly() {
        let (mut e, me) = editor();
        let start = e.tree().clone();
        let mum = e.add_relative(me, Relative::Parent, None).unwrap();
        let mut p = e.tree().people[&mum].clone();
        p.name.given = "Ann".into();
        e.update_person(mum, p).unwrap();
        let edited = e.tree().clone();
        e.delete_person(mum).unwrap();
        assert!(e.tree().person(mum).is_none());
        assert!(e.tree().parent_sets_of(me).is_empty());

        assert_eq!(e.undo(), Some("Delete person"));
        assert_eq!(e.tree(), &edited);
        e.undo();
        e.undo();
        assert_eq!(e.tree(), &start);
        assert_eq!(e.undo(), None);
        e.redo();
        e.redo();
        assert_eq!(e.tree(), &edited);
        assert_eq!(e.redo_label(), Some("Delete person"));
    }

    #[test]
    fn modified_stamps_and_created_kept() {
        let (mut e, me) = editor();
        let created = e.tree().people[&me].meta.created;
        let mut p = e.tree().people[&me].clone();
        p.name.given = "Me".into();
        p.meta = Meta::default(); // the editor ignores whatever the caller put here
        e.update_person(me, p).unwrap();
        let meta = &e.tree().people[&me].meta;
        assert_eq!(meta.created, created);
        assert!(meta.modified > created);
    }

    #[test]
    fn unchanged_update_is_not_an_edit() {
        let (mut e, me) = editor();
        let p = e.tree().people[&me].clone();
        e.update_person(me, p).unwrap();
        assert!(!e.is_dirty());
        assert_eq!(e.undo_label(), None);
    }

    #[test]
    fn dirty_tracking() {
        let (mut e, me) = editor();
        e.add_relative(me, Relative::Parent, None).unwrap();
        assert!(e.is_dirty());
        e.mark_saved();
        assert!(!e.is_dirty());
        e.undo();
        assert!(e.is_dirty());
        e.redo();
        assert!(!e.is_dirty());
    }

    #[test]
    fn delete_person_cleans_up() {
        let (mut e, me) = editor();
        let wife = e
            .add_relative(me, Relative::Partner { current: true }, None)
            .unwrap();
        let kid = e
            .add_relative(me, Relative::Child { with: Some(wife) }, None)
            .unwrap();
        e.delete_person(me).unwrap();
        assert!(e.tree().partnerships_of(wife).is_empty());
        assert_eq!(e.tree().parent_sets_of(kid)[0].1.parents, vec![wife]);
        assert_eq!(e.tree().settings.me, None);
        assert!(validate(e.tree()).is_empty(), "{:?}", validate(e.tree()));
    }

    #[test]
    fn set_parents_ranks() {
        let (mut e, me) = editor();
        let a = e.add_person(None).unwrap();
        let b = e.add_person(None).unwrap();
        e.set_parents(me, 2, vec![a, b], ParentKind::Step, String::new())
            .unwrap();
        e.set_parents(me, 1, vec![a], ParentKind::Biological, String::new())
            .unwrap();
        assert_eq!(e.tree().parent_sets_of(me).len(), 2);
        assert_eq!(
            e.set_parents(me, 4, vec![a], ParentKind::Step, String::new()),
            Err(EditError::BadRank)
        );
        e.set_parents(me, 2, vec![], ParentKind::Step, String::new())
            .unwrap();
        assert_eq!(e.tree().parent_sets_of(me).len(), 1);
        assert!(validate(e.tree()).is_empty());
    }

    #[test]
    fn custom_fields() {
        let (mut e, me) = editor();
        let f = e.add_field("Nationality".into()).unwrap();
        let mut p = e.tree().people[&me].clone();
        p.custom.insert(f, "Australian".into());
        e.update_person(me, p).unwrap();
        e.delete_field(f).unwrap();
        assert!(e.tree().people[&me].custom.is_empty());
        assert!(validate(e.tree()).is_empty());
    }
}

#[cfg(test)]
mod photo_tests {
    use super::*;

    #[test]
    fn set_and_remove_photo_with_undo() {
        let (mut e, me) = Editor::new_tree(
            "T",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        );
        let photo = crate::photo::Prepared {
            bytes: vec![0xff, 0xd8, 1, 2, 3],
            mime: "image/jpeg",
            width: 1,
            height: 1,
        };
        let first = e.set_photo(me, photo.clone()).unwrap();
        let second = e.set_photo(me, photo).unwrap();
        assert!(
            e.tree().media[&first].meta.deleted,
            "replaced photo is removed"
        );
        assert_eq!(e.tree().people[&me].photo, Some(second));
        let bytes = crate::file::to_bytes(e.document()).unwrap();
        let opened = crate::file::from_bytes(&bytes).unwrap();
        assert!(opened.issues.is_empty(), "{:?}", opened.issues);
        assert_eq!(
            opened.document.media.len(),
            1,
            "only the live photo is saved"
        );
        e.remove_photo(me).unwrap();
        assert_eq!(e.tree().people[&me].photo, None);
        e.undo();
        assert_eq!(e.tree().people[&me].photo, Some(second));
        e.undo();
        assert_eq!(e.tree().people[&me].photo, Some(first));
        assert!(!e.tree().media[&first].meta.deleted);
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    #[test]
    fn apply_merged_is_one_exact_undoable_step() {
        let (mut a, me) = Editor::new_tree(
            "T",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        );
        let start = a.tree().clone();
        let mut b = Editor::new(a.document().clone(), false);
        b.ids = IdSource::Sequential(500);
        b.add_relative(me, Relative::Parent, None).unwrap();
        let target = b.tree().clone();
        a.apply_merged(target.clone(), BTreeMap::new()).unwrap();
        assert_eq!(
            a.tree(),
            &target,
            "records taken exactly, timestamps included"
        );
        assert_eq!(a.undo(), Some("Merge changes"));
        assert_eq!(a.tree(), &start);
    }
}

#[cfg(test)]
mod gap_tests {
    use super::*;

    fn editor() -> (Editor, Id) {
        Editor::new_tree(
            "T",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        )
    }

    #[test]
    fn birth_order_moves_between_undated_siblings() {
        let (mut e, me) = editor();
        e.add_relative(me, Relative::Parent, None).unwrap();
        let b = e.add_relative(me, Relative::Sibling, None).unwrap();
        let c = e.add_relative(me, Relative::Sibling, None).unwrap();
        let start = e.tree().siblings_in_order(me);
        assert_eq!(start.len(), 3);
        let last = *start.last().unwrap();
        e.move_in_birth_order(last, true).unwrap();
        let after = e.tree().siblings_in_order(me);
        assert_eq!(after[1], last, "moved one place earlier");
        assert_eq!(
            e.move_in_birth_order(after[0], true),
            Err(EditError::NoSiblingThere)
        );
        // A dated sibling's place comes from the date.
        let mut p = e.tree().people[&b].clone();
        p.birth.date = Some("1990".parse().unwrap());
        e.update_person(b, p).unwrap();
        assert_eq!(e.tree().siblings_in_order(me)[0], b);
        assert_eq!(
            e.move_in_birth_order(b, false),
            Err(EditError::OrderSetByDates)
        );
        let _ = c;
    }

    #[test]
    fn attach_and_detach_files() {
        let (mut e, me) = editor();
        let f = e
            .attach_file(
                me,
                "Birth certificate.pdf".into(),
                "application/pdf".into(),
                b"%PDF".to_vec(),
            )
            .unwrap();
        let m = &e.tree().media[&f];
        assert_eq!(
            (m.file.ends_with(".pdf"), m.people.as_slice()),
            (true, &[me][..])
        );
        let bytes = crate::file::to_bytes(e.document()).unwrap();
        let opened = crate::file::from_bytes(&bytes).unwrap();
        assert!(opened.issues.is_empty(), "{:?}", opened.issues);
        assert_eq!(opened.document.media[&m.file.clone()], b"%PDF");
        e.detach_file(f, me).unwrap();
        assert!(e.tree().media[&f].meta.deleted);
        e.undo();
        assert!(!e.tree().media[&f].meta.deleted);
    }

    #[test]
    fn rename_field() {
        let (mut e, _) = editor();
        let f = e.add_field("Nationalty".into()).unwrap();
        e.rename_field(f, "Nationality".into()).unwrap();
        assert_eq!(e.tree().fields[&f].label, "Nationality");
    }
}

#[cfg(test)]
mod ancestor_tests {
    use super::*;

    #[test]
    fn a_descendant_cannot_become_a_parent() {
        let (mut e, me) = Editor::new_tree(
            "T",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        );
        let kid = e
            .add_relative(me, Relative::Child { with: None }, None)
            .unwrap();
        let grandkid = e
            .add_relative(kid, Relative::Child { with: None }, None)
            .unwrap();
        assert_eq!(
            e.set_parents(me, 1, vec![grandkid], ParentKind::Biological, String::new()),
            Err(EditError::OwnAncestor)
        );
        let other = e.add_person(None).unwrap();
        e.set_parents(me, 1, vec![other], ParentKind::Biological, String::new())
            .unwrap();
    }
}
