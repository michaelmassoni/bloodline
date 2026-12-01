//! GEDCOM round trips: everything GEDCOM can hold survives export and re-import, in both
//! versions and as GEDZIP with photos. Uses the invented fixture family.

mod common;

use std::collections::BTreeSet;

use bloodline_core::edit::IdSource;
use bloodline_core::file::Document;
use bloodline_core::gedcom::{Version, export, import};
use bloodline_core::model::{Id, Media, Meta, Timestamp, Tree};
use common::fixture;

fn now() -> Timestamp {
    Timestamp::from_millis(1_764_556_000_000)
}

/// A description of everything GEDCOM is expected to carry, independent of ids.
fn summary(t: &Tree) -> BTreeSet<String> {
    let name = |id: &Id| t.people[id].display_name();
    let mut out = BTreeSet::new();
    for (id, p) in t.living_people() {
        out.insert(format!(
            "person {} | {:?} | {} | {:?} {:?} {} | dead {} {:?} {} | {} | {} | {} {} {}",
            p.display_name(),
            p.gender,
            p.name.birth_surname,
            p.birth.date,
            p.birth.date_phrase,
            p.birth.place,
            p.is_deceased(),
            p.death.date,
            p.death_cause,
            p.bio.profession,
            p.bio.notes,
            p.contact.email,
            p.contact.address,
            p.name.nickname,
        ));
        for (_, s) in t.parent_sets_of(*id) {
            let mut parents: Vec<String> = s.parents.iter().map(name).collect();
            parents.sort();
            out.insert(format!(
                "parents of {} rank {} {:?} {}: {:?}",
                p.display_name(),
                s.rank,
                s.kind(),
                s.kind_description,
                parents
            ));
        }
    }
    for p in t.partnerships.values().filter(|p| !p.meta.deleted) {
        let mut who: Vec<String> = p.people.iter().map(name).collect();
        who.sort();
        out.insert(format!(
            "partners {who:?} current {} kind {:?} marriage {:?} {} divorce {:?}",
            p.current,
            p.kind,
            p.events.marriage.date,
            p.events.marriage.place,
            p.events.divorce.date
        ));
    }
    out
}

fn sample_document() -> Document {
    let mut f = fixture();
    // Give the fixture some details worth carrying.
    let me = f.id("Me");
    let mut p = f.e.tree().people[&me].clone();
    p.name.surname = "Reyes".into();
    p.name.birth_surname = "Hale".into();
    p.name.nickname = "Jay".into();
    p.birth.place = "Melbourne, Victoria".into();
    p.bio.profession = "Nurse".into();
    p.bio.notes = "Line one\nLine two @ home".into();
    p.contact.email = "me@example.org".into();
    p.contact.address = "1 Example St\nMelbourne".into();
    f.e.update_person(me, p).unwrap();
    let gus = f.id("Gus");
    let mut p = f.e.tree().people[&gus].clone();
    p.death.date = Some("../1970".parse().unwrap());
    p.death_cause = "Old age".into();
    p.birth.date = Some("1902-03~".parse().unwrap());
    f.e.update_person(gus, p).unwrap();
    f.e.document().clone()
}

fn round_trip(doc: &Document, version: Version) -> Tree {
    let text = export::export(doc, version);
    let imported = import::import(text.as_bytes(), &mut IdSource::Sequential(9_000_000), now());
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    imported.document.tree
}

#[test]
fn gedcom_7_round_trip() {
    let doc = sample_document();
    let back = round_trip(&doc, Version::V7);
    let (a, b) = (summary(&doc.tree), summary(&back));
    let missing: Vec<_> = a.difference(&b).collect();
    let extra: Vec<_> = b.difference(&a).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing {missing:#?}\nextra {extra:#?}"
    );
    // People keep their ids through UID.
    assert_eq!(
        doc.tree
            .living_people()
            .map(|(id, _)| *id)
            .collect::<BTreeSet<_>>(),
        back.living_people()
            .map(|(id, _)| *id)
            .collect::<BTreeSet<_>>()
    );
    assert_eq!(back.settings.default_focus, doc.tree.settings.default_focus);
}

#[test]
fn gedcom_551_round_trip() {
    let doc = sample_document();
    let back = round_trip(&doc, Version::V551);
    let (a, b) = (summary(&doc.tree), summary(&back));
    let missing: Vec<_> = a.difference(&b).collect();
    let extra: Vec<_> = b.difference(&a).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing {missing:#?}\nextra {extra:#?}"
    );
}

#[test]
fn export_is_valid_looking_gedcom() {
    let doc = sample_document();
    let text = export::export(&doc, Version::V7);
    assert!(text.starts_with("0 HEAD\n1 GEDC\n2 VERS 7.0\n"));
    assert!(text.ends_with("0 TRLR\n"));
    assert!(text.contains("1 NAME Me /Hale/\n"));
    assert!(text.contains("2 TYPE MARRIED"));
    assert!(text.contains("2 PEDI ADOPTED"), "Ari is adopted");
    assert!(
        text.contains("2 PEDI OTHER\n3 PHRASE godparent"),
        "Gail is a godparent"
    );
    assert!(text.contains("2 DATE BEF 1970"));
    assert!(text.contains("2 DATE ABT MAR 1902"));
    assert!(text.contains("2 CONT Line two @ home"));
    let old = export::export(&doc, Version::V551);
    assert!(
        old.contains("2 VERS 5.5.1")
            && old.contains("1 CHAR UTF-8")
            && old.contains("2 _MARNM Reyes")
    );
    // Deterministic.
    assert_eq!(text, export::export(&doc, Version::V7));
}

#[test]
fn gedzip_carries_photos() {
    let mut doc = sample_document();
    let me = doc
        .tree
        .people
        .iter()
        .find(|(_, p)| p.name.given == "Me")
        .map(|(id, _)| *id)
        .unwrap();
    let mid = Id::from_u128(77);
    let file = format!("media/{mid}.jpg");
    doc.tree.media.insert(
        mid,
        Media {
            meta: Meta::new(now()),
            file: file.clone(),
            mime: "image/jpeg".into(),
            people: vec![me],
            ..Media::default()
        },
    );
    doc.tree.people.get_mut(&me).unwrap().photo = Some(mid);
    doc.media.insert(file, b"jpeg bytes".to_vec());
    let bytes = export::export_gedzip(&doc).unwrap();
    let back = import::import_gedzip(&bytes, &mut IdSource::Sequential(5_000_000), now()).unwrap();
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    let p = &back.document.tree.people[&me];
    let photo = &back.document.tree.media[&p.photo.expect("photo kept")];
    assert_eq!(back.document.media[&photo.file], b"jpeg bytes");
}

#[test]
fn family_echo_style_gedcom() {
    let ged = "0 HEAD\n1 SOUR Family Echo\n1 FILE The Smiths\n1 GEDC\n2 VERS 5.5.1\n2 FORM LINEAGE-LINKED\n1 SUBM @I2@\n1 CHAR UTF-8\n\
0 @I1@ INDI\n1 NAME Ann /Jones/\n2 GIVN Ann\n2 SURN Jones\n2 _MARNM Smith\n1 SEX F\n1 DEAT Y\n1 FAMS @F1@\n\
0 @I2@ INDI\n1 NAME Bob /Smith/\n1 SEX M\n1 FAMS @F1@\n\
0 @I3@ INDI\n1 NAME Cy /Smith/\n1 SEX M\n1 BIRT\n2 DATE ABT 1990\n1 FAMC @F1@\n2 PEDI adopted\n\
0 @F1@ FAM\n1 HUSB @I2@\n1 WIFE @I1@\n1 CHIL @I3@\n1 EVEN\n2 TYPE Relationship\n2 DATE 6 NOV 1985\n1 _CURRENT N\n1 _PRIMARY N\n0 TRLR\n";
    let r = import::import(ged.as_bytes(), &mut IdSource::Sequential(0), now());
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(r.title.as_deref(), Some("The Smiths"));
    let t = &r.document.tree;
    let find = |n: &str| {
        t.people
            .iter()
            .find(|(_, p)| p.name.given == n)
            .map(|(id, _)| *id)
            .unwrap()
    };
    let ann = &t.people[&find("Ann")];
    assert_eq!(
        (ann.name.surname.as_str(), ann.name.birth_surname.as_str()),
        ("Smith", "Jones")
    );
    assert!(ann.deceased);
    let (_, p) = t.partnership_between(find("Ann"), find("Bob")).unwrap();
    assert!(!p.current);
    assert_eq!(
        p.kind,
        Some(bloodline_core::model::PartnershipKind::Relationship)
    );
    assert_eq!(p.events.start.date.unwrap().to_string(), "1985-11-06");
    assert_eq!(
        t.parent_sets_of(find("Cy"))[0].1.kind(),
        bloodline_core::model::ParentKind::Adopted
    );
    assert_eq!(
        t.settings.default_focus,
        Some(find("Bob")),
        "SUBM points at the starting person"
    );
}
