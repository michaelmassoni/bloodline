//! FamilyScript import (Family Echo's native format). The mapping is in `docs/format.md`
//! ("Mapping from FamilyScript"); the format is documented at
//! <https://www.familyecho.com/?page=familyscript>.

use std::collections::{BTreeMap, HashMap};

use crate::date::FuzzyDate;
use crate::edit::IdSource;
use crate::file::{Document, sha256_hex};
use crate::model::{
    CustomField, Event, Gender, Id, Media, Meta, ParentKind, ParentSet, Partnership,
    PartnershipKind, Person, Timestamp, Tree, sorted,
};

/// The result of an import, before any photos are attached.
#[derive(Debug)]
pub struct Import {
    /// The text of the first comment line, which Family Echo sets to the tree's name.
    pub title: Option<String>,
    pub document: Document,
    /// `(person, image id)` for each photo reference. Pass to [`attach_images`] with the bytes
    /// of `image-<image id>.jpg` from beside the FamilyScript file, when you have them.
    pub images: Vec<(Id, String)>,
    /// Things that could not be imported exactly, in words for the user.
    pub warnings: Vec<String>,
}

type Facts = BTreeMap<char, String>;

/// Every i-line tag the importer maps (custom field digits aside).
const KNOWN_PERSON_TAGS: &str = "mfVXYWKLQspnNTJlqgzbvdyZFUORrGHewBPtkuaCjEIAo";

/// Facts collected per subject, in order of first appearance.
#[derive(Default)]
struct Subjects<K> {
    order: Vec<K>,
    facts: HashMap<K, Facts>,
}

impl<K: std::hash::Hash + Eq + Clone> Subjects<K> {
    fn merge(&mut self, key: K, facts: Vec<(char, String)>) {
        let entry = self.facts.entry(key.clone()).or_insert_with(|| {
            self.order.push(key);
            Facts::new()
        });
        for (tag, value) in facts {
            // The last occurrence of a tag wins; an empty value unsets it.
            if value.is_empty() {
                entry.remove(&tag);
            } else {
                entry.insert(tag, value);
            }
        }
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_facts<'a>(fields: impl Iterator<Item = &'a str>) -> Vec<(char, String)> {
    fields
        .filter_map(|f| {
            let mut chars = f.chars();
            let tag = chars.next()?;
            Some((tag, unescape(chars.as_str())))
        })
        .collect()
}

/// Imports FamilyScript text into a new tree called `name`.
pub fn import(text: &str, name: &str, ids: &mut IdSource, now: Timestamp) -> Import {
    let mut warnings = Vec::new();
    let mut people: Subjects<String> = Subjects::default();
    let mut pairs: Subjects<(String, String)> = Subjects::default();
    let mut fields: Subjects<u8> = Subjects::default();

    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let mut parts = line.split('\t');
        let head = parts.next().unwrap_or_default();
        match head.chars().next() {
            Some('i') => {
                let id = head[1..].trim();
                if !id.is_empty() {
                    people.merge(id.to_owned(), parse_facts(parts));
                }
            }
            Some('p') => match head[1..].trim().split_once(' ') {
                Some((a, b)) if !a.is_empty() && !b.trim().is_empty() && a != b.trim() => {
                    let (a, b) = (a.to_owned(), b.trim().to_owned());
                    let key = if a < b { (a, b) } else { (b, a) };
                    pairs.merge(key, parse_facts(parts));
                }
                _ => warnings.push(format!("Skipped a malformed partnership line: {head}")),
            },
            Some('f') => match head[1..].trim().parse::<u8>() {
                Ok(n @ 1..=9) => fields.merge(n, parse_facts(parts)),
                _ => warnings.push(format!("Skipped a malformed field line: {head}")),
            },
            _ => {} // comments and unknown lines are ignored, per the format
        }
    }

    // Everyone who is the subject of an i line or one side of a p line is included.
    for (a, b) in pairs.order.clone() {
        for side in [a, b] {
            if !people.facts.contains_key(&side) {
                people.merge(side, Vec::new());
            }
        }
    }

    let mut tree = Tree::new(ids.new_id(), name, now);
    let meta = Meta::new(now);
    let id_of: HashMap<String, Id> = people
        .order
        .iter()
        .map(|fe| (fe.clone(), ids.new_id()))
        .collect();

    // Custom fields: any index defined by an f line or used by a person.
    let mut field_ids: BTreeMap<u8, Id> = BTreeMap::new();
    let used: Vec<u8> = people
        .facts
        .values()
        .flat_map(|f| f.keys().filter_map(|c| c.to_digit(10)).map(|d| d as u8))
        .filter(|d| (1..=9).contains(d))
        .collect();
    let mut indices: Vec<u8> = fields.order.iter().copied().chain(used).collect();
    indices.sort_unstable();
    indices.dedup();
    for n in indices {
        let facts = fields.facts.get(&n);
        let label = facts
            .and_then(|f| f.get(&'l'))
            .cloned()
            .unwrap_or_else(|| format!("Field {n}"));
        let order = facts
            .and_then(|f| f.get(&'O'))
            .and_then(|o| o.parse().ok())
            .or(Some(f64::from(n)));
        let id = ids.new_id();
        field_ids.insert(n, id);
        tree.fields.insert(
            id,
            CustomField {
                meta: meta.clone(),
                label,
                order,
                ..CustomField::default()
            },
        );
    }

    let mut images = Vec::new();
    for fe_id in &people.order {
        let facts = &people.facts[fe_id];
        let id = id_of[fe_id];
        let (person, image) = person_from(fe_id, facts, &meta, &field_ids, &mut warnings);
        if let Some(image) = image {
            images.push((id, image));
        }
        tree.people.insert(id, person);
    }

    // Parent sets: (mother, father, type) for ranks 1 to 3, renumbered to close any gaps.
    for fe_id in &people.order {
        let facts = &people.facts[fe_id];
        let child = id_of[fe_id];
        let is_pet = facts.contains_key(&'R');
        let mut rank = 0;
        for (m, f, kind_tag) in [('m', 'f', 'V'), ('X', 'Y', 'W'), ('K', 'L', 'Q')] {
            let mut parents = Vec::new();
            for tag in [m, f] {
                if let Some(parent) = facts.get(&tag) {
                    match id_of.get(parent) {
                        Some(&p) if p != child => parents.push(p),
                        Some(_) => warnings.push(format!("{fe_id} is listed as their own parent")),
                        None => warnings.push(format!(
                            "{fe_id} refers to a parent {parent} who isn't in the file"
                        )),
                    }
                }
            }
            let parents = sorted(parents);
            if parents.is_empty() {
                continue;
            }
            rank += 1;
            let (kind, kind_description) = if is_pet {
                (ParentKind::Owner, String::new())
            } else {
                parent_kind(facts.get(&kind_tag).map(String::as_str))
            };
            tree.parent_sets.insert(
                ids.new_id(),
                ParentSet {
                    meta: meta.clone(),
                    child: Some(child),
                    parents,
                    kind: (kind != ParentKind::Biological).then_some(kind),
                    kind_description,
                    rank,
                    ..ParentSet::default()
                },
            );
        }
    }

    // Partnerships: p lines, plus current partners named by a mutual `s` on i lines.
    let partner_of = |fe: &String| people.facts[fe].get(&'s').cloned();
    let mut pair_keys = pairs.order.clone();
    for fe_id in &people.order {
        if let Some(other) = partner_of(fe_id)
            && fe_id < &other
            && id_of.contains_key(&other)
            && partner_of(&other).as_ref() == Some(fe_id)
            && !pairs.facts.contains_key(&(fe_id.clone(), other.clone()))
        {
            pair_keys.push((fe_id.clone(), other));
        }
    }
    for (a, b) in pair_keys {
        let facts = pairs
            .facts
            .get(&(a.clone(), b.clone()))
            .cloned()
            .unwrap_or_default();
        let mutual = partner_of(&a).as_ref() == Some(&b) && partner_of(&b).as_ref() == Some(&a);
        let (kind, kind_description) = match facts.get(&'g').map(String::as_str) {
            None => (None, String::new()),
            Some(g) => {
                let (k, d) = partnership_kind(g);
                (Some(k), d)
            }
        };
        let mut p = Partnership {
            meta: meta.clone(),
            people: sorted(vec![id_of[&a], id_of[&b]]),
            current: facts.get(&'e').map(String::as_str) == Some("2") || mutual,
            kind,
            kind_description,
            ..Partnership::default()
        };
        let ev = &mut p.events;
        let who = format!("{a} and {b}");
        for (tag, place, event) in [
            ('b', None, &mut ev.start),
            ('r', None, &mut ev.engagement),
            ('m', Some('w'), &mut ev.marriage),
            ('t', None, &mut ev.restart),
            ('n', Some('y'), &mut ev.remarriage),
            ('s', None, &mut ev.separation),
            ('d', None, &mut ev.divorce),
            ('a', None, &mut ev.annulment),
            ('f', None, &mut ev.end),
            ('z', None, &mut ev.final_end),
        ] {
            *event = make_event(&facts, Some(tag), place, &who, &mut warnings);
        }
        tree.partnerships.insert(ids.new_id(), p);
    }

    tree.settings.default_focus = people.order.first().map(|fe| id_of[fe]);

    let title = text
        .lines()
        .find_map(|l| l.strip_prefix('#'))
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    Import {
        title,
        document: Document {
            tree,
            media: BTreeMap::new(),
        },
        images,
        warnings,
    }
}

fn make_event(
    facts: &Facts,
    date_tag: Option<char>,
    place_tag: Option<char>,
    who: &str,
    warnings: &mut Vec<String>,
) -> Event {
    let mut event = Event::default();
    if let Some(raw) = date_tag.and_then(|t| facts.get(&t)) {
        match FuzzyDate::from_familyscript(raw) {
            Ok(d) => event.date = Some(d),
            // All zeros: the event happened but nothing about its date is known.
            Err(_)
                if raw
                    .trim_end_matches(['~', '>', '<'])
                    .bytes()
                    .all(|b| b == b'0') =>
            {
                event.date_phrase = "unknown".into();
            }
            Err(_) => {
                warnings.push(format!(
                    "Kept {who}'s date {raw:?} as text: it isn't a valid date"
                ));
                event.date_phrase = raw.clone();
            }
        }
    }
    if let Some(place) = place_tag.and_then(|t| facts.get(&t)) {
        event.place = place.clone();
    }
    event
}

/// Builds a person from an i line's facts. Returns the photo's image id too, if any.
fn person_from(
    fe_id: &str,
    f: &Facts,
    meta: &Meta,
    field_ids: &BTreeMap<u8, Id>,
    warnings: &mut Vec<String>,
) -> (Person, Option<String>) {
    let get = |t: char| f.get(&t).cloned().unwrap_or_default();
    let mut p = Person {
        meta: meta.clone(),
        ..Person::default()
    };
    p.name.given = get('p');
    p.name.surname = get('l');
    p.name.birth_given = get('n');
    p.name.birth_surname = get('q');
    if p.name.birth_given == p.name.given {
        p.name.birth_given.clear();
    }
    if p.name.birth_surname == p.name.surname {
        p.name.birth_surname.clear();
    }
    p.name.nickname = get('N');
    p.name.title = get('T');
    p.name.suffix = get('J');

    match f.get(&'g').map(String::as_str) {
        Some("m") => p.gender = Some(Gender::Male),
        Some("f") => p.gender = Some(Gender::Female),
        Some(g) if g.starts_with('o') => {
            p.gender = Some(Gender::Other);
            p.gender_description = g[1..].trim().to_owned();
        }
        Some(g) => warnings.push(format!("{fe_id} has an unknown gender {g:?}")),
        None => {}
    }
    p.deceased = f.get(&'z').is_some_and(|z| z == "1");

    let who = fe_id.to_owned();
    p.birth = make_event(f, Some('b'), Some('v'), &who, warnings);
    p.death = make_event(f, Some('d'), Some('y'), &who, warnings);
    p.death_cause = get('Z');
    p.burial = make_event(f, Some('F'), Some('U'), &who, warnings);
    p.birth_order = f.get(&'O').and_then(|o| o.parse().ok());

    if let Some(r) = f.get(&'R') {
        p.pet = Some(match r.as_str() {
            "1" => "Pet".to_owned(),
            other => match other.strip_prefix('o') {
                Some(text) if !text.is_empty() => text.to_owned(),
                _ => capitalise(other),
            },
        });
    }
    p.colour = get('G');
    p.flag = get('H').to_uppercase();

    let c = &mut p.contact;
    c.email = get('e');
    c.website = get('w');
    c.blog = get('B');
    c.photo_site = get('P');
    c.home_phone = get('t');
    c.work_phone = get('k');
    c.mobile_phone = get('u');
    c.address = get('a');
    c.other = get('C');

    let b = &mut p.bio;
    b.profession = get('j');
    b.company = get('E');
    b.interests = get('I');
    b.activities = get('A');
    b.notes = get('o');

    for (n, field) in field_ids {
        let tag = char::from(b'0' + n);
        if let Some(v) = f.get(&tag) {
            p.custom.insert(*field, v.clone());
        }
    }
    p.external_ids.insert("familyecho".into(), fe_id.to_owned());
    // Keep tags this importer doesn't know (such as Family Echo's undocumented `^`), so
    // nothing in the export is lost.
    let unknown: serde_json::Map<String, serde_json::Value> = f
        .iter()
        .filter(|(t, _)| !KNOWN_PERSON_TAGS.contains(**t) && !t.is_ascii_digit())
        .map(|(t, v)| (t.to_string(), serde_json::Value::String(v.clone())))
        .collect();
    if !unknown.is_empty() {
        p.extra
            .insert("familyscript".into(), serde_json::Value::Object(unknown));
    }

    let image = f
        .get(&'r')
        .and_then(|r| r.split_whitespace().next())
        .map(str::to_owned);
    (p, image)
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn parent_kind(tag: Option<&str>) -> (ParentKind, String) {
    let Some(tag) = tag else {
        return (ParentKind::Biological, String::new());
    };
    let kind = match tag.chars().next() {
        Some('a') => ParentKind::Adopted,
        Some('d') => ParentKind::Guardian,
        Some('s') => ParentKind::Step,
        Some('f') => ParentKind::Foster,
        Some('r') => ParentKind::Surrogate,
        Some('g') => ParentKind::Godparent,
        Some('o') => return (ParentKind::Other, tag[1..].trim().to_owned()),
        _ => ParentKind::Biological,
    };
    (kind, String::new())
}

fn partnership_kind(tag: &str) -> (PartnershipKind, String) {
    let kind = match tag.chars().next() {
        Some('m') => PartnershipKind::Married,
        Some('e') => PartnershipKind::Engaged,
        Some('r') => PartnershipKind::Relationship,
        Some('f') => PartnershipKind::Friendship,
        Some('d') => PartnershipKind::Divorced,
        Some('s') => PartnershipKind::Separated,
        Some('a') => PartnershipKind::Annulled,
        Some('n') => PartnershipKind::Remarried,
        Some('c') => PartnershipKind::Reconciled,
        Some('o') => return (PartnershipKind::Other, tag[1..].trim().to_owned()),
        _ => return (PartnershipKind::Other, tag.to_owned()),
    };
    (kind, String::new())
}

/// Attaches Family Echo photos. `load` returns the bytes of `image-<id>.jpg`, if available.
/// Returns how many were attached.
pub fn attach_images(
    import: &mut Import,
    ids: &mut IdSource,
    now: Timestamp,
    mut load: impl FnMut(&str) -> Option<Vec<u8>>,
) -> usize {
    let mut attached = 0;
    for (person, image) in &import.images {
        let Some(bytes) = load(image) else {
            import.warnings.push(format!(
                "Photo image-{image}.jpg wasn't found next to the file"
            ));
            continue;
        };
        let id = ids.new_id();
        let file = format!("media/{id}.jpg");
        import.document.tree.media.insert(
            id,
            Media {
                meta: Meta::new(now),
                file: file.clone(),
                mime: "image/jpeg".into(),
                name: "Photo".into(),
                people: vec![*person],
                sha256: sha256_hex(&bytes),
                ..Media::default()
            },
        );
        if let Some(p) = import.document.tree.people.get_mut(person) {
            p.photo = Some(id);
        }
        import.document.media.insert(file, bytes);
        attached += 1;
    }
    attached
}
