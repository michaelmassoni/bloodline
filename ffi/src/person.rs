//! A person's details and every edit the Android app makes, as flat records and small commands.
//! The wording, defaults and rules come from the core (`describe`, `edit`), so the app shows and
//! does what the desktop does.

use bloodline_core::describe::{
    self, DATE_KEPT_AS_TEXT, GENDERS, PARENT_KINDS, PARTNERSHIP_KINDS, date_text,
};
use bloodline_core::edit::{self, EditError, Relative};
use bloodline_core::model::{Event, Gender, Id, NAMED_COLOURS, Partnership, Person, Tree};
use bloodline_core::{layout, photo};

use crate::{BloodlineError, Session, parse_id};

/// The person's text fields, as the form shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TextField {
    Given,
    Surname,
    BirthSurname,
    BirthGiven,
    Nickname,
    Title,
    Suffix,
    GenderDescription,
    BirthDate,
    BirthPlace,
    DeathDate,
    DeathPlace,
    DeathCause,
    BurialDate,
    BurialPlace,
    Email,
    MobilePhone,
    HomePhone,
    WorkPhone,
    Website,
    Address,
    Profession,
    Company,
    Interests,
    Activities,
    Notes,
}

const TEXT_FIELDS: [TextField; 26] = [
    TextField::Given,
    TextField::Surname,
    TextField::BirthSurname,
    TextField::BirthGiven,
    TextField::Nickname,
    TextField::Title,
    TextField::Suffix,
    TextField::GenderDescription,
    TextField::BirthDate,
    TextField::BirthPlace,
    TextField::DeathDate,
    TextField::DeathPlace,
    TextField::DeathCause,
    TextField::BurialDate,
    TextField::BurialPlace,
    TextField::Email,
    TextField::MobilePhone,
    TextField::HomePhone,
    TextField::WorkPhone,
    TextField::Website,
    TextField::Address,
    TextField::Profession,
    TextField::Company,
    TextField::Interests,
    TextField::Activities,
    TextField::Notes,
];

impl TextField {
    /// The event a date field belongs to.
    fn event(self, p: &mut Person) -> Option<&mut Event> {
        match self {
            TextField::BirthDate => Some(&mut p.birth),
            TextField::DeathDate => Some(&mut p.death),
            TextField::BurialDate => Some(&mut p.burial),
            _ => None,
        }
    }

    /// The string a plain text field edits.
    fn text(self, p: &mut Person) -> Option<&mut String> {
        Some(match self {
            TextField::Given => &mut p.name.given,
            TextField::Surname => &mut p.name.surname,
            TextField::BirthSurname => &mut p.name.birth_surname,
            TextField::BirthGiven => &mut p.name.birth_given,
            TextField::Nickname => &mut p.name.nickname,
            TextField::Title => &mut p.name.title,
            TextField::Suffix => &mut p.name.suffix,
            TextField::GenderDescription => &mut p.gender_description,
            TextField::BirthPlace => &mut p.birth.place,
            TextField::DeathPlace => &mut p.death.place,
            TextField::DeathCause => &mut p.death_cause,
            TextField::BurialPlace => &mut p.burial.place,
            TextField::Email => &mut p.contact.email,
            TextField::MobilePhone => &mut p.contact.mobile_phone,
            TextField::HomePhone => &mut p.contact.home_phone,
            TextField::WorkPhone => &mut p.contact.work_phone,
            TextField::Website => &mut p.contact.website,
            TextField::Address => &mut p.contact.address,
            TextField::Profession => &mut p.bio.profession,
            TextField::Company => &mut p.bio.company,
            TextField::Interests => &mut p.bio.interests,
            TextField::Activities => &mut p.bio.activities,
            TextField::Notes => &mut p.bio.notes,
            TextField::BirthDate | TextField::DeathDate | TextField::BurialDate => return None,
        })
    }

    fn value(self, p: &Person) -> String {
        let mut p = p.clone();
        match self.event(&mut p) {
            Some(e) => date_text(e),
            None => self.text(&mut p).map(|s| s.clone()).unwrap_or_default(),
        }
    }
}

/// The Add buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NewRelative {
    Mother,
    Father,
    Partner,
    ExPartner,
    Daughter,
    Son,
    Sister,
    Brother,
}

const NEW_RELATIVES: [NewRelative; 8] = [
    NewRelative::Mother,
    NewRelative::Father,
    NewRelative::Partner,
    NewRelative::ExPartner,
    NewRelative::Daughter,
    NewRelative::Son,
    NewRelative::Sister,
    NewRelative::Brother,
];

impl NewRelative {
    fn relative(self) -> (Relative, Option<Gender>) {
        let child = Relative::Child { with: None };
        match self {
            NewRelative::Mother => (Relative::Parent, Some(Gender::Female)),
            NewRelative::Father => (Relative::Parent, Some(Gender::Male)),
            NewRelative::Partner => (Relative::Partner { current: true }, None),
            NewRelative::ExPartner => (Relative::Partner { current: false }, None),
            NewRelative::Daughter => (child, Some(Gender::Female)),
            NewRelative::Son => (child, Some(Gender::Male)),
            NewRelative::Sister => (Relative::Sibling, Some(Gender::Female)),
            NewRelative::Brother => (Relative::Sibling, Some(Gender::Male)),
        }
    }
}

/// A partnership's dates, as the form shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PartnershipDate {
    Start,
    Marriage,
    Divorce,
    End,
}

impl PartnershipDate {
    fn event(self, p: &mut Partnership) -> &mut Event {
        match self {
            PartnershipDate::Start => &mut p.events.start,
            PartnershipDate::Marriage => &mut p.events.marriage,
            PartnershipDate::Divorce => &mut p.events.divorce,
            PartnershipDate::End => &mut p.events.end,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FieldValue {
    pub field: TextField,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PartnerInfo {
    pub partnership: String,
    pub person: String,
    pub name: String,
    /// "Married", "Partner · former".
    pub status: String,
    /// Index into [`Choices::partnership_kinds`].
    pub kind: u32,
    pub current: bool,
    pub start: String,
    pub marriage: String,
    pub divorce: String,
    pub end: String,
    pub marriage_place: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ParentInfo {
    pub person: String,
    pub name: String,
    /// "Mother", "Godfather".
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ParentSetInfo {
    pub rank: u8,
    /// "Parents", "Second Parents".
    pub heading: String,
    /// Index into [`Choices::parent_kinds`].
    pub kind: u32,
    pub parents: Vec<ParentInfo>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BirthOrderInfo {
    /// "2nd of 4".
    pub text: String,
    pub can_move_earlier: bool,
    pub can_move_later: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CustomValue {
    pub field: String,
    pub label: String,
    pub value: String,
}

/// Everything the person screen shows.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PersonDetails {
    pub id: String,
    pub name: String,
    /// "Your father · 1930–2005".
    pub subtitle: String,
    pub initials: String,
    /// The photo's media id.
    pub photo: Option<String>,
    /// Index into [`Choices::genders`].
    pub gender: u32,
    pub deceased: bool,
    pub values: Vec<FieldValue>,
    /// Index into [`Choices::colours`]: 0 is none, the last is a colour set elsewhere.
    pub colour: u32,
    /// Whether a colour label shows on the tree (only when boxes are coloured by label).
    pub colour_shown: bool,
    pub is_start: bool,
    pub is_me: bool,
    /// The Add buttons that apply.
    pub can_add: Vec<NewRelative>,
    pub can_add_existing_parent: bool,
    pub partners: Vec<PartnerInfo>,
    pub parent_sets: Vec<ParentSetInfo>,
    pub birth_order: Option<BirthOrderInfo>,
    pub custom: Vec<CustomValue>,
}

/// A person in a list.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ListedPerson {
    pub id: String,
    pub name: String,
    /// "Your aunt · b. 1957".
    pub detail: String,
}

/// The options the form's menus offer, in order.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Choices {
    pub genders: Vec<String>,
    pub partnership_kinds: Vec<String>,
    pub parent_kinds: Vec<String>,
    pub colours: Vec<String>,
    pub date_hint: String,
}

#[uniffi::export]
pub fn choices() -> Choices {
    let mut colours = vec!["None".to_owned()];
    colours.extend(NAMED_COLOURS.iter().map(|(n, _)| capitalise(n)));
    colours.push("Other".to_owned());
    Choices {
        genders: GENDERS.iter().map(|(n, _)| (*n).to_owned()).collect(),
        partnership_kinds: PARTNERSHIP_KINDS
            .iter()
            .map(|(n, _)| (*n).to_owned())
            .collect(),
        parent_kinds: PARENT_KINDS.iter().map(|(n, _)| (*n).to_owned()).collect(),
        colours,
        date_hint: describe::DATE_HINT.to_owned(),
    }
}

/// The undo and redo state, for the toolbar.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct History {
    /// "Add parent": what Undo would undo.
    pub undo: Option<String>,
    pub redo: Option<String>,
    /// Changes not yet written to the file.
    pub unsaved: bool,
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn edit_error(e: EditError) -> BloodlineError {
    BloodlineError::Edit {
        reason: capitalise(&e.to_string()),
    }
}

fn person_id(tree: &Tree, s: &str) -> Result<Id, BloodlineError> {
    parse_id(s)
        .filter(|id| tree.person(*id).is_some())
        .ok_or_else(|| BloodlineError::NoSuchPerson { id: s.to_owned() })
}

fn record_id(s: &str) -> Result<Id, BloodlineError> {
    parse_id(s).ok_or_else(|| edit_error(EditError::NoSuchRecord))
}

fn details(tree: &Tree, id: Id) -> PersonDetails {
    let p = &tree.people[&id];
    let partners = tree
        .partnerships_of(id)
        .into_iter()
        .filter_map(|(pid, pp)| {
            let other = pp.other(id)?;
            Some(PartnerInfo {
                partnership: pid.to_string(),
                person: other.to_string(),
                name: tree
                    .person(other)
                    .map(Person::display_name)
                    .unwrap_or_default(),
                status: describe::partnership_status(pp),
                kind: PARTNERSHIP_KINDS
                    .iter()
                    .position(|(_, k)| *k == pp.kind)
                    .unwrap_or(0) as u32,
                current: pp.current,
                start: date_text(&pp.events.start),
                marriage: date_text(&pp.events.marriage),
                divorce: date_text(&pp.events.divorce),
                end: date_text(&pp.events.end),
                marriage_place: pp.events.marriage.place.clone(),
            })
        })
        .collect();
    let sets = tree.parent_sets_of(id);
    let several = sets.len() > 1;
    let parent_sets = sets
        .iter()
        .map(|(_, s)| ParentSetInfo {
            rank: s.rank,
            heading: describe::parents_heading(s.rank, several).to_owned(),
            kind: PARENT_KINDS
                .iter()
                .position(|(_, k)| *k == s.kind())
                .unwrap_or(0) as u32,
            parents: s
                .parents
                .iter()
                .filter_map(|pid| {
                    let pp = tree.person(*pid)?;
                    Some(ParentInfo {
                        person: pid.to_string(),
                        name: pp.display_name(),
                        role: describe::parent_role(s.kind(), pp.gender).to_owned(),
                    })
                })
                .collect(),
        })
        .collect();
    let label = p.colour.trim();
    let colour = if label.is_empty() {
        0
    } else {
        NAMED_COLOURS
            .iter()
            .position(|(n, _)| n.eq_ignore_ascii_case(label))
            .map_or(NAMED_COLOURS.len() + 1, |i| i + 1)
    };
    PersonDetails {
        id: id.to_string(),
        name: p.display_name(),
        subtitle: describe::subtitle(tree, id),
        initials: layout::box_names(p, &tree.settings.names).1,
        photo: p
            .photo
            .filter(|m| tree.media.get(m).is_some_and(|m| !m.meta.deleted))
            .map(|m| m.to_string()),
        gender: GENDERS
            .iter()
            .position(|(_, g)| *g == p.gender)
            .unwrap_or(0) as u32,
        deceased: p.is_deceased(),
        values: TEXT_FIELDS
            .iter()
            .map(|f| FieldValue {
                field: *f,
                value: f.value(p),
            })
            .collect(),
        colour: colour as u32,
        colour_shown: tree.settings.colour_by == bloodline_core::model::ColourBy::Colour,
        is_start: tree.settings.default_focus == Some(id),
        is_me: tree.settings.me == Some(id),
        can_add: NEW_RELATIVES
            .into_iter()
            .filter(|r| edit::can_add(tree, id, r.relative().0))
            .collect(),
        can_add_existing_parent: edit::can_add(tree, id, Relative::Parent),
        partners,
        parent_sets,
        birth_order: describe::birth_order(tree, id).map(|o| BirthOrderInfo {
            text: o.text,
            can_move_earlier: o.can_move_earlier,
            can_move_later: o.can_move_later,
        }),
        custom: tree
            .fields
            .iter()
            .filter(|(_, f)| !f.meta.deleted)
            .map(|(fid, f)| CustomValue {
                field: fid.to_string(),
                label: f.label.clone(),
                value: p.custom.get(fid).cloned().unwrap_or_default(),
            })
            .collect(),
    }
}

fn listed(l: describe::Listed) -> ListedPerson {
    ListedPerson {
        id: l.id.to_string(),
        name: l.name,
        detail: l.detail,
    }
}

#[uniffi::export]
impl Session {
    /// Everything the person screen shows about `person`.
    pub fn details(&self, person: String) -> Result<PersonDetails, BloodlineError> {
        let st = self.state();
        let tree = st.editor.tree();
        Ok(details(tree, person_id(tree, &person)?))
    }

    /// People whose names or relationship match `query` (all words, any order), sorted by name.
    pub fn search(&self, query: String) -> Vec<ListedPerson> {
        let st = self.state();
        describe::search(st.editor.tree(), &query, &[])
            .into_iter()
            .map(listed)
            .collect()
    }

    /// People who can be made an existing partner (`parent: false`) or parent of `person`.
    pub fn candidates(&self, person: String, parent: bool) -> Vec<ListedPerson> {
        let st = self.state();
        let tree = st.editor.tree();
        let Ok(id) = person_id(tree, &person) else {
            return Vec::new();
        };
        let exclude = if parent {
            edit::not_parent_choices(tree, id)
        } else {
            edit::not_partner_choices(tree, id)
        };
        describe::people(tree, &exclude)
            .into_iter()
            .map(listed)
            .collect()
    }

    /// Changes one text field. A date Bloodline doesn't understand is kept as written, and the
    /// returned notice says so.
    pub fn set_text(
        &self,
        person: String,
        field: TextField,
        value: String,
    ) -> Result<Option<String>, BloodlineError> {
        let mut notice = None;
        self.update_person(&person, |p| {
            if let Some(e) = field.event(p) {
                if !describe::set_date_text(e, &value) {
                    notice = Some(DATE_KEPT_AS_TEXT.to_owned());
                }
            } else if let Some(s) = field.text(p) {
                // Notes keep their line breaks and spacing; other fields are trimmed.
                *s = if field == TextField::Notes {
                    value.trim_end().to_owned()
                } else {
                    value.trim().to_owned()
                };
            }
        })?;
        Ok(notice)
    }

    /// `gender` is an index into [`Choices::genders`].
    pub fn set_gender(&self, person: String, gender: u32) -> Result<(), BloodlineError> {
        let g = GENDERS.get(gender as usize).and_then(|(_, g)| *g);
        self.update_person(&person, |p| p.gender = g)
    }

    /// Marks someone as having died, or not. Turning it off also clears their death and burial
    /// details, which would otherwise still say they died.
    pub fn set_deceased(&self, person: String, deceased: bool) -> Result<(), BloodlineError> {
        self.update_person(&person, |p| {
            p.deceased = deceased;
            if !deceased {
                p.death = Event::default();
                p.burial = Event::default();
                p.death_cause.clear();
            }
        })
    }

    /// `colour` is an index into [`Choices::colours`]; "Other" keeps a colour set elsewhere.
    pub fn set_colour(&self, person: String, colour: u32) -> Result<(), BloodlineError> {
        let i = colour as usize;
        if i > NAMED_COLOURS.len() {
            return Ok(());
        }
        let value = i
            .checked_sub(1)
            .map_or(String::new(), |i| NAMED_COLOURS[i].0.to_owned());
        self.update_person(&person, |p| p.colour = value)
    }

    pub fn set_custom(
        &self,
        person: String,
        field: String,
        value: String,
    ) -> Result<(), BloodlineError> {
        let fid = record_id(&field)?;
        let value = value.trim().to_owned();
        self.update_person(&person, |p| {
            if value.is_empty() {
                p.custom.remove(&fid);
            } else {
                p.custom.insert(fid, value);
            }
        })
    }

    /// Adds a new relative with the family's defaults (`Editor::add_family_member`) and returns
    /// their id.
    pub fn add_relative(
        &self,
        person: String,
        relative: NewRelative,
    ) -> Result<String, BloodlineError> {
        let mut st = self.state();
        let id = person_id(st.editor.tree(), &person)?;
        let (r, g) = relative.relative();
        st.editor
            .add_family_member(id, r, g)
            .map(|id| id.to_string())
            .map_err(edit_error)
    }

    /// Makes `other`, already in the tree, a current partner of `person`.
    pub fn add_existing_partner(
        &self,
        person: String,
        other: String,
    ) -> Result<(), BloodlineError> {
        let mut st = self.state();
        let a = person_id(st.editor.tree(), &person)?;
        let b = person_id(st.editor.tree(), &other)?;
        st.editor
            .link_partners(a, b, true)
            .map(|_| ())
            .map_err(edit_error)
    }

    /// Makes `parent`, already in the tree, one of `person`'s parents.
    pub fn add_existing_parent(
        &self,
        person: String,
        parent: String,
    ) -> Result<(), BloodlineError> {
        let mut st = self.state();
        let child = person_id(st.editor.tree(), &person)?;
        let parent = person_id(st.editor.tree(), &parent)?;
        st.editor
            .add_existing_parent(child, parent)
            .map_err(edit_error)
    }

    /// Deletes a person, with their partnerships and parent links (undoable).
    pub fn delete_person(&self, person: String) -> Result<(), BloodlineError> {
        let mut st = self.state();
        let id = person_id(st.editor.tree(), &person)?;
        st.editor.delete_person(id).map_err(edit_error)
    }

    /// Makes `person` the one the tree opens on.
    pub fn set_start_person(&self, person: String) -> Result<(), BloodlineError> {
        self.update_settings(&person, |s, id| s.default_focus = Some(id))
    }

    /// Makes `person` "me": relationships are worded from their point of view.
    pub fn set_me(&self, person: String) -> Result<(), BloodlineError> {
        self.update_settings(&person, |s, id| s.me = Some(id))
    }

    pub fn move_in_birth_order(&self, person: String, earlier: bool) -> Result<(), BloodlineError> {
        let mut st = self.state();
        let id = person_id(st.editor.tree(), &person)?;
        st.editor
            .move_in_birth_order(id, earlier)
            .map_err(edit_error)
    }

    /// Sets the profile photo from image bytes (any common format; the core shrinks it).
    pub fn set_photo(&self, person: String, image: Vec<u8>) -> Result<(), BloodlineError> {
        let prepared = photo::prepare(&image).map_err(|e| BloodlineError::Edit {
            reason: capitalise(&e.to_string()),
        })?;
        let mut st = self.state();
        let id = person_id(st.editor.tree(), &person)?;
        st.editor
            .set_photo(id, prepared)
            .map(|_| ())
            .map_err(edit_error)
    }

    pub fn remove_photo(&self, person: String) -> Result<(), BloodlineError> {
        let mut st = self.state();
        let id = person_id(st.editor.tree(), &person)?;
        st.editor.remove_photo(id).map_err(edit_error)
    }

    /// `kind` is an index into [`Choices::partnership_kinds`].
    pub fn set_partnership_kind(
        &self,
        partnership: String,
        kind: u32,
    ) -> Result<(), BloodlineError> {
        let k = PARTNERSHIP_KINDS
            .get(kind as usize)
            .ok_or(edit_error(EditError::NoSuchRecord))?
            .1;
        self.update_partnership(&partnership, |p| p.kind = k)
            .map(|_| ())
    }

    pub fn set_partnership_current(
        &self,
        partnership: String,
        current: bool,
    ) -> Result<(), BloodlineError> {
        self.update_partnership(&partnership, |p| p.current = current)
            .map(|_| ())
    }

    /// Changes one of a partnership's dates; see [`Session::set_text`] for the notice.
    pub fn set_partnership_date(
        &self,
        partnership: String,
        date: PartnershipDate,
        value: String,
    ) -> Result<Option<String>, BloodlineError> {
        let understood = self.update_partnership(&partnership, |p| {
            describe::set_date_text(date.event(p), &value)
        })?;
        Ok((!understood).then(|| DATE_KEPT_AS_TEXT.to_owned()))
    }

    pub fn set_marriage_place(
        &self,
        partnership: String,
        place: String,
    ) -> Result<(), BloodlineError> {
        self.update_partnership(&partnership, |p| {
            p.events.marriage.place = place.trim().to_owned()
        })
        .map(|_| ())
    }

    pub fn remove_partnership(&self, partnership: String) -> Result<(), BloodlineError> {
        let id = record_id(&partnership)?;
        self.state()
            .editor
            .delete_partnership(id)
            .map_err(edit_error)
    }

    /// `kind` is an index into [`Choices::parent_kinds`]; `rank` picks the parent set.
    pub fn set_parent_kind(
        &self,
        person: String,
        rank: u8,
        kind: u32,
    ) -> Result<(), BloodlineError> {
        let kind = PARENT_KINDS
            .get(kind as usize)
            .ok_or(edit_error(EditError::NoSuchRecord))?
            .1;
        let mut st = self.state();
        let id = person_id(st.editor.tree(), &person)?;
        let (parents, description) = st
            .editor
            .tree()
            .parent_sets_of(id)
            .into_iter()
            .find(|(_, s)| s.rank == rank)
            .map(|(_, s)| (s.parents.clone(), s.kind_description.clone()))
            .ok_or(edit_error(EditError::NoSuchRecord))?;
        st.editor
            .set_parents(id, rank, parents, kind, description)
            .map_err(edit_error)
    }

    pub fn history(&self) -> History {
        let st = self.state();
        History {
            undo: st.editor.undo_label().map(str::to_owned),
            redo: st.editor.redo_label().map(str::to_owned),
            unsaved: st.editor.is_dirty(),
        }
    }

    /// Undoes the last edit and returns what it was ("Add parent").
    pub fn undo(&self) -> Option<String> {
        self.state().editor.undo().map(str::to_owned)
    }

    pub fn redo(&self) -> Option<String> {
        self.state().editor.redo().map(str::to_owned)
    }
}

impl Session {
    fn update_person(
        &self,
        person: &str,
        f: impl FnOnce(&mut Person),
    ) -> Result<(), BloodlineError> {
        let mut st = self.state();
        let id = person_id(st.editor.tree(), person)?;
        let mut p = st.editor.tree().people[&id].clone();
        f(&mut p);
        st.editor.update_person(id, p).map_err(edit_error)
    }

    fn update_partnership<R>(
        &self,
        partnership: &str,
        f: impl FnOnce(&mut Partnership) -> R,
    ) -> Result<R, BloodlineError> {
        let id = record_id(partnership)?;
        let mut st = self.state();
        let mut p = st
            .editor
            .tree()
            .partnerships
            .get(&id)
            .filter(|p| !p.meta.deleted)
            .cloned()
            .ok_or(edit_error(EditError::NoSuchRecord))?;
        let r = f(&mut p);
        st.editor.update_partnership(id, p).map_err(edit_error)?;
        Ok(r)
    }

    fn update_settings(
        &self,
        person: &str,
        f: impl FnOnce(&mut bloodline_core::model::Settings, Id),
    ) -> Result<(), BloodlineError> {
        let mut st = self.state();
        let id = person_id(st.editor.tree(), person)?;
        let mut s = st.editor.tree().settings.clone();
        f(&mut s, id);
        st.editor.update_settings(s).map_err(edit_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(d: &PersonDetails, f: TextField) -> &str {
        &d.values.iter().find(|v| v.field == f).unwrap().value
    }

    #[test]
    fn edits_a_new_tree() {
        let s = Session::create(" Hale Family ".into(), None);
        assert_eq!(s.tree_name(), "Hale Family");
        let me = s.start_person().unwrap();
        s.set_text(me.clone(), TextField::Given, " Jane ".into())
            .unwrap();
        s.set_text(me.clone(), TextField::Surname, "Hale".into())
            .unwrap();
        assert_eq!(
            s.set_text(me.clone(), TextField::BirthDate, "5 May 1990".into())
                .unwrap(),
            None
        );
        assert!(
            s.set_text(me.clone(), TextField::DeathDate, "one winter".into())
                .unwrap()
                .is_some()
        );
        s.set_gender(me.clone(), 1).unwrap();
        let d = s.details(me.clone()).unwrap();
        assert_eq!(d.name, "Jane Hale");
        assert_eq!(text(&d, TextField::Given), "Jane");
        assert_eq!(text(&d, TextField::BirthDate), "5 May 1990");
        assert_eq!(text(&d, TextField::DeathDate), "one winter");
        assert!(d.deceased && d.is_me && d.is_start);
        assert_eq!(choices().genders[d.gender as usize], "Female");
        assert_eq!(d.can_add.len(), 6, "no siblings without parents");
        s.set_deceased(me.clone(), false).unwrap();
        let d = s.details(me.clone()).unwrap();
        assert!(!d.deceased);
        assert_eq!(text(&d, TextField::DeathDate), "");

        let dad = s.add_relative(me.clone(), NewRelative::Father).unwrap();
        let d = s.details(dad.clone()).unwrap();
        assert_eq!(text(&d, TextField::Surname), "Hale");
        assert_eq!(d.subtitle, "Your father");
        let me_details = s.details(me.clone()).unwrap();
        assert!(me_details.can_add.contains(&NewRelative::Sister));
        assert_eq!(me_details.parent_sets[0].parents[0].role, "Father");
        assert_eq!(s.search("father".into()).len(), 1);
        assert_eq!(s.history().undo.as_deref(), Some("Add parent"));
        assert_eq!(s.undo().as_deref(), Some("Add parent"));
        assert!(!s.has_person(dad));
        assert!(s.redo().is_some());
    }

    #[test]
    fn partners_parents_and_settings() {
        let s = Session::create("T".into(), None);
        let me = s.start_person().unwrap();
        let friend = s.add_relative(me.clone(), NewRelative::ExPartner).unwrap();
        let d = s.details(me.clone()).unwrap();
        let p = &d.partners[0];
        assert_eq!((p.person.as_str(), p.current), (friend.as_str(), false));
        assert_eq!(p.status, "Partner · former");
        s.set_partnership_kind(p.partnership.clone(), 1).unwrap();
        s.set_partnership_current(p.partnership.clone(), true)
            .unwrap();
        s.set_partnership_date(
            p.partnership.clone(),
            PartnershipDate::Marriage,
            "1 June 2015".into(),
        )
        .unwrap();
        s.set_marriage_place(p.partnership.clone(), " Leeds ".into())
            .unwrap();
        let p = s.details(me.clone()).unwrap().partners[0].clone();
        assert_eq!(p.status, "Married");
        assert_eq!(
            (p.marriage.as_str(), p.marriage_place.as_str()),
            ("1 June 2015", "Leeds")
        );

        // Existing people: a parent, then the parent kind.
        let other = s.add_relative(friend.clone(), NewRelative::Mother).unwrap();
        assert!(s.candidates(me.clone(), true).iter().any(|l| l.id == other));
        assert!(
            !s.candidates(me.clone(), false)
                .iter()
                .any(|l| l.id == friend)
        );
        s.add_existing_parent(me.clone(), other.clone()).unwrap();
        s.set_parent_kind(me.clone(), 1, 1).unwrap();
        let d = s.details(me.clone()).unwrap();
        assert_eq!(
            choices().parent_kinds[d.parent_sets[0].kind as usize],
            "Adopted"
        );
        assert!(matches!(
            s.add_existing_parent(other.clone(), me.clone()),
            Err(BloodlineError::Edit { .. })
        ));

        s.remove_partnership(p.partnership).unwrap();
        assert!(s.details(me.clone()).unwrap().partners.is_empty());
        s.set_start_person(friend.clone()).unwrap();
        s.set_me(friend.clone()).unwrap();
        assert_eq!(s.start_person(), Some(friend.clone()));
        s.set_colour(friend.clone(), 2).unwrap();
        assert_eq!(s.details(friend.clone()).unwrap().colour, 2);
        s.delete_person(friend.clone()).unwrap();
        assert!(!s.has_person(friend));
        assert!(matches!(
            s.set_photo(me, b"not a picture".to_vec()),
            Err(BloodlineError::Edit { .. })
        ));
    }
}
