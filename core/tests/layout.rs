//! Layout checks: concrete placements on the fixture family, and properties that must hold for
//! any tree (no overlaps, deterministic, each person drawn once).

mod common;

use std::collections::BTreeMap;

use bloodline_core::edit::{Clock, Editor, IdSource, Relative};
use bloodline_core::layout::{
    BOX_WIDTH, Fill, Layout, LayoutOptions, LineKind, PARTNER_GAP, PersonBox, Role, SIBLING_GAP,
    box_names, fill, grey_out, layout,
};
use bloodline_core::model::{
    ColourBy, Gender, Id, NameSettings, NameShow, ParentKind, Person, Timestamp,
};
use common::fixture;

fn check_properties(l: &Layout, focus: Id) {
    assert!(
        l.boxes
            .iter()
            .any(|b| b.person == focus && b.role == Role::Focus)
    );
    let mut seen = BTreeMap::new();
    for b in &l.boxes {
        assert!(
            b.x.is_finite() && b.y.is_finite() && b.x >= -0.001 && b.y >= -0.001,
            "{b:?}"
        );
        if b.role != Role::Ghost {
            assert!(
                seen.insert(b.person, ()).is_none(),
                "{} drawn twice",
                b.person
            );
        }
    }
    for (i, a) in l.boxes.iter().enumerate() {
        for b in &l.boxes[i + 1..] {
            if a.y == b.y {
                assert!(
                    (a.x - b.x).abs() >= BOX_WIDTH + SIBLING_GAP.min(PARTNER_GAP) - 0.001,
                    "overlap: {} at {} and {} at {}",
                    a.person,
                    a.x,
                    b.person,
                    b.x
                );
            }
        }
    }
    for line in &l.lines {
        assert!(line.points.len() >= 2);
        assert!(
            line.points
                .iter()
                .all(|(x, y)| x.is_finite() && y.is_finite())
        );
        // No kinks: a child line's horizontal run is either absent or clearly visible.
        if matches!(line.kind, LineKind::Child | LineKind::ChildOther) {
            for w in line.points.windows(2) {
                let run = (w[0].0 - w[1].0).abs();
                assert!(
                    run < 0.001 || run > 12.0 || (w[0].1 - w[1].1).abs() > 0.001,
                    "a {run} kink in {line:?}"
                );
            }
        }
    }
}

fn find(l: &Layout, id: Id) -> &PersonBox {
    l.box_of(id).unwrap_or_else(|| panic!("{id} not in layout"))
}

#[test]
fn fixture_from_me() {
    let f = fixture();
    let tree = f.e.tree();
    let me = f.id("Me");
    let opts = LayoutOptions {
        show_labels: true,
        show_photos: false,
        ..LayoutOptions::default()
    };
    let l = layout(tree, me, &opts);
    check_properties(&l, me);

    let b = |n: &str| find(&l, f.id(n));
    // Parents a row up, father left of mother, centred over their children.
    assert!(b("Don").y < b("Me").y && b("Don").y == b("Mary").y);
    assert!(b("Don").x < b("Mary").x);
    // Siblings on my row, in birth order: Sue (1985) before me, twin Tom after.
    assert_eq!(b("Sue").y, b("Me").y);
    assert!(b("Sue").x < b("Me").x);
    // My husband sits right beside me.
    assert_eq!(b("Hugo").y, b("Me").y);
    assert!((b("Hugo").x - (b("Me").x + BOX_WIDTH + PARTNER_GAP)).abs() < 0.001);
    // Children below, grandchildren further down.
    assert!(b("Kim").y > b("Me").y && b("Gabe").y > b("Kim").y);
    // Grandparents two rows up; the paternal ones on the left.
    assert!(b("Al").y < b("Don").y);
    assert!(b("Gus").y < b("Al").y);
    // Aunt Ann sits on the father's (left) side.
    assert!(b("Ann").x < b("Don").x);
    // Labels are filled in.
    assert_eq!(b("Ann").label, "aunt");
    assert_eq!(b("Me").label, "you");
    // A step child gets a dashed line from the step set when both ends are drawn? Fay is a
    // foster child with Me as only parent: she hangs under me.
    assert!(b("Fay").y > b("Me").y);
}

#[test]
fn generation_limits() {
    let f = fixture();
    let me = f.id("Me");
    let opts = LayoutOptions {
        parents: 1,
        children: 1,
        others: 0,
        show_labels: false,
        show_photos: false,
    };
    let l = layout(f.e.tree(), me, &opts);
    check_properties(&l, me);
    assert!(l.box_of(f.id("Don")).is_some());
    assert!(
        l.box_of(f.id("Al")).is_none(),
        "grandparents beyond the limit"
    );
    assert!(l.box_of(f.id("Kim")).is_some());
    assert!(
        l.box_of(f.id("Gabe")).is_none(),
        "grandchildren beyond the limit"
    );
    assert!(
        l.box_of(f.id("Sue")).is_none(),
        "no siblings with others = 0"
    );
}

#[test]
fn every_focus_in_the_fixture() {
    let f = fixture();
    let tree = f.e.tree();
    for opts in [
        LayoutOptions::default(),
        LayoutOptions {
            parents: 5,
            children: 5,
            others: 3,
            show_labels: true,
            show_photos: true,
        },
        LayoutOptions {
            parents: 0,
            children: 0,
            others: 0,
            show_labels: false,
            show_photos: false,
        },
    ] {
        for (&id, _) in tree.living_people() {
            let l = layout(tree, id, &opts);
            check_properties(&l, id);
            assert_eq!(l, layout(tree, id, &opts), "deterministic");
        }
    }
}

/// A small deterministic random number generator, so the property test needs no crates.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

fn random_tree(seed: u64, steps: usize) -> (Editor, Vec<Id>) {
    let mut rng = Lcg(seed);
    let (mut e, me) = Editor::new_tree(
        "Random",
        IdSource::Sequential(seed as u128 * 1_000_000),
        Clock::Stepping(Timestamp::from_millis(0)),
    );
    let mut people = vec![me];
    for _ in 0..steps {
        let who = people[rng.next(people.len())];
        let gender = [Some(Gender::Female), Some(Gender::Male), None][rng.next(3)];
        let result = match rng.next(10) {
            0..=2 => e.add_relative(who, Relative::Parent, gender),
            3 | 4 => e.add_relative(
                who,
                Relative::Partner {
                    current: rng.next(3) > 0,
                },
                gender,
            ),
            5..=7 => {
                let partners = e.tree().partnerships_of(who);
                let with = partners
                    .get(rng.next(partners.len() + 1))
                    .and_then(|(_, p)| p.other(who));
                e.add_relative(who, Relative::Child { with }, gender)
            }
            8 => e.add_relative(who, Relative::Sibling, gender),
            _ => {
                // Occasional odd links: cousin marriages, step and adoptive parent sets.
                let other = people[rng.next(people.len())];
                if rng.next(2) == 0 {
                    e.link_partners(who, other, true).map(|_| other)
                } else {
                    e.set_parents(who, 2, vec![other], ParentKind::Step, String::new())
                        .map(|_| other)
                }
            }
        };
        if let Ok(id) = result
            && !people.contains(&id)
        {
            people.push(id);
        }
    }
    (e, people)
}

#[test]
fn random_trees_hold_the_properties() {
    for seed in 1..=40 {
        let (e, people) = random_tree(seed, 60);
        let tree = e.tree();
        for (i, &focus) in people.iter().enumerate().step_by(7) {
            let opts = LayoutOptions {
                parents: 1 + (i % 4) as u8,
                children: 1 + (i % 3) as u8,
                others: (i % 3) as u8,
                show_labels: i % 2 == 0,
                show_photos: false,
            };
            let l = layout(tree, focus, &opts);
            check_properties(&l, focus);
            assert_eq!(l, layout(tree, focus, &opts), "seed {seed}: deterministic");
        }
    }
}

#[test]
fn labels_stay_relative_to_me() {
    let f = fixture();
    let l = layout(
        f.e.tree(),
        f.id("Al"),
        &LayoutOptions {
            show_labels: true,
            show_photos: false,
            ..LayoutOptions::default()
        },
    );
    assert_eq!(find(&l, f.id("Al")).label, "grandfather");
    assert_eq!(find(&l, f.id("Me")).label, "you");
    assert_eq!(find(&l, f.id("Don")).label, "father");
}

/// Nobody is drawn between two partners who are someone's parents in the view, so the line to
/// their children always starts between them.
fn check_parent_couples(l: &Layout, tree: &bloodline_core::Tree) {
    for a in l.boxes.iter().filter(|b| b.role == Role::Ancestor) {
        for (_, p) in tree.partnerships_of(a.person) {
            let Some(other) = p.other(a.person) else {
                continue;
            };
            let Some(b) = l
                .box_of(other)
                .filter(|b| b.role == Role::Ancestor && b.y == a.y)
            else {
                continue;
            };
            let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
            if let Some(between) = l.boxes.iter().find(|c| c.y == a.y && c.x > lo && c.x < hi) {
                panic!(
                    "{} is drawn between partners {} and {}",
                    tree.people[&between.person].display_name(),
                    tree.people[&a.person].display_name(),
                    tree.people[&other].display_name()
                );
            }
        }
    }
}

#[test]
fn nobody_between_parent_couples() {
    let f = fixture();
    let tree = f.e.tree();
    for others in 0..=3 {
        let opts = LayoutOptions {
            others,
            parents: 4,
            ..LayoutOptions::default()
        };
        for (&id, _) in tree.living_people() {
            check_parent_couples(&layout(tree, id, &opts), tree);
        }
    }
    for seed in 1..=40 {
        let (e, people) = random_tree(seed, 60);
        for (i, &focus) in people.iter().enumerate().step_by(5) {
            let opts = LayoutOptions {
                parents: 3,
                others: (i % 3) as u8,
                ..LayoutOptions::default()
            };
            check_parent_couples(&layout(e.tree(), focus, &opts), e.tree());
        }
    }
}

fn named(given: &str, surname: &str, birth_given: &str, birth_surname: &str) -> Person {
    let mut p = Person::default();
    p.name.given = given.into();
    p.name.surname = surname.into();
    p.name.birth_given = birth_given.into();
    p.name.birth_surname = birth_surname.into();
    p
}

fn names(p: &Person, f: impl FnOnce(&mut NameSettings)) -> ([String; 2], String) {
    let mut s = NameSettings::default();
    f(&mut s);
    box_names(p, &s)
}

#[test]
fn name_settings_word_the_box() {
    let p = named("Mary Alice", "Smith", "", "Jones");
    let lines = |r: ([String; 2], String)| r.0.map(|s| s.to_string());
    assert_eq!(lines(names(&p, |_| {})), ["Mary Alice", "Smith"]);
    assert_eq!(names(&p, |_| {}).1, "MS");
    let birth = names(&p, |s| s.show = NameShow::Birth);
    assert_eq!(birth.0, ["Mary Alice", "Jones"]);
    assert_eq!(birth.1, "MJ");
    assert_eq!(
        names(&p, |s| s.show = NameShow::NowAndBirth).0,
        ["Mary Alice", "Smith (Jones)"]
    );
    assert_eq!(
        names(&p, |s| s.show = NameShow::BirthAndNow).0,
        ["Mary Alice", "Jones (Smith)"]
    );
    assert_eq!(names(&p, |s| s.middle_names = false).0, ["Mary", "Smith"]);
    assert_eq!(
        names(&p, |s| s.given_first = false).0,
        ["Smith", "Mary Alice"]
    );

    // Unchanged surnames aren't repeated, and either name stands in for a missing other.
    let same = named("Tom", "Brown", "", "");
    assert_eq!(
        names(&same, |s| s.show = NameShow::NowAndBirth).0,
        ["Tom", "Brown"]
    );
    assert_eq!(
        names(&same, |s| s.show = NameShow::Birth).0,
        ["Tom", "Brown"]
    );
    let birth_only = named("", "", "Ann", "Lee");
    assert_eq!(names(&birth_only, |_| {}).0, ["Ann", "Lee"]);
    assert_eq!(
        names(&Person::default(), |_| {}),
        (["".into(), "".into()], "".into())
    );
}

#[test]
fn nicknames_follow_the_given_names() {
    let mut p = named("Robert James", "Hill", "", "");
    p.name.nickname = "Bob".into();
    assert_eq!(names(&p, |_| {}).0[0], "Robert James");
    assert_eq!(names(&p, |s| s.nicknames = true).0[0], "Robert James “Bob”");
    assert_eq!(
        names(&p, |s| {
            s.nicknames = true;
            s.middle_names = false;
        })
        .0[0],
        "Robert “Bob”"
    );
    p.name.nickname = "Robert".into();
    assert_eq!(names(&p, |s| s.nicknames = true).0[0], "Robert James");
}

#[test]
fn colour_by_picks_the_fill() {
    let mut p = Person {
        gender: Some(Gender::Female),
        colour: "Green".into(),
        ..Person::default()
    };
    assert_eq!(fill(&p, ColourBy::Gender), Fill::Female);
    assert_eq!(fill(&p, ColourBy::Living), Fill::Living);
    assert_eq!(fill(&p, ColourBy::Colour), Fill::Label(0xbfe3b4));
    assert_eq!(fill(&p, ColourBy::None), Fill::Plain);
    p.deceased = true;
    p.colour = "#C0392B".into();
    assert_eq!(fill(&p, ColourBy::Living), Fill::Deceased);
    assert_eq!(fill(&p, ColourBy::Colour), Fill::Label(0xc0392b));
    for bad in ["", "teal", "#12345", "#12345g", "c0392b"] {
        p.colour = bad.into();
        assert_eq!(fill(&p, ColourBy::Colour), Fill::Plain, "{bad}");
    }
    p.gender = None;
    assert_eq!(fill(&p, ColourBy::Gender), Fill::UnknownGender);
}

#[test]
fn layout_uses_the_tree_settings() {
    let mut f = fixture();
    let focus = f.ids["Ann"];
    let mut s = f.e.tree().settings.clone();
    s.names.given_first = false;
    s.colour_by = ColourBy::None;
    f.e.update_settings(s).unwrap();
    let l = layout(f.e.tree(), focus, &LayoutOptions::default());
    // Fixture people have only given names, so the surname line on top is empty.
    assert_eq!(find(&l, focus).names, ["", "Ann"]);
    assert!(l.boxes.iter().all(|b| b.fill == Fill::Plain));
}

#[test]
fn parents_sit_a_partner_gap_apart_over_their_child() {
    let (mut e, me) = Editor::new_tree(
        "Parents",
        IdSource::Sequential(0),
        Clock::Stepping(Timestamp::from_millis(0)),
    );
    let dad = e
        .add_relative(me, Relative::Parent, Some(Gender::Male))
        .unwrap();
    let mum = e
        .add_relative(me, Relative::Parent, Some(Gender::Female))
        .unwrap();
    let l = layout(e.tree(), me, &LayoutOptions::default());
    let (d, m, c) = (find(&l, dad), find(&l, mum), find(&l, me));
    assert_eq!(m.x - (d.x + d.width), PARTNER_GAP);
    let drop = (d.x + d.width + m.x) / 2.0;
    assert_eq!(drop, c.x + c.width / 2.0, "the drop sits over the child");
}

#[test]
fn deceased_boxes_are_greyed() {
    // Grey of the same lightness, keeping a fifth of the colour.
    assert_eq!(grey_out(0x808080), 0x808080);
    assert_eq!(grey_out(0xff0000), 0x703d3d);
    assert_eq!(grey_out(0xdfeaf8), 0xe6e9eb);
    let mut f = fixture();
    let ann = f.ids["Ann"];
    let mut p = f.e.tree().people[&ann].clone();
    p.deceased = true;
    f.e.update_person(ann, p).unwrap();
    let l = layout(f.e.tree(), ann, &LayoutOptions::default());
    assert!(find(&l, ann).greyed());
    assert!(l.boxes.iter().all(|b| b.greyed() == b.deceased));
    let mut s = f.e.tree().settings.clone();
    s.colour_by = ColourBy::Living;
    f.e.update_settings(s).unwrap();
    let l = layout(f.e.tree(), ann, &LayoutOptions::default());
    assert!(!find(&l, ann).greyed(), "the deceased fill is grey already");
}

/// Places where one family's child line crosses another's: a horizontal run passing through the
/// inside of a vertical one.
fn crossings(l: &Layout) -> usize {
    let segs: Vec<((f64, f64), (f64, f64))> = l
        .lines
        .iter()
        .filter(|c| matches!(c.kind, LineKind::Child | LineKind::ChildOther) && c.points.len() == 2)
        .map(|c| (c.points[0], c.points[1]))
        .collect();
    let inside = |v: f64, a: f64, b: f64| v > a.min(b) + 0.5 && v < a.max(b) - 0.5;
    let mut n = 0;
    for h in segs.iter().filter(|s| (s.0.1 - s.1.1).abs() < 0.001) {
        for v in segs.iter().filter(|s| (s.0.0 - s.1.0).abs() < 0.001) {
            if inside(v.0.0, h.0.0, h.1.0) && inside(h.0.1, v.0.1, v.1.1) {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn child_lines_do_not_cross() {
    // The fixture has a son with an ex-partner and a wife whose children spread wide (Albert,
    // Olive and Betty): their rail used to run across the ex-partner's drop.
    let f = fixture();
    let tree = f.e.tree();
    // With two generations of other relatives, cousins' families can still interleave in the
    // up half (a placement limit, not a routing one).
    for others in 0..=1 {
        let opts = LayoutOptions {
            others,
            ..LayoutOptions::default()
        };
        for &id in tree.people.keys() {
            let l = layout(tree, id, &opts);
            let n = crossings(&l);
            let who = tree.people[&id].display_name();
            assert_eq!(n, 0, "{n} crossings from {who} with others {others}");
        }
    }
}
