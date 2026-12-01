//! GEDCOM export: 7.0 (default) or 5.5.1, and GEDZIP (`.gdz`) with media.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};

use serde_json::Value;

use super::{Node, Version, parse, write, write_date};
use crate::file::{Document, FileError};
use crate::model::{Event, Gender, Id, ParentKind, Person};

fn node(tag: &str, value: impl Into<String>) -> Node {
    Node::new(tag, value)
}

fn with(mut n: Node, children: Vec<Node>) -> Node {
    n.children.extend(children);
    n
}

fn pointer(tag: &str, xref: &str) -> Node {
    node(tag, format!("@{xref}@"))
}

/// The event's DATE, PLAC and NOTE substructures (none for an empty event).
fn event_details(e: &Event, version: Version) -> Vec<Node> {
    let mut out = Vec::new();
    let phrase = match (&e.date, e.date_phrase.is_empty()) {
        (Some(d), true) => {
            let (value, phrase) = write_date(d, version);
            Some((value, phrase))
        }
        (Some(d), false) => Some((write_date(d, version).0, Some(e.date_phrase.clone()))),
        (None, false) => Some((String::new(), Some(e.date_phrase.clone()))),
        (None, true) => None,
    };
    if let Some((value, phrase)) = phrase {
        match (version, phrase) {
            (_, None) => out.push(node("DATE", value)),
            (Version::V7, Some(p)) => out.push(with(node("DATE", value), vec![node("PHRASE", p)])),
            (Version::V551, Some(p)) if value.is_empty() => {
                out.push(node("DATE", format!("({p})")))
            }
            (Version::V551, Some(p)) => out.push(node("DATE", format!("INT {value} ({p})"))),
        }
    }
    if !e.place.is_empty() {
        out.push(node("PLAC", e.place.replace('\n', ", ")));
    }
    if !e.note.is_empty() {
        out.push(node("NOTE", e.note.clone()));
    }
    out
}

fn event(tag: &str, e: &Event, version: Version) -> Option<Node> {
    (!e.is_empty()).then(|| with(node(tag, ""), event_details(e, version)))
}

/// Structures kept verbatim from an earlier GEDCOM import.
fn kept(extra: &BTreeMap<String, Value>) -> Vec<Node> {
    let Some(Value::Array(items)) = extra.get("gedcom") else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(Value::as_str)
        .flat_map(|text| parse(text).0)
        .collect()
}

fn pedi(kind: ParentKind, description: &str, version: Version) -> Option<Node> {
    let (v7, v551) = match kind {
        ParentKind::Biological | ParentKind::Surrogate => return None,
        ParentKind::Adopted => ("ADOPTED", "adopted"),
        ParentKind::Foster => ("FOSTER", "foster"),
        ParentKind::Step => ("OTHER", "step"),
        ParentKind::Guardian => ("OTHER", "guardian"),
        ParentKind::Godparent => ("OTHER", "godparent"),
        ParentKind::Owner => ("OTHER", "owner"),
        ParentKind::Other => ("OTHER", "other"),
    };
    let phrase = if description.is_empty() {
        v551.to_owned()
    } else {
        description.to_owned()
    };
    Some(match version {
        Version::V7 if v7 == "OTHER" => with(node("PEDI", v7), vec![node("PHRASE", phrase)]),
        Version::V7 => node("PEDI", v7),
        Version::V551 if kind == ParentKind::Other && !description.is_empty() => {
            node("PEDI", description)
        }
        Version::V551 => node("PEDI", v551),
    })
}

/// Writes the document as GEDCOM text.
pub fn export(document: &Document, version: Version) -> String {
    let tree = &document.tree;
    let people: Vec<(&Id, &Person)> = tree.living_people().collect();
    let xref: BTreeMap<Id, String> = people
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (**id, format!("I{}", i + 1)))
        .collect();

    // Families: one per partnership, plus one per distinct set of parents without one.
    struct Fam {
        parents: Vec<Id>,
        partnership: Option<Id>,
        children: Vec<(Id, Id)>, // (child, parent set)
    }
    let mut fams: Vec<Fam> = Vec::new();
    let mut fam_by_parents: BTreeMap<Vec<Id>, usize> = BTreeMap::new();
    for (pid, p) in tree.partnerships.iter().filter(|(_, p)| !p.meta.deleted) {
        if p.people.len() == 2 && p.people.iter().all(|x| xref.contains_key(x)) {
            fam_by_parents.insert(p.people.clone(), fams.len());
            fams.push(Fam {
                parents: p.people.clone(),
                partnership: Some(*pid),
                children: Vec::new(),
            });
        }
    }
    let mut sets: Vec<(&Id, &crate::model::ParentSet)> = tree
        .parent_sets
        .iter()
        .filter(|(_, s)| !s.meta.deleted)
        .collect();
    sets.sort_by_key(|(id, s)| (s.child, s.rank, **id));
    for (sid, s) in sets {
        let Some(child) = s.child.filter(|c| xref.contains_key(c)) else {
            continue;
        };
        let parents: Vec<Id> = s
            .parents
            .iter()
            .copied()
            .filter(|p| xref.contains_key(p))
            .collect();
        if parents.is_empty() {
            continue;
        }
        let index = *fam_by_parents.entry(parents.clone()).or_insert_with(|| {
            fams.push(Fam {
                parents,
                partnership: None,
                children: Vec::new(),
            });
            fams.len() - 1
        });
        fams[index].children.push((child, *sid));
    }
    let fam_xref = |i: usize| format!("F{}", i + 1);

    // Media records for profile photos and attached files.
    let media: Vec<(&Id, &crate::model::Media)> = tree
        .media
        .iter()
        .filter(|(_, m)| !m.meta.deleted && document.media.contains_key(&m.file))
        .collect();
    let media_xref: BTreeMap<Id, String> = media
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (**id, format!("O{}", i + 1)))
        .collect();

    let mut records = Vec::new();
    let mut head = node("HEAD", "");
    let gedc = match version {
        Version::V7 => with(node("GEDC", ""), vec![node("VERS", "7.0")]),
        Version::V551 => with(
            node("GEDC", ""),
            vec![node("VERS", "5.5.1"), node("FORM", "LINEAGE-LINKED")],
        ),
    };
    head.children.push(gedc);
    head.children.push(with(
        node("SOUR", "BLOODLINE"),
        vec![
            node("VERS", env!("CARGO_PKG_VERSION")),
            node("NAME", "Bloodline"),
        ],
    ));
    if version == Version::V551 {
        head.children.push(node("CHAR", "UTF-8"));
        head.children.push(pointer("SUBM", "U1"));
        if !tree.name.is_empty() {
            head.children.push(node("FILE", tree.name.clone()));
        }
    }
    if let Some(root) = tree.settings.default_focus.and_then(|r| xref.get(&r)) {
        head.children.push(pointer("_ROOT", root));
    }
    records.push(head);
    if version == Version::V551 {
        let mut subm = with(node("SUBM", ""), vec![node("NAME", "Bloodline user")]);
        subm.xref = Some("U1".into());
        records.push(subm);
    }

    let field_label = |fid: &Id| {
        tree.fields
            .get(fid)
            .filter(|f| !f.meta.deleted)
            .map(|f| f.label.clone())
    };

    for (id, p) in &people {
        let mut indi = node("INDI", "");
        indi.xref = Some(xref[id].clone());
        let n = &p.name;
        let birth_surname = if n.birth_surname.is_empty() {
            &n.surname
        } else {
            &n.birth_surname
        };
        let given = if n.given.is_empty() {
            &n.birth_given
        } else {
            &n.given
        };
        let mut name_value = format!("{given} /{birth_surname}/");
        if !n.suffix.is_empty() {
            name_value.push(' ');
            name_value.push_str(&n.suffix);
        }
        let mut name = node("NAME", name_value.trim());
        for (tag, v) in [
            ("NPFX", &n.title),
            ("GIVN", given),
            ("NICK", &n.nickname),
            ("SURN", birth_surname),
            ("NSFX", &n.suffix),
        ] {
            if !v.is_empty() {
                name.children.push(node(tag, v.clone()));
            }
        }
        let married =
            !n.birth_surname.is_empty() && n.birth_surname != n.surname && !n.surname.is_empty();
        if married && version == Version::V551 {
            name.children.push(node("_MARNM", n.surname.clone()));
        }
        indi.children.push(name);
        if married && version == Version::V7 {
            indi.children.push(with(
                node("NAME", format!("{given} /{}/", n.surname)),
                vec![node("TYPE", "MARRIED"), node("SURN", n.surname.clone())],
            ));
        }
        indi.children.push(node(
            "SEX",
            match (p.gender, version) {
                (Some(Gender::Male), _) => "M",
                (Some(Gender::Female), _) => "F",
                (Some(Gender::Other), Version::V7) => "X",
                _ => "U",
            },
        ));
        if let Some(e) = event("BIRT", &p.birth, version) {
            indi.children.push(e);
        }
        if p.is_deceased() {
            let mut d = event("DEAT", &p.death, version).unwrap_or_else(|| node("DEAT", "Y"));
            if !p.death_cause.is_empty() {
                d.children.push(node("CAUS", p.death_cause.clone()));
            }
            indi.children.push(d);
        }
        if let Some(e) = event("BURI", &p.burial, version) {
            indi.children.push(e);
        }
        if !p.bio.profession.is_empty() || !p.bio.company.is_empty() {
            let mut o = node("OCCU", p.bio.profession.clone());
            if !p.bio.company.is_empty() {
                o.children.push(node("AGNC", p.bio.company.clone()));
            }
            indi.children.push(o);
        }
        let c = &p.contact;
        let mut resi = node("RESI", "");
        if !c.address.is_empty() {
            resi.children.push(node("ADDR", c.address.clone()));
        }
        for phone in [&c.home_phone, &c.mobile_phone, &c.work_phone] {
            if !phone.is_empty() {
                resi.children.push(node("PHON", phone.clone()));
            }
        }
        if !c.email.is_empty() {
            resi.children.push(node("EMAIL", c.email.clone()));
        }
        if !c.website.is_empty() {
            resi.children.push(node("WWW", c.website.clone()));
        }
        if !resi.children.is_empty() {
            indi.children.push(resi);
        }
        for (fid, value) in &p.custom {
            if let Some(label) = field_label(fid) {
                indi.children
                    .push(with(node("FACT", value.clone()), vec![node("TYPE", label)]));
            }
        }
        for (tag, v) in [
            ("_INTERESTS", &p.bio.interests),
            ("_ACTIVITIES", &p.bio.activities),
            ("_COLOR", &p.colour),
            ("_FLAG", &p.flag),
        ] {
            if !v.is_empty() {
                indi.children.push(node(tag, v.clone()));
            }
        }
        if let Some(pet) = &p.pet {
            indi.children.push(node("_PET", pet.clone()));
        }
        if !p.bio.notes.is_empty() {
            indi.children.push(node("NOTE", p.bio.notes.clone()));
        }
        // The profile photo first, then other files attached to the person.
        let mut objects: Vec<Id> = p
            .photo
            .filter(|m| media_xref.contains_key(m))
            .into_iter()
            .collect();
        for (mid, m) in &media {
            if m.people.contains(id) && !objects.contains(mid) {
                objects.push(**mid);
            }
        }
        for m in objects {
            indi.children.push(pointer("OBJE", &media_xref[&m]));
        }
        for (i, f) in fams.iter().enumerate() {
            if f.parents.contains(id) {
                indi.children.push(pointer("FAMS", &fam_xref(i)));
            }
        }
        // FAMC in parent-set rank order, with how the child is related.
        let mut famcs: Vec<(u8, usize, ParentKind, String)> = Vec::new();
        for (i, f) in fams.iter().enumerate() {
            for (child, sid) in &f.children {
                if child == *id {
                    let s = &tree.parent_sets[sid];
                    famcs.push((s.rank, i, s.kind(), s.kind_description.clone()));
                }
            }
        }
        famcs.sort_by_key(|(rank, i, _, _)| (*rank, *i));
        for (_, i, kind, description) in famcs {
            let mut famc = pointer("FAMC", &fam_xref(i));
            if let Some(pedi) = pedi(kind, &description, version) {
                famc.children.push(pedi);
            }
            indi.children.push(famc);
        }
        indi.children.push(node(
            if version == Version::V7 {
                "UID"
            } else {
                "_UID"
            },
            id.to_string(),
        ));
        indi.children.extend(kept(&p.extra));
        records.push(indi);
    }

    for (i, f) in fams.iter().enumerate() {
        let mut fam = node("FAM", "");
        fam.xref = Some(fam_xref(i));
        // HUSB is the male partner where there is one; otherwise the first.
        let mut parents = f.parents.clone();
        let gender = |x: &Id| tree.person(*x).and_then(|p| p.gender);
        if parents.len() == 2
            && gender(&parents[1]) == Some(Gender::Male)
            && gender(&parents[0]) != Some(Gender::Male)
        {
            parents.swap(0, 1);
        }
        match parents.as_slice() {
            [only] if gender(only) == Some(Gender::Female) => {
                fam.children.push(pointer("WIFE", &xref[only]))
            }
            [only] => fam.children.push(pointer("HUSB", &xref[only])),
            [a, b] => {
                fam.children.push(pointer("HUSB", &xref[a]));
                fam.children.push(pointer("WIFE", &xref[b]));
            }
            _ => {}
        }
        for (child, _) in &f.children {
            fam.children.push(pointer("CHIL", &xref[child]));
        }
        if let Some(p) = f.partnership.map(|pid| &tree.partnerships[&pid]) {
            let ev = &p.events;
            for (tag, e) in [
                ("ENGA", &ev.engagement),
                ("MARR", &ev.marriage),
                ("DIV", &ev.divorce),
                ("ANUL", &ev.annulment),
            ] {
                if let Some(n) = event(tag, e, version) {
                    fam.children.push(n);
                }
            }
            // A partnership whose type says married/divorced but has no event dates still
            // needs the event, so other programs see the marriage.
            use crate::model::PartnershipKind as K;
            let implied: &[&str] = match p.kind {
                Some(K::Married | K::Remarried | K::Reconciled) => &["MARR"],
                Some(K::Divorced) => &["MARR", "DIV"],
                Some(K::Annulled) => &["MARR", "ANUL"],
                Some(K::Engaged) => &["ENGA"],
                _ => &[],
            };
            for t in implied {
                if !fam.children.iter().any(|c| c.tag == *t) {
                    fam.children.push(node(t, "Y"));
                }
            }
            for (label, e) in [
                ("Relationship", &ev.start),
                ("Separation", &ev.separation),
                ("Reconciliation", &ev.restart),
                ("Remarriage", &ev.remarriage),
                ("Ending", &ev.end),
            ] {
                if !e.is_empty() {
                    let mut n = node("EVEN", "");
                    n.children.push(node("TYPE", label));
                    n.children.extend(event_details(e, version));
                    fam.children.push(n);
                }
            }
            if !p.notes.is_empty() {
                fam.children.push(node("NOTE", p.notes.clone()));
            }
            fam.children
                .push(node("_CURRENT", if p.current { "Y" } else { "N" }));
            fam.children.extend(kept(&p.extra));
        } else if f.parents.len() == 2 {
            // Two parents with no partnership record: say so, so re-importing doesn't invent one.
            fam.children.push(node("_COPARENTS", "Y"));
        }
        records.push(fam);
    }

    for (mid, m) in &media {
        let mut obje = node("OBJE", "");
        obje.xref = Some(media_xref[mid].clone());
        let form = match version {
            Version::V7 => m.mime.clone(),
            Version::V551 => m.file.rsplit('.').next().unwrap_or("").to_lowercase(),
        };
        let mut file = with(node("FILE", m.file.clone()), vec![node("FORM", form)]);
        if !m.name.is_empty() {
            file.children.push(node("TITL", m.name.clone()));
        }
        obje.children.push(file);
        records.push(obje);
    }
    records.push(node("TRLR", ""));
    write(&records, version)
}

/// Writes a GEDZIP archive: `gedcom.ged` (GEDCOM 7.0) and the media files it refers to.
pub fn export_gedzip(document: &Document) -> Result<Vec<u8>, FileError> {
    use zip::write::SimpleFileOptions;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().last_modified_time(zip::DateTime::default());
    zip.start_file("gedcom.ged", opts)?;
    zip.write_all(export(document, Version::V7).as_bytes())?;
    for m in document.tree.media.values().filter(|m| !m.meta.deleted) {
        if let Some(bytes) = document.media.get(&m.file) {
            zip.start_file(
                m.file.as_str(),
                opts.compression_method(zip::CompressionMethod::Stored),
            )?;
            zip.write_all(bytes)?;
        }
    }
    Ok(zip.finish()?.into_inner())
}
