//! How people and the links between them are put into words in the apps: the line under a
//! person's name, people lists for search and pickers, the names of partnership and parent
//! types, typed dates and birth order. Both apps use these, so they read the same.

use crate::date::FuzzyDate;
use crate::layout;
use crate::model::{Event, Gender, Id, ParentKind, Partnership, PartnershipKind, Person, Tree};
use crate::relationship::Relations;

/// Partnership types in the order the apps offer them. `None` is a plain "Partner".
pub const PARTNERSHIP_KINDS: [(&str, Option<PartnershipKind>); 11] = [
    ("Partner", None),
    ("Married", Some(PartnershipKind::Married)),
    ("Engaged", Some(PartnershipKind::Engaged)),
    ("Relationship", Some(PartnershipKind::Relationship)),
    ("Friendship", Some(PartnershipKind::Friendship)),
    ("Divorced", Some(PartnershipKind::Divorced)),
    ("Separated", Some(PartnershipKind::Separated)),
    ("Annulled", Some(PartnershipKind::Annulled)),
    ("Remarried", Some(PartnershipKind::Remarried)),
    ("Reconciled", Some(PartnershipKind::Reconciled)),
    ("Other", Some(PartnershipKind::Other)),
];

/// Parent-link types in the order the apps offer them.
pub const PARENT_KINDS: [(&str, ParentKind); 9] = [
    ("Biological", ParentKind::Biological),
    ("Adopted", ParentKind::Adopted),
    ("Foster", ParentKind::Foster),
    ("Step", ParentKind::Step),
    ("Guardian", ParentKind::Guardian),
    ("Surrogate", ParentKind::Surrogate),
    ("Godparent", ParentKind::Godparent),
    ("Owner (pets)", ParentKind::Owner),
    ("Other", ParentKind::Other),
];

/// Genders in the order the apps offer them; `None` is "Unknown".
pub const GENDERS: [(&str, Option<Gender>); 4] = [
    ("Unknown", None),
    ("Female", Some(Gender::Female)),
    ("Male", Some(Gender::Male)),
    ("Other", Some(Gender::Other)),
];

/// A partnership's type and whether it is over: "Married", "Partner · former".
pub fn partnership_status(p: &Partnership) -> String {
    let kind = PARTNERSHIP_KINDS
        .iter()
        .find(|(_, k)| *k == p.kind)
        .map_or("Partner", |(n, _)| n);
    if p.current {
        kind.to_owned()
    } else {
        format!("{kind} · former")
    }
}

/// What a parent is called among someone's parents: "Mother", "Godfather", "Guardian".
pub fn parent_role(kind: ParentKind, gender: Option<Gender>) -> &'static str {
    match (kind, gender) {
        (ParentKind::Owner, _) => "Owner",
        (ParentKind::Godparent, Some(Gender::Female)) => "Godmother",
        (ParentKind::Godparent, Some(Gender::Male)) => "Godfather",
        (ParentKind::Godparent, _) => "Godparent",
        (ParentKind::Guardian, _) => "Guardian",
        (_, Some(Gender::Female)) => "Mother",
        (_, Some(Gender::Male)) => "Father",
        _ => "Parent",
    }
}

/// The heading over one of a child's parent sets: "Parents", or "First Parents" and so on when
/// the child has more than one set.
pub fn parents_heading(rank: u8, several: bool) -> &'static str {
    match (rank, several) {
        (1, false) => "Parents",
        (1, true) => "First Parents",
        (2, _) => "Second Parents",
        _ => "Third Parents",
    }
}

/// The line under a person's name: who they are to "me" and their years, for example
/// "Your great-aunt · 1933–2001", "You · b. 1990" or just "b. 1990".
pub fn subtitle(tree: &Tree, id: Id) -> String {
    let Some(p) = tree.person(id) else {
        return String::new();
    };
    let mut parts = Vec::new();
    match tree.perspective() {
        Some(me) if me == id => parts.push("You".to_owned()),
        Some(me) => parts.push(format!("Your {}", Relations::new(tree, me).describe(id))),
        None => {}
    }
    let years = layout::years(p);
    if !years.is_empty() {
        parts.push(years);
    }
    parts.join(" · ")
}

/// An event's date as the user typed it or as Bloodline words it ("14 July 1968").
pub fn date_text(e: &Event) -> String {
    match &e.date {
        Some(d) => d.to_human(),
        None => e.date_phrase.clone(),
    }
}

/// Sets an event's date from typed text. Text Bloodline understands is stored as a date;
/// anything else is kept as written (and not used for sorting), and `false` is returned so the
/// app can say so. Empty text clears the date.
pub fn set_date_text(e: &mut Event, text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        e.date = None;
        e.date_phrase.clear();
        true
    } else if let Some(d) = FuzzyDate::parse_human(text) {
        e.date = Some(d);
        e.date_phrase.clear();
        true
    } else {
        e.date = None;
        e.date_phrase = text.to_owned();
        false
    }
}

/// What the apps say when a typed date was kept as text.
pub const DATE_KEPT_AS_TEXT: &str =
    "Saved the date as text: Bloodline didn't recognise it as a date";

/// Examples of dates Bloodline understands, for hints under date fields.
pub const DATE_HINT: &str = "For example: 14 July 1968, July 1968, about 1920, before 1953";

/// A person in a list (search results, "Existing partner…").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub id: Id,
    pub name: String,
    /// Who they are to "me" and their years: [`subtitle`].
    pub detail: String,
    /// Every name and the detail, lowercased, for matching.
    words: String,
}

impl Listed {
    /// Whether every word of `query` appears in the person's names or detail (ignoring case).
    /// An empty query matches everyone.
    pub fn matches(&self, query: &str) -> bool {
        query
            .to_lowercase()
            .split_whitespace()
            .all(|w| self.words.contains(w))
    }
}

fn listed(tree: &Tree, rel: Option<&Relations>, id: Id, p: &Person) -> Listed {
    let mut detail = Vec::new();
    if let Some(r) = rel {
        if tree.perspective() == Some(id) {
            detail.push("You".to_owned());
        } else {
            detail.push(r.describe(id));
        }
    }
    let years = layout::years(p);
    if !years.is_empty() {
        detail.push(years);
    }
    let detail = detail.join(" · ");
    let n = &p.name;
    let words = [
        &n.given,
        &n.surname,
        &n.birth_given,
        &n.birth_surname,
        &n.nickname,
        &p.display_name(),
        &detail,
    ]
    .iter()
    .map(|s| s.to_lowercase())
    .collect::<Vec<_>>()
    .join(" ");
    Listed {
        id,
        name: p.display_name(),
        detail,
        words,
    }
}

/// Everyone in the tree except `exclude`, sorted by name, for pickers and search.
pub fn people(tree: &Tree, exclude: &[Id]) -> Vec<Listed> {
    let rel = tree.perspective().map(|me| Relations::new(tree, me));
    let mut out: Vec<Listed> = tree
        .living_people()
        .filter(|(id, _)| !exclude.contains(id))
        .map(|(id, p)| listed(tree, rel.as_ref(), *id, p))
        .collect();
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    out
}

/// The people matching `query` (see [`Listed::matches`]), sorted by name.
pub fn search(tree: &Tree, query: &str, exclude: &[Id]) -> Vec<Listed> {
    people(tree, exclude)
        .into_iter()
        .filter(|l| l.matches(query))
        .collect()
}

/// Where a person comes among their siblings, and whether it can be changed by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BirthOrder {
    /// "2nd of 4".
    pub text: String,
    /// Whether "Born earlier" and "Born later" apply: only between siblings without birth
    /// dates, since dates decide the order otherwise.
    pub can_move_earlier: bool,
    pub can_move_later: bool,
}

/// The person's place among their siblings, or `None` without siblings.
pub fn birth_order(tree: &Tree, id: Id) -> Option<BirthOrder> {
    let order = tree.siblings_in_order(id);
    if order.len() < 2 {
        return None;
    }
    let at = order.iter().position(|p| *p == id)?;
    let dated = |p: Id| {
        tree.person(p)
            .and_then(|p| p.birth.date)
            .and_then(|d| d.sort_key())
            .is_some()
    };
    let movable = |n: Option<usize>| n.is_some_and(|n| !dated(order[n])) && !dated(id);
    Some(BirthOrder {
        text: format!("{} of {}", ordinal(at + 1), order.len()),
        can_move_earlier: movable(at.checked_sub(1)),
        can_move_later: movable(Some(at + 1).filter(|i| *i < order.len())),
    })
}

/// "1st", "2nd", "11th", "23rd".
pub fn ordinal(n: usize) -> String {
    match n {
        n if (11..=13).contains(&(n % 100)) => format!("{n}th"),
        n if n % 10 == 1 => format!("{n}st"),
        n if n % 10 == 2 => format!("{n}nd"),
        n if n % 10 == 3 => format!("{n}rd"),
        n => format!("{n}th"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Clock, Editor, IdSource, Relative};
    use crate::model::Timestamp;

    fn editor() -> (Editor, Id) {
        Editor::new_tree(
            "Test",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(1_700_000_000_000)),
        )
    }

    fn name(e: &mut Editor, id: Id, given: &str, surname: &str, birth: &str) {
        let mut p = e.tree().people[&id].clone();
        p.name.given = given.into();
        p.name.surname = surname.into();
        p.birth.date = FuzzyDate::parse_human(birth);
        e.update_person(id, p).unwrap();
    }

    #[test]
    fn subtitles_and_lists() {
        let (mut e, me) = editor();
        name(&mut e, me, "Jane", "Hale", "1990");
        let dad = e
            .add_relative(me, Relative::Parent, Some(Gender::Male))
            .unwrap();
        name(&mut e, dad, "Donald", "Hale", "1955");
        let t = e.tree();
        assert_eq!(subtitle(t, me), "You · b. 1990");
        assert_eq!(subtitle(t, dad), "Your father · b. 1955");

        let all = people(t, &[]);
        assert_eq!(
            all.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
            ["Donald Hale", "Jane Hale"]
        );
        assert_eq!(all[1].detail, "You · b. 1990");
        assert_eq!(people(t, &[me]).len(), 1);
        let found = search(t, "hale FATHER", &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, dad);
        assert_eq!(search(t, "", &[]).len(), 2);
        assert!(search(t, "smith", &[]).is_empty());
    }

    #[test]
    fn dates_typed_by_hand() {
        let mut e = Event::default();
        assert!(set_date_text(&mut e, " 14 July 1968 "));
        assert_eq!(date_text(&e), "14 July 1968");
        assert!(!set_date_text(&mut e, "the summer after the war"));
        assert_eq!(e.date, None);
        assert_eq!(date_text(&e), "the summer after the war");
        assert!(set_date_text(&mut e, ""));
        assert!(e.is_empty());
    }

    #[test]
    fn labels() {
        let p = Partnership {
            kind: Some(PartnershipKind::Married),
            current: false,
            ..Partnership::default()
        };
        assert_eq!(partnership_status(&p), "Married · former");
        assert_eq!(
            parent_role(ParentKind::Godparent, Some(Gender::Male)),
            "Godfather"
        );
        assert_eq!(
            parent_role(ParentKind::Adopted, Some(Gender::Female)),
            "Mother"
        );
        assert_eq!(parents_heading(1, false), "Parents");
        assert_eq!(parents_heading(2, true), "Second Parents");
        assert_eq!(
            [1, 2, 3, 4, 11, 12, 13, 21, 22, 111].map(ordinal),
            [
                "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "111th"
            ]
        );
    }

    #[test]
    fn birth_order_of_undated_siblings() {
        let (mut e, me) = editor();
        e.add_relative(me, Relative::Parent, None).unwrap();
        assert_eq!(birth_order(e.tree(), me), None);
        let sib = e.add_relative(me, Relative::Sibling, None).unwrap();
        let o = birth_order(e.tree(), me).unwrap();
        assert_eq!(o.text, "1st of 2");
        assert!(!o.can_move_earlier && o.can_move_later);
        name(&mut e, sib, "Tom", "Hale", "1990");
        let o = birth_order(e.tree(), me).unwrap();
        assert!(!o.can_move_earlier && !o.can_move_later);
    }
}
