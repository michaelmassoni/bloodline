//! The tree data model: the in-memory form of `tree.json`. See `docs/format.md`.
//!
//! Every struct keeps the JSON keys it doesn't know in `extra`, so a file written by a newer
//! version survives being edited by this one. Empty values are left out when writing.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use uuid::Uuid;

use crate::date::FuzzyDate;

pub type Id = Uuid;
pub type Extra = BTreeMap<String, Value>;

pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

// ---- Timestamps -----------------------------------------------------------------------------

/// A UTC instant, written as RFC 3339 with milliseconds (`2026-12-01T02:45:00.000Z`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(pub jiff::Timestamp);

impl Timestamp {
    pub fn now() -> Self {
        Self::from_millis(jiff::Timestamp::now().as_millisecond())
    }

    /// Milliseconds since the Unix epoch. Sub-millisecond precision is dropped, so a value
    /// survives a write and read unchanged.
    pub fn from_millis(ms: i64) -> Self {
        Self(jiff::Timestamp::from_millisecond(ms).unwrap_or_default())
    }

    pub fn as_millis(&self) -> i64 {
        self.0.as_millisecond()
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.strftime("%Y-%m-%dT%H:%M:%S%.3fZ"))
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let t: jiff::Timestamp = s.parse().map_err(serde::de::Error::custom)?;
        Ok(Self::from_millis(t.as_millisecond()))
    }
}

// ---- Record metadata ------------------------------------------------------------------------

/// The keys every record has.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Meta {
    pub created: Timestamp,
    pub modified: Timestamp,
    #[serde(default, skip_serializing_if = "is_default")]
    pub deleted: bool,
}

impl Meta {
    pub fn new(now: Timestamp) -> Self {
        Self {
            created: now,
            modified: now,
            deleted: false,
        }
    }
}

/// Behaviour shared by every kind of record (person, partnership, …).
pub trait Record: Clone + Default + PartialEq {
    fn meta(&self) -> &Meta;
    fn meta_mut(&mut self) -> &mut Meta;

    fn is_deleted(&self) -> bool {
        self.meta().deleted
    }

    /// A tombstone for this record: only `created`, `modified` and `deleted` remain.
    fn tombstone(&self, now: Timestamp) -> Self {
        let mut t = Self::default();
        *t.meta_mut() = Meta {
            created: self.meta().created,
            modified: now,
            deleted: true,
        };
        t
    }
}

macro_rules! record {
    ($($t:ty),*) => {$(
        impl Record for $t {
            fn meta(&self) -> &Meta { &self.meta }
            fn meta_mut(&mut self) -> &mut Meta { &mut self.meta }
        }
    )*};
}
record!(Person, Partnership, ParentSet, CustomField, Media);

// ---- Shared value types ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<FuzzyDate>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub date_phrase: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub place: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Event {
    pub fn is_empty(&self) -> bool {
        is_default(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Gender {
    Female,
    Male,
    Other,
}

// ---- Person ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Name {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub given: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub surname: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub birth_given: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub birth_surname: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nickname: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Contact {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub website: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub blog: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub photo_site: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub home_phone: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub work_phone: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mobile_phone: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub other: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Bio {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub profession: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub company: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub interests: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub activities: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Person {
    #[serde(flatten)]
    pub meta: Meta,
    #[serde(skip_serializing_if = "is_default")]
    pub name: Name,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gender: Option<Gender>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub gender_description: String,
    #[serde(skip_serializing_if = "is_default")]
    pub deceased: bool,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub birth: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub death: Event,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub death_cause: String,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub burial: Event,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub birth_order: Option<f64>,
    #[serde(skip_serializing_if = "is_default")]
    pub contact: Contact,
    #[serde(skip_serializing_if = "is_default")]
    pub bio: Bio,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub custom: BTreeMap<Id, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo: Option<Id>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub colour: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub flag: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pet: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub external_ids: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Person {
    /// True when the person has died, whether or not a date is known.
    pub fn is_deceased(&self) -> bool {
        self.deceased || !self.death.is_empty() || !self.burial.is_empty()
    }

    /// The colour label as RGB: a named colour or `#rrggbb` (`format.md`), or `None`.
    pub fn colour_rgb(&self) -> Option<u32> {
        colour_rgb(&self.colour)
    }

    /// "Given Surname", falling back to birth names, for lists and messages.
    pub fn display_name(&self) -> String {
        let given = if self.name.given.is_empty() {
            &self.name.birth_given
        } else {
            &self.name.given
        };
        let surname = if self.name.surname.is_empty() {
            &self.name.birth_surname
        } else {
            &self.name.surname
        };
        match (given.is_empty(), surname.is_empty()) {
            (true, true) => "Unnamed".to_owned(),
            (false, true) => given.clone(),
            (true, false) => surname.clone(),
            (false, false) => format!("{given} {surname}"),
        }
    }
}

/// The named colour labels, in the order apps offer them, with the RGB each is drawn in.
pub const NAMED_COLOURS: [(&str, u32); 11] = [
    ("pink", 0xf6c3d5),
    ("red", 0xf2a6a6),
    ("orange", 0xf7c99b),
    ("yellow", 0xf6e7a1),
    ("green", 0xbfe3b4),
    ("blue", 0xb5d0f2),
    ("purple", 0xd3c1ec),
    ("white", 0xffffff),
    ("silver", 0xd8d8d8),
    ("gold", 0xe9d48f),
    ("black", 0x555555),
];

/// A colour label as RGB: one of [`NAMED_COLOURS`] or `#rrggbb`.
pub fn colour_rgb(label: &str) -> Option<u32> {
    let label = label.trim();
    if let Some((_, rgb)) = NAMED_COLOURS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(label))
    {
        return Some(*rgb);
    }
    let hex = label.strip_prefix('#')?;
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

// ---- Partnership ----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartnershipKind {
    Married,
    Engaged,
    Relationship,
    Friendship,
    Divorced,
    Separated,
    Annulled,
    Remarried,
    Reconciled,
    Other,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PartnershipEvents {
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub start: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub engagement: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub marriage: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub separation: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub divorce: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub annulment: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub restart: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub remarriage: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub end: Event,
    #[serde(skip_serializing_if = "Event::is_empty")]
    pub final_end: Event,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Partnership {
    #[serde(flatten)]
    pub meta: Meta,
    /// Always two ids, sorted, for a live record; empty in a tombstone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Id>,
    pub current: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<PartnershipKind>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind_description: String,
    #[serde(skip_serializing_if = "is_default")]
    pub events: PartnershipEvents,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Partnership {
    pub fn involves(&self, person: Id) -> bool {
        self.people.contains(&person)
    }

    /// The other person in the pair.
    pub fn other(&self, person: Id) -> Option<Id> {
        match self.people.as_slice() {
            [a, b] if *a == person => Some(*b),
            [a, b] if *b == person => Some(*a),
            _ => None,
        }
    }
}

// ---- ParentSet ------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParentKind {
    #[default]
    Biological,
    Adopted,
    Foster,
    Step,
    Guardian,
    Surrogate,
    Godparent,
    Owner,
    Other,
}

impl ParentKind {
    /// Whether this link carries kinship (cousins, aunts …) beyond the direct link.
    /// See `docs/relationships.md`.
    pub fn is_kinship(self) -> bool {
        matches!(
            self,
            ParentKind::Biological | ParentKind::Adopted | ParentKind::Surrogate
        )
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ParentSet {
    #[serde(flatten)]
    pub meta: Meta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child: Option<Id>,
    /// One or two ids, sorted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<ParentKind>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind_description: String,
    #[serde(skip_serializing_if = "is_default")]
    pub rank: u8,
    #[serde(flatten)]
    pub extra: Extra,
}

impl ParentSet {
    pub fn kind(&self) -> ParentKind {
        self.kind.unwrap_or_default()
    }
}

// ---- CustomField, Media ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomField {
    #[serde(flatten)]
    pub meta: Meta,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<f64>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Media {
    #[serde(flatten)]
    pub meta: Meta,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mime: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<FuzzyDate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Id>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sha256: String,
    #[serde(flatten)]
    pub extra: Extra,
}

// ---- Settings -------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Generations {
    pub parents: u8,
    pub children: u8,
    pub others: u8,
}

impl Default for Generations {
    fn default() -> Self {
        Self {
            parents: 3,
            children: 3,
            others: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NameShow {
    #[default]
    Now,
    Birth,
    NowAndBirth,
    BirthAndNow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NameSettings {
    pub show: NameShow,
    pub given_first: bool,
    pub middle_names: bool,
    pub nicknames: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for NameSettings {
    fn default() -> Self {
        Self {
            show: NameShow::Now,
            given_first: true,
            middle_names: true,
            nicknames: false,
            extra: Extra::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColourBy {
    #[default]
    Gender,
    Living,
    Colour,
    None,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_focus: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub me: Option<Id>,
    #[serde(skip_serializing_if = "is_default")]
    pub generations: Generations,
    #[serde(skip_serializing_if = "is_default")]
    pub names: NameSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub colour_by: ColourBy,
    #[serde(flatten)]
    pub extra: Extra,
}

// ---- Tree -----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    pub format: String,
    pub version: u32,
    pub id: Id,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub created: Timestamp,
    #[serde(default, skip_serializing_if = "is_default")]
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<Id, CustomField>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub people: BTreeMap<Id, Person>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub partnerships: BTreeMap<Id, Partnership>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parent_sets: BTreeMap<Id, ParentSet>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub media: BTreeMap<Id, Media>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Tree {
    pub fn new(id: Id, name: impl Into<String>, now: Timestamp) -> Self {
        Self {
            format: crate::FORMAT_NAME.to_owned(),
            version: crate::FORMAT_VERSION,
            id,
            name: name.into(),
            created: now,
            settings: Settings::default(),
            fields: BTreeMap::new(),
            people: BTreeMap::new(),
            partnerships: BTreeMap::new(),
            parent_sets: BTreeMap::new(),
            media: BTreeMap::new(),
            extra: Extra::new(),
        }
    }

    /// Live (not deleted) people.
    pub fn living_people(&self) -> impl Iterator<Item = (&Id, &Person)> {
        self.people.iter().filter(|(_, p)| !p.is_deleted())
    }

    pub fn person(&self, id: Id) -> Option<&Person> {
        self.people.get(&id).filter(|p| !p.is_deleted())
    }

    /// Whose point of view relationship labels are worded from: "me" if set, otherwise the
    /// starting person. See `docs/relationships.md`.
    pub fn perspective(&self) -> Option<Id> {
        [self.settings.me, self.settings.default_focus]
            .into_iter()
            .flatten()
            .find(|id| self.person(*id).is_some())
    }

    /// Who the tree opens on: the default focus if they exist, otherwise the first living
    /// person by id. `None` only for a tree with nobody in it.
    pub fn start_person(&self) -> Option<Id> {
        self.settings
            .default_focus
            .filter(|id| self.person(*id).is_some())
            .or_else(|| self.living_people().next().map(|(id, _)| *id))
    }

    /// Whether anyone living has a profile photo. Apps show photos by default only then.
    pub fn has_photos(&self) -> bool {
        self.living_people().any(|(_, p)| p.photo.is_some())
    }

    /// How siblings are ordered: birth date, then `birth_order`, then id. People without a
    /// birth date come after those with one.
    pub fn birth_key(&self, id: Id) -> (i64, i64, Id) {
        let p = self.person(id);
        let date = p
            .and_then(|p| p.birth.date)
            .and_then(|d| d.sort_key())
            .unwrap_or(i64::MAX);
        let order = p
            .and_then(|p| p.birth_order)
            .map_or(i64::MAX, |o| (o * 1000.0) as i64);
        (date, order, id)
    }

    /// A person and their full siblings (same primary parents), in birth order.
    pub fn siblings_in_order(&self, person: Id) -> Vec<Id> {
        let Some((_, primary)) = self.parent_sets_of(person).into_iter().next() else {
            return vec![person];
        };
        let mut out: Vec<Id> = self
            .child_sets_of(primary.parents[0])
            .into_iter()
            .filter_map(|(_, s)| s.child)
            .filter(|c| {
                self.parent_sets_of(*c)
                    .first()
                    .is_some_and(|(_, s)| s.parents == primary.parents)
            })
            .collect();
        out.sort_by_key(|c| self.birth_key(*c));
        out.dedup();
        out
    }

    /// Live parent sets of a child, by rank.
    pub fn parent_sets_of(&self, child: Id) -> Vec<(Id, &ParentSet)> {
        let mut sets: Vec<_> = self
            .parent_sets
            .iter()
            .filter(|(_, s)| !s.is_deleted() && s.child == Some(child))
            .map(|(id, s)| (*id, s))
            .collect();
        sets.sort_by_key(|(id, s)| (s.rank, *id));
        sets
    }

    /// Live parent sets in which `parent` is a parent.
    pub fn child_sets_of(&self, parent: Id) -> Vec<(Id, &ParentSet)> {
        self.parent_sets
            .iter()
            .filter(|(_, s)| !s.is_deleted() && s.parents.contains(&parent))
            .map(|(id, s)| (*id, s))
            .collect()
    }

    /// Live partnerships involving `person`.
    pub fn partnerships_of(&self, person: Id) -> Vec<(Id, &Partnership)> {
        self.partnerships
            .iter()
            .filter(|(_, p)| !p.is_deleted() && p.involves(person))
            .map(|(id, p)| (*id, p))
            .collect()
    }

    /// The live partnership between two people, if any.
    pub fn partnership_between(&self, a: Id, b: Id) -> Option<(Id, &Partnership)> {
        self.partnerships_of(a)
            .into_iter()
            .find(|(_, p)| p.other(a) == Some(b))
    }
}

/// Sorts a pair or list of ids in place, as the format requires for `people` and `parents`.
pub(crate) fn sorted(mut ids: Vec<Id>) -> Vec<Id> {
    ids.sort();
    ids.dedup();
    ids
}

#[cfg(test)]
mod tests {
    use crate::edit::{Clock, Editor, IdSource, Relative};
    use crate::model::Timestamp;

    fn editor() -> (Editor, super::Id) {
        Editor::new_tree(
            "Test",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        )
    }

    #[test]
    fn start_person_is_the_default_focus() {
        let (mut e, me) = editor();
        e.add_relative(me, Relative::Parent, None).unwrap();
        assert_eq!(e.tree().start_person(), Some(me));
    }

    #[test]
    fn start_person_falls_back_to_the_first_living_person() {
        let (mut e, me) = editor();
        let mum = e.add_relative(me, Relative::Parent, None).unwrap();
        e.delete_person(me).unwrap();
        assert_eq!(e.tree().start_person(), Some(mum));
        e.delete_person(mum).unwrap();
        assert_eq!(e.tree().start_person(), None);
    }

    #[test]
    fn has_photos_only_counts_living_people() {
        let (e, me) = editor();
        assert!(!e.tree().has_photos());
        let mut tree = e.tree().clone();
        tree.people.get_mut(&me).unwrap().photo = Some(me);
        assert!(tree.has_photos());
    }
}
