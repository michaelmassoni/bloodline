//! GEDCOM import (5.5.1 and 7.0, including Family Echo's extensions).

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};

use serde_json::Value;
use uuid::Uuid;

use super::{Node, decode, parse, parse_date, write};
use crate::edit::IdSource;
use crate::file::{Document, FileError, sha256_hex};
use crate::model::{
    CustomField, Event, Gender, Id, Media, Meta, ParentKind, ParentSet, Partnership,
    PartnershipKind, Person, Timestamp, Tree, sorted,
};

#[derive(Debug)]
pub struct Import {
    pub document: Document,
    /// The tree's name, from the file header, if it has one.
    pub title: Option<String>,
    /// `(person, file path, is profile photo)` for each media file a person refers to. Pass
    /// to [`attach_media`] with a way to read the files.
    pub media: Vec<(Id, String, bool)>,
    pub warnings: Vec<String>,
}

/// Tags on INDI records this importer maps (others are kept verbatim; see `keep`).
const INDI_TAGS: &[&str] = &[
    "NAME",
    "SEX",
    "BIRT",
    "DEAT",
    "BURI",
    "OCCU",
    "RESI",
    "EMAIL",
    "PHON",
    "WWW",
    "ADDR",
    "NOTE",
    "OBJE",
    "FAMS",
    "FAMC",
    "UID",
    "_UID",
    "CHAN",
    "CREA",
    "RIN",
    "FACT",
    "_INTERESTS",
    "_ACTIVITIES",
    "_COLOR",
    "_FLAG",
    "_PET",
    "NICK",
];
const FAM_TAGS: &[&str] = &[
    "HUSB", "WIFE", "CHIL", "MARR", "DIV", "ANUL", "ENGA", "EVEN", "_CURRENT", "_PRIMARY", "NOTE",
    "CHAN", "CREA", "RIN", "UID", "_UID",
];

/// Keeps structures the importer doesn't map as GEDCOM text in `extra["gedcom"]`, so they can
/// be written back out on export.
fn keep(extra: &mut BTreeMap<String, Value>, nodes: Vec<&Node>) {
    let kept: Vec<Value> = nodes
        .into_iter()
        .map(|n| Value::String(write(std::slice::from_ref(n), super::Version::V7)))
        .collect();
    if !kept.is_empty() {
        extra.insert("gedcom".into(), Value::Array(kept));
    }
}

fn event(node: &Node) -> Event {
    let (date, mut phrase) = parse_date(node.value_of("DATE"));
    if let Some(p) = node.child("DATE").and_then(|d| d.child("PHRASE")) {
        phrase = p.value.clone();
    }
    Event {
        date,
        date_phrase: phrase,
        place: node.value_of("PLAC").to_owned(),
        note: node.value_of("NOTE").to_owned(),
        ..Event::default()
    }
}

fn parent_kind(pedi: &str) -> (ParentKind, String) {
    let lower = pedi.trim().to_lowercase();
    let kind = match lower.as_str() {
        "" | "birth" | "biological" | "natural" => ParentKind::Biological,
        "adopted" => ParentKind::Adopted,
        "foster" => ParentKind::Foster,
        "step" => ParentKind::Step,
        "guardian" => ParentKind::Guardian,
        "surrogate" => ParentKind::Surrogate,
        "godparent" => ParentKind::Godparent,
        "owner" => ParentKind::Owner,
        _ => return (ParentKind::Other, pedi.trim().to_owned()),
    };
    (kind, String::new())
}

/// Splits "Given /Surname/ Suffix" into its parts.
fn split_name(name: &str) -> (String, String, String) {
    match (name.find('/'), name.rfind('/')) {
        (Some(a), Some(b)) if b > a => (
            name[..a].trim().to_owned(),
            name[a + 1..b].trim().to_owned(),
            name[b + 1..].trim().to_owned(),
        ),
        _ => (name.trim().to_owned(), String::new(), String::new()),
    }
}

pub fn import(bytes: &[u8], ids: &mut IdSource, now: Timestamp) -> Import {
    let mut warnings = Vec::new();
    let (text, utf8) = decode(bytes);
    if !utf8 {
        warnings.push("The file isn't UTF-8; accented letters may be wrong".into());
    }
    let (records, skipped) = parse(&text);
    if skipped > 0 {
        warnings.push(format!("Skipped {skipped} malformed lines"));
    }
    let by_xref: HashMap<&str, &Node> = records
        .iter()
        .filter_map(|r| r.xref.as_deref().map(|x| (x, r)))
        .collect();
    let head = records.iter().find(|r| r.tag == "HEAD");
    let title = head
        .map(|h| h.value_of("FILE"))
        .filter(|f| !f.is_empty())
        .map(|f| f.trim_end_matches(".ged").to_owned());

    let meta = Meta::new(now);
    let mut tree = Tree::new(ids.new_id(), title.clone().unwrap_or_default(), now);
    let mut person_of: HashMap<&str, Id> = HashMap::new();
    let mut media = Vec::new();
    let mut fields: BTreeMap<String, Id> = BTreeMap::new();

    for indi in records.iter().filter(|r| r.tag == "INDI") {
        let Some(xref) = indi.xref.as_deref() else {
            continue;
        };
        let uid = [indi.value_of("UID"), indi.value_of("_UID")]
            .into_iter()
            .find(|u| !u.is_empty())
            .map(str::to_owned);
        // A Bloodline export carries each person's id as their UID: reuse it.
        let id = uid
            .as_deref()
            .and_then(|u| Uuid::parse_str(u).ok())
            .filter(|u| !tree.people.contains_key(u))
            .unwrap_or_else(|| ids.new_id());
        person_of.insert(xref, id);

        let mut p = Person {
            meta: meta.clone(),
            ..Person::default()
        };
        let names: Vec<&Node> = indi.children_with("NAME").collect();
        if let Some(primary) = names
            .iter()
            .find(|n| n.value_of("TYPE").is_empty())
            .or(names.first())
        {
            let (given, surname, suffix) = split_name(&primary.value);
            let n = &mut p.name;
            n.given = Some(primary.value_of("GIVN"))
                .filter(|g| !g.is_empty())
                .map_or(given, str::to_owned);
            n.surname = Some(primary.value_of("SURN"))
                .filter(|s| !s.is_empty())
                .map_or(surname, str::to_owned);
            n.suffix = Some(primary.value_of("NSFX"))
                .filter(|s| !s.is_empty())
                .map_or(suffix, str::to_owned);
            n.title = primary.value_of("NPFX").to_owned();
            n.nickname = primary.value_of("NICK").to_owned();
            // A married name: Family Echo's _MARNM, or a GEDCOM 7 NAME with TYPE MARRIED.
            let married = Some(primary.value_of("_MARNM").to_owned())
                .filter(|m| !m.is_empty())
                .or_else(|| {
                    names
                        .iter()
                        .find(|x| x.value_of("TYPE").eq_ignore_ascii_case("MARRIED"))
                        .map(|x| {
                            let s = x.value_of("SURN");
                            if s.is_empty() {
                                split_name(&x.value).1
                            } else {
                                s.to_owned()
                            }
                        })
                });
            if let Some(m) = married
                && m != n.surname
            {
                n.birth_surname = std::mem::replace(&mut n.surname, m);
            }
        }
        if p.name.nickname.is_empty() {
            p.name.nickname = indi.value_of("NICK").to_owned();
        }
        p.gender = match indi.value_of("SEX").trim() {
            "M" => Some(Gender::Male),
            "F" => Some(Gender::Female),
            "X" => Some(Gender::Other),
            _ => None,
        };
        if let Some(b) = indi.child("BIRT") {
            p.birth = event(b);
        }
        if let Some(d) = indi.child("DEAT") {
            p.deceased = true;
            p.death = event(d);
            p.death_cause = d.value_of("CAUS").to_owned();
        }
        if let Some(b) = indi.child("BURI") {
            p.burial = event(b);
        }
        if let Some(o) = indi.child("OCCU") {
            p.bio.profession = o.value.clone();
            p.bio.company = o.value_of("AGNC").to_owned();
        }
        // Contact details: directly on the person, or under RESI.
        let mut phones = Vec::new();
        for holder in std::iter::once(indi).chain(indi.children_with("RESI")) {
            for c in &holder.children {
                match c.tag.as_str() {
                    "EMAIL" if p.contact.email.is_empty() => p.contact.email = c.value.clone(),
                    "WWW" if p.contact.website.is_empty() => p.contact.website = c.value.clone(),
                    "ADDR" if p.contact.address.is_empty() => {
                        let mut a = c.value.clone();
                        for part in ["ADR1", "ADR2", "CITY", "STAE", "POST", "CTRY"] {
                            let v = c.value_of(part);
                            if !v.is_empty() && !a.contains(v) {
                                if !a.is_empty() {
                                    a.push('\n');
                                }
                                a.push_str(v);
                            }
                        }
                        p.contact.address = a;
                    }
                    "PHON" => phones.push(c.value.clone()),
                    _ => {}
                }
            }
        }
        let mut phones = phones.into_iter();
        p.contact.home_phone = phones.next().unwrap_or_default();
        p.contact.mobile_phone = phones.next().unwrap_or_default();
        p.contact.work_phone = phones.next().unwrap_or_default();
        let notes: Vec<String> = indi
            .children_with("NOTE")
            .map(|n| match n.pointer().and_then(|x| by_xref.get(x)) {
                Some(shared) => shared.value.clone(),
                None => n.value.clone(),
            })
            .collect();
        p.bio.notes = notes.join("\n\n");
        p.bio.interests = indi.value_of("_INTERESTS").to_owned();
        p.bio.activities = indi.value_of("_ACTIVITIES").to_owned();
        p.colour = indi.value_of("_COLOR").to_owned();
        p.flag = indi.value_of("_FLAG").to_owned();
        if let Some(pet) = indi.child("_PET") {
            p.pet = Some(if pet.value.is_empty() {
                "Pet".into()
            } else {
                pet.value.clone()
            });
        }
        for fact in indi.children_with("FACT") {
            let label = fact.value_of("TYPE");
            let label = if label.is_empty() { "Fact" } else { label };
            let fid = *fields
                .entry(label.to_owned())
                .or_insert_with(|| ids.new_id());
            p.custom.insert(fid, fact.value.clone());
        }
        for (i, obje) in indi.children_with("OBJE").enumerate() {
            let record = obje
                .pointer()
                .and_then(|x| by_xref.get(x))
                .copied()
                .unwrap_or(obje);
            for file in record.children_with("FILE") {
                if !file.value.is_empty() {
                    media.push((id, file.value.clone(), i == 0));
                }
            }
        }
        p.external_ids.insert("gedcom".into(), format!("@{xref}@"));
        if let Some(u) = uid {
            p.external_ids.insert("gedcomUid".into(), u);
        }
        keep(
            &mut p.extra,
            indi.children
                .iter()
                .filter(|c| !INDI_TAGS.contains(&c.tag.as_str()))
                .collect(),
        );
        tree.people.insert(id, p);
    }

    for (label, fid) in &fields {
        tree.fields.insert(
            *fid,
            CustomField {
                meta: meta.clone(),
                label: label.clone(),
                order: None,
                ..CustomField::default()
            },
        );
    }
    let mut order = 1.0;
    let mut by_label: Vec<_> = tree.fields.values_mut().collect();
    by_label.sort_by(|a, b| a.label.cmp(&b.label));
    for f in by_label {
        f.order = Some(order);
        order += 1.0;
    }

    // Families: a partnership for each couple, and a parent set for each child.
    // child → [(position of this FAMC among the child's FAMCs, set)]
    let mut sets_of: BTreeMap<Id, Vec<(usize, ParentSet)>> = BTreeMap::new();
    for fam in records.iter().filter(|r| r.tag == "FAM") {
        let Some(fxref) = fam.xref.as_deref() else {
            continue;
        };
        let resolve = |tag: &str| -> Vec<Id> {
            fam.children_with(tag)
                .filter_map(|c| c.pointer().and_then(|x| person_of.get(x)).copied())
                .collect()
        };
        let mut parents = resolve("HUSB");
        parents.extend(resolve("WIFE"));
        let parents = sorted(parents);

        if let [a, b] = parents[..]
            && fam.value_of("_COPARENTS") != "Y"
        {
            let has = |t: &str| fam.child(t).is_some();
            let mut p = Partnership {
                meta: meta.clone(),
                people: vec![a, b],
                ..Partnership::default()
            };
            p.current = match fam.value_of("_CURRENT") {
                "Y" => true,
                "N" => false,
                _ => !(has("DIV") || has("ANUL")),
            };
            p.kind = if has("ANUL") {
                Some(PartnershipKind::Annulled)
            } else if has("DIV") {
                Some(PartnershipKind::Divorced)
            } else if has("MARR") {
                Some(PartnershipKind::Married)
            } else if has("ENGA") {
                Some(PartnershipKind::Engaged)
            } else if fam
                .children_with("EVEN")
                .any(|e| e.value_of("TYPE").eq_ignore_ascii_case("relationship"))
            {
                // Family Echo writes an unmarried couple's start date this way.
                Some(PartnershipKind::Relationship)
            } else {
                None
            };
            let mut kept = Vec::new();
            for c in &fam.children {
                let ev = &mut p.events;
                match c.tag.as_str() {
                    "MARR" => ev.marriage = event(c),
                    "DIV" => ev.divorce = event(c),
                    "ANUL" => ev.annulment = event(c),
                    "ENGA" => ev.engagement = event(c),
                    "EVEN" => match c.value_of("TYPE").to_lowercase().as_str() {
                        "relationship" | "start" => ev.start = event(c),
                        "ending" | "end" => ev.end = event(c),
                        "separation" => ev.separation = event(c),
                        "remarriage" => ev.remarriage = event(c),
                        "reconciliation" | "restart" => ev.restart = event(c),
                        _ => kept.push(c),
                    },
                    "NOTE" => p.notes = c.value.clone(),
                    t if FAM_TAGS.contains(&t) => {}
                    _ => kept.push(c),
                }
            }
            keep(&mut p.extra, kept);
            tree.partnerships.insert(ids.new_id(), p);
        } else if parents.len() > 2 {
            warnings.push(format!(
                "Family @{fxref}@ has more than two parents; only partnerships of two are kept"
            ));
        }

        if parents.is_empty() || parents.len() > 2 {
            continue;
        }
        for chil in fam.children_with("CHIL") {
            let Some(child_xref) = chil.pointer() else {
                continue;
            };
            let (Some(&child), Some(child_node)) =
                (person_of.get(child_xref), by_xref.get(child_xref))
            else {
                continue;
            };
            if parents.contains(&child) {
                warnings.push(format!("@{child_xref}@ is listed as their own parent"));
                continue;
            }
            // The child's FAMC for this family says how they are related (PEDI).
            let famcs: Vec<&Node> = child_node.children_with("FAMC").collect();
            let position = famcs
                .iter()
                .position(|f| f.pointer() == Some(fxref))
                .unwrap_or(famcs.len());
            let famc = famcs.get(position);
            let pedi = famc.map_or("", |f| f.value_of("PEDI"));
            let phrase = famc
                .and_then(|f| f.child("PEDI"))
                .map_or("", |p| p.value_of("PHRASE"));
            let frel = [chil.value_of("_FREL"), chil.value_of("_MREL")]
                .into_iter()
                .find(|r| !r.is_empty() && !r.eq_ignore_ascii_case("natural"))
                .unwrap_or("");
            let (kind, description) = match (pedi.to_uppercase().as_str(), frel) {
                ("OTHER", _) if !phrase.is_empty() => parent_kind(phrase),
                ("" | "BIRTH", f) if !f.is_empty() => parent_kind(f),
                (_, _) => parent_kind(pedi),
            };
            sets_of.entry(child).or_default().push((
                position,
                ParentSet {
                    meta: meta.clone(),
                    child: Some(child),
                    parents: parents.clone(),
                    kind: (kind != ParentKind::Biological).then_some(kind),
                    kind_description: description,
                    rank: 0,
                    ..ParentSet::default()
                },
            ));
        }
    }
    for (child, mut sets) in sets_of {
        sets.sort_by_key(|(pos, _)| *pos);
        if sets.len() > 3 {
            warnings.push(format!(
                "{} has more than three sets of parents; the first three are kept",
                tree.people[&child].display_name()
            ));
        }
        for (rank, (_, mut set)) in sets.into_iter().take(3).enumerate() {
            set.rank = rank as u8 + 1;
            tree.parent_sets.insert(ids.new_id(), set);
        }
    }

    // The starting person: Bloodline's _ROOT, Family Echo's SUBM pointing at a person, or the
    // first person in the file.
    let root = head.and_then(|h| {
        ["_ROOT", "SUBM"].iter().find_map(|t| {
            h.child(t)
                .and_then(Node::pointer)
                .and_then(|x| person_of.get(x))
        })
    });
    tree.settings.default_focus = root.copied().or_else(|| {
        records
            .iter()
            .find(|r| r.tag == "INDI")
            .and_then(|r| r.xref.as_deref())
            .and_then(|x| person_of.get(x).copied())
    });

    Import {
        document: Document {
            tree,
            media: BTreeMap::new(),
        },
        title,
        media,
        warnings,
    }
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().map(str::to_lowercase).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Attaches the media files people refer to. `load` returns a file's bytes given the path
/// written in the GEDCOM file. Returns how many files were attached.
pub fn attach_media(
    import: &mut Import,
    ids: &mut IdSource,
    now: Timestamp,
    mut load: impl FnMut(&str) -> Option<Vec<u8>>,
) -> usize {
    let mut attached = 0;
    let mut by_path: HashMap<String, Id> = HashMap::new();
    for (person, path, profile) in std::mem::take(&mut import.media) {
        let media_id = match by_path.get(&path) {
            Some(id) => *id,
            None => {
                let Some(bytes) = load(&path) else {
                    import
                        .warnings
                        .push(format!("Media file {path} wasn't found"));
                    continue;
                };
                let id = ids.new_id();
                let ext = path
                    .rsplit('.')
                    .next()
                    .filter(|e| e.len() <= 5)
                    .unwrap_or("bin")
                    .to_lowercase();
                let file = format!("media/{id}.{ext}");
                let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
                import.document.tree.media.insert(
                    id,
                    Media {
                        meta: Meta::new(now),
                        file: file.clone(),
                        mime: mime_for(&path).into(),
                        name,
                        sha256: sha256_hex(&bytes),
                        ..Media::default()
                    },
                );
                import.document.media.insert(file, bytes);
                by_path.insert(path.clone(), id);
                attached += 1;
                id
            }
        };
        let tree = &mut import.document.tree;
        if let Some(m) = tree.media.get_mut(&media_id)
            && !m.people.contains(&person)
        {
            m.people.push(person);
        }
        let is_image = tree
            .media
            .get(&media_id)
            .is_some_and(|m| m.mime.starts_with("image/"));
        if let Some(p) = tree.people.get_mut(&person)
            && profile
            && is_image
            && p.photo.is_none()
        {
            p.photo = Some(media_id);
        }
    }
    attached
}

/// Imports a GEDZIP (`.gdz`) archive: `gedcom.ged` (or the first `.ged`) plus its media.
pub fn import_gedzip(
    bytes: &[u8],
    ids: &mut IdSource,
    now: Timestamp,
) -> Result<Import, FileError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| FileError::NotBloodline(format!("not a GEDZIP archive ({e})")))?;
    let name = if zip.by_name("gedcom.ged").is_ok() {
        "gedcom.ged".to_owned()
    } else {
        zip.file_names()
            .find(|n| n.to_lowercase().ends_with(".ged"))
            .map(str::to_owned)
            .ok_or_else(|| FileError::Damaged("the archive has no .ged file".into()))?
    };
    let mut ged = Vec::new();
    zip.by_name(&name)?.read_to_end(&mut ged)?;
    let mut result = import(&ged, ids, now);
    attach_media(&mut result, ids, now, |path| {
        let path = path.trim_start_matches("./");
        let decoded = percent_decode(path);
        let mut out = Vec::new();
        for candidate in [path, decoded.as_str()] {
            if let Ok(mut f) = zip.by_name(candidate)
                && f.read_to_end(&mut out).is_ok()
            {
                return Some(out);
            }
        }
        None
    });
    Ok(result)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
