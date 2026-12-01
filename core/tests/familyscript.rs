//! FamilyScript import, checked against the example in Family Echo's format documentation and
//! the edge cases its rules describe. All people here are invented.

use bloodline_core::edit::IdSource;
use bloodline_core::file;
use bloodline_core::import::familyscript::{attach_images, import};
use bloodline_core::model::{Gender, Id, ParentKind, PartnershipKind, Person, Timestamp, Tree};
use bloodline_core::validate::validate;

const SPEC_EXAMPLE: &str = "\
iR3QK8\tpMary Alice\tlSmith\tqJones\tgf\tb19680714\tsMU2MO\tjDoctor
iMU2MO\tpJohn\tlSmith\tgm\tb19650327\tsR3QK8\tAPainting
iR3QK8\tfDKP41\ta123 Mass Ave\\nNew York 10024\\nUSA\tt212 123 4567\temary@smith.org
iDKP41\tpTodd\tlJones\tgm\tb19141000\tz1\td20020805\tr482934937 240 160\toDrinker
iF4KDT\tpPeter\tlBrown\tgm\tEAcme Corporation
pR3QK8 F4KDT\te1\tga\tm19940214\twLas Vegas\ta19940217
pDKP41 MU2MO\tge\tr19971000
";

fn now() -> Timestamp {
    Timestamp::from_millis(1_764_556_000_000)
}

fn run(text: &str) -> bloodline_core::import::familyscript::Import {
    import(text, "Test", &mut IdSource::Sequential(0), now())
}

fn by_fe<'a>(tree: &'a Tree, fe: &str) -> (Id, &'a Person) {
    tree.people
        .iter()
        .find(|(_, p)| p.external_ids.get("familyecho").map(String::as_str) == Some(fe))
        .map(|(id, p)| (*id, p))
        .unwrap_or_else(|| panic!("{fe} not imported"))
}

#[test]
fn spec_example() {
    let imp = run(SPEC_EXAMPLE);
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    let tree = &imp.document.tree;
    assert_eq!(tree.people.len(), 4);
    assert!(validate(tree).is_empty(), "{:?}", validate(tree));

    let (mary, m) = by_fe(tree, "R3QK8");
    assert_eq!(m.name.given, "Mary Alice");
    assert_eq!(m.name.surname, "Smith");
    assert_eq!(m.name.birth_surname, "Jones");
    assert_eq!(m.name.birth_given, "", "same as current, so not repeated");
    assert_eq!(m.gender, Some(Gender::Female));
    assert_eq!(m.birth.date.unwrap().to_string(), "1968-07-14");
    assert_eq!(m.bio.profession, "Doctor");
    // The second i line for R3QK8 adds facts to the first.
    assert_eq!(m.contact.address, "123 Mass Ave\nNew York 10024\nUSA");
    assert_eq!(m.contact.email, "mary@smith.org");
    assert_eq!(m.contact.home_phone, "212 123 4567");

    let (todd, t) = by_fe(tree, "DKP41");
    assert!(t.deceased);
    assert_eq!(t.birth.date.unwrap().to_string(), "1914-10");
    assert_eq!(t.death.date.unwrap().to_string(), "2002-08-05");
    assert_eq!(t.bio.notes, "Drinker");
    assert_eq!(imp.images, vec![(todd, "482934937".to_owned())]);

    let sets = tree.parent_sets_of(mary);
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].1.parents, vec![todd]);
    assert_eq!(sets[0].1.kind(), ParentKind::Biological);

    let (john, _) = by_fe(tree, "MU2MO");
    let (peter, _) = by_fe(tree, "F4KDT");
    let (_, current) = tree.partnership_between(mary, john).expect("mutual s");
    assert!(current.current);
    assert_eq!(current.kind, None);
    let (_, annulled) = tree.partnership_between(mary, peter).unwrap();
    assert!(!annulled.current);
    assert_eq!(annulled.kind, Some(PartnershipKind::Annulled));
    assert_eq!(
        annulled.events.marriage.date.unwrap().to_string(),
        "1994-02-14"
    );
    assert_eq!(annulled.events.marriage.place, "Las Vegas");
    assert_eq!(
        annulled.events.annulment.date.unwrap().to_string(),
        "1994-02-17"
    );
    let (_, engaged) = tree.partnership_between(todd, john).unwrap();
    assert_eq!(engaged.kind, Some(PartnershipKind::Engaged));
    assert_eq!(
        engaged.events.engagement.date.unwrap().to_string(),
        "1997-10"
    );
    assert_eq!(tree.partnerships.len(), 3);

    assert_eq!(
        tree.settings.default_focus,
        Some(mary),
        "first person in the file"
    );
}

#[test]
fn import_is_deterministic_and_saves() {
    let a = run(SPEC_EXAMPLE);
    let b = run(SPEC_EXAMPLE);
    let bytes = file::to_bytes(&a.document).unwrap();
    assert_eq!(bytes, file::to_bytes(&b.document).unwrap());
    let opened = file::from_bytes(&bytes).unwrap();
    assert!(opened.issues.is_empty());
    assert_eq!(opened.document, a.document);
}

#[test]
fn rules_from_the_spec() {
    let text = "\
# comment lines and unknown lines are ignored
xNONSENSE
iA\tpAnn\tlOld\tlNew\tjBaker\tj
iB\tpBob\tmA\tfGHOST\tVa\tXC\tWoInformal
iC\tpCat\tgoNon-binary
iD\tpRex\tRdog\tmA
iE\tpEve\tKA\tQs
iF\tp\tb2000xx00\t3Blue\t9Tall
f3\tlFavourite colour\tO1.5
pA C\te2\tgoLife partnership\tb19900000~
pA ZED\te1
";
    let imp = run(text);
    let tree = &imp.document.tree;

    let (a, ann) = by_fe(tree, "A");
    assert_eq!(ann.name.surname, "New", "last occurrence wins");
    assert_eq!(ann.bio.profession, "", "an empty value unsets");

    let (b, _) = by_fe(tree, "B");
    let sets = tree.parent_sets_of(b);
    assert_eq!(sets.len(), 2, "unknown father GHOST dropped, set kept");
    assert_eq!(sets[0].1.parents, vec![a]);
    assert_eq!(sets[0].1.kind(), ParentKind::Adopted);
    assert_eq!(sets[1].1.kind(), ParentKind::Other);
    assert_eq!(sets[1].1.kind_description, "Informal");
    assert!(imp.warnings.iter().any(|w| w.contains("GHOST")));

    let (c, cat) = by_fe(tree, "C");
    assert_eq!(cat.gender, Some(Gender::Other));
    assert_eq!(cat.gender_description, "Non-binary");
    let (_, p) = tree.partnership_between(a, c).unwrap();
    assert!(p.current);
    assert_eq!(p.kind, Some(PartnershipKind::Other));
    assert_eq!(p.kind_description, "Life partnership");
    assert_eq!(p.events.start.date.unwrap().to_string(), "1990~");

    let (d, rex) = by_fe(tree, "D");
    assert_eq!(rex.pet.as_deref(), Some("Dog"));
    assert_eq!(tree.parent_sets_of(d)[0].1.kind(), ParentKind::Owner);

    let (e, _) = by_fe(tree, "E");
    let sets = tree.parent_sets_of(e);
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].1.rank, 1, "a lone third parent set becomes rank 1");
    assert_eq!(sets[0].1.kind(), ParentKind::Step);

    let (_, f) = by_fe(tree, "F");
    assert_eq!(f.birth.date, None);
    assert_eq!(f.birth.date_phrase, "2000xx00", "bad dates kept as text");
    assert!(imp.warnings.iter().any(|w| w.contains("2000xx00")));
    let labels: Vec<_> = f
        .custom
        .iter()
        .map(|(id, v)| (tree.fields[id].label.as_str(), v.as_str()))
        .collect();
    assert!(labels.contains(&("Favourite colour", "Blue")));
    assert!(labels.contains(&("Field 9", "Tall")));

    // ZED appears only on a p line, so they are included as an empty person.
    let (zed, _) = by_fe(tree, "ZED");
    assert!(!tree.partnership_between(a, zed).unwrap().1.current);

    assert!(validate(tree).is_empty(), "{:?}", validate(tree));
}

#[test]
fn photos_attach_when_found() {
    let mut imp = run(SPEC_EXAMPLE);
    let n = attach_images(&mut imp, &mut IdSource::Sequential(1000), now(), |id| {
        (id == "482934937").then(|| b"jpeg bytes".to_vec())
    });
    assert_eq!(n, 1);
    let (_, todd) = by_fe(&imp.document.tree, "DKP41");
    let media = &imp.document.tree.media[&todd.photo.unwrap()];
    assert!(imp.document.media.contains_key(&media.file));
    let bytes = file::to_bytes(&imp.document).unwrap();
    let opened = file::from_bytes(&bytes).unwrap();
    assert!(opened.issues.is_empty(), "{:?}", opened.issues);
    assert_eq!(opened.document.media[&media.file], b"jpeg bytes");
}

#[test]
fn unknown_tags_zero_dates_and_title() {
    let imp = run("# The Smiths\n#\niA\tpAnn\t^START\niB\tpBob\t^A\n\
                   pA B\te2\tgm\tm00000000\n");
    assert_eq!(imp.title.as_deref(), Some("The Smiths"));
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    let tree = &imp.document.tree;
    let (a, ann) = by_fe(tree, "A");
    assert_eq!(ann.extra["familyscript"]["^"], "START");
    let (b, _) = by_fe(tree, "B");
    let (_, p) = tree.partnership_between(a, b).unwrap();
    assert_eq!(p.events.marriage.date, None);
    assert_eq!(p.events.marriage.date_phrase, "unknown");
    // Unknown keys survive a save.
    let bytes = file::to_bytes(&imp.document).unwrap();
    let opened = file::from_bytes(&bytes).unwrap();
    assert_eq!(opened.document, imp.document);
}
