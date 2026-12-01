//! Relationship labels relative to a focus person. The rules are in `docs/relationships.md`.
//!
//! [`Relations::of`] returns a structured [`Relationship`]; [`Relations::describe`] turns it into
//! English. Keeping the two apart lets translations replace only the wording later.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;

use crate::index::Index;
use crate::model::{Gender, Id, ParentKind, PartnershipKind, Person, Tree};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relationship {
    /// The focus person themselves.
    Myself,
    /// Related by descent: `up` generations from the focus to the closest common ancestor,
    /// `down` from there to the target.
    Blood {
        up: u32,
        down: u32,
        half: bool,
        twin: bool,
    },
    /// A parent through a non-kinship link (step, foster, guardian, godparent, owner, other).
    ParentFigure(ParentKind, String),
    /// A child through a non-kinship link.
    ChildFigure(ParentKind, String),
    Partner {
        current: bool,
        kind: Option<PartnershipKind>,
        late: bool,
    },
    ParentInLaw,
    SiblingInLaw,
    ChildInLaw,
    StepParent,
    StepChild,
    StepSibling,
    /// The partner of a blood aunt or uncle (and greats).
    AuntUncleByMarriage {
        up: u32,
        half: bool,
    },
    /// The partner of a blood relative: "cousin's husband".
    PartnerOfRelative {
        relative: Id,
        relation: Box<Relationship>,
    },
    /// A blood relative of the focus person's partner: "husband's cousin".
    RelativeOfPartner {
        partner: Id,
        relation: Box<Relationship>,
    },
    /// A blood relative of the partner of one of the focus person's blood relatives (or of
    /// their own ex-partner): "grandmother's husband's son".
    RelativeOfRelativesPartner {
        relative: Id,
        relation: Box<Relationship>,
        partner: Id,
        partner_relation: Box<Relationship>,
    },
    /// Connected only through several partnerships.
    ByMarriage,
    /// Not connected at all.
    Unrelated,
}

/// Distances computed once per focus person, reused for every target.
pub struct Relations<'a> {
    tree: Index<'a>,
    /// Ancestors already worked out, by person.
    ancestor_cache: RefCell<HashMap<Id, Rc<BTreeMap<Id, u32>>>>,
    /// Everyone reachable from the focus through parent and partner links.
    component: std::cell::OnceCell<HashSet<Id>>,
    focus: Id,
    focus_ancestors: BTreeMap<Id, u32>,
    /// Partners of blood relatives who aren't blood relatives themselves, closest first.
    /// Computed on first use.
    bridges: std::cell::OnceCell<Vec<(Id, Relationship, Id)>>,
}

/// Kinship parents of a person, from every kinship parent set.
fn kin_parents(tree: &Index, person: Id) -> BTreeSet<Id> {
    tree.parent_sets_of(person)
        .iter()
        .filter(|(_, s)| s.kind().is_kinship())
        .flat_map(|(_, s)| s.parents.iter().copied())
        .collect()
}

/// Every kinship ancestor of `person` (including themselves at 0) with the shortest distance.
fn ancestors(tree: &Index, person: Id) -> BTreeMap<Id, u32> {
    let mut dist = BTreeMap::from([(person, 0)]);
    let mut queue = VecDeque::from([person]);
    while let Some(x) = queue.pop_front() {
        let d = dist[&x];
        for p in kin_parents(tree, x) {
            if let std::collections::btree_map::Entry::Vacant(e) = dist.entry(p) {
                e.insert(d + 1);
                queue.push_back(p);
            }
        }
    }
    dist
}

/// Current partners, plus partners from partnerships ended only by death (still "current").
fn current_partners(tree: &Index, person: Id) -> Vec<Id> {
    tree.partnerships_of(person)
        .into_iter()
        .filter(|(_, p)| p.current)
        .filter_map(|(_, p)| p.other(person))
        .collect()
}

impl<'a> Relations<'a> {
    pub fn new(tree: &'a Tree, focus: Id) -> Self {
        let tree = Index::new(tree);
        let focus_ancestors = ancestors(&tree, focus);
        Self {
            tree,
            ancestor_cache: RefCell::default(),
            component: std::cell::OnceCell::new(),
            focus,
            focus_ancestors,
            bridges: std::cell::OnceCell::new(),
        }
    }

    /// A person's ancestors, computed once.
    fn ancestors_of(&self, person: Id) -> Rc<BTreeMap<Id, u32>> {
        if let Some(a) = self.ancestor_cache.borrow().get(&person) {
            return a.clone();
        }
        let a = Rc::new(ancestors(&self.tree, person));
        self.ancestor_cache.borrow_mut().insert(person, a.clone());
        a
    }

    /// Blood relationship between `from` (with precomputed ancestors) and `to`.
    fn blood(&self, from: Id, from_anc: &BTreeMap<Id, u32>, to: Id) -> Option<Relationship> {
        let to_anc = self.ancestors_of(to);
        let (ancestor, up, down) = from_anc
            .iter()
            .filter_map(|(id, a)| to_anc.get(id).map(|b| (*id, *a, *b)))
            .min_by_key(|(id, a, b)| (a + b, (*a).max(*b), *id))?;
        if up == 0 && down == 0 {
            return Some(Relationship::Myself);
        }
        let mut half = false;
        let mut twin = false;
        if up > 0 && down > 0 {
            // The two children of the common ancestor on each line decide full or half.
            let below = |anc: &BTreeMap<Id, u32>, d: u32| {
                anc.iter()
                    .filter(|(x, dx)| {
                        **dx == d - 1 && kin_parents(&self.tree, **x).contains(&ancestor)
                    })
                    .map(|(x, _)| *x)
                    .next()
            };
            if let (Some(a), Some(b)) = (below(from_anc, up), below(&to_anc, down)) {
                half = !self.full_siblings(a, b);
                if up == 1 && down == 1 && !half {
                    twin = self.same_birthday(from, to);
                }
            }
        }
        Some(Relationship::Blood {
            up,
            down,
            half,
            twin,
        })
    }

    fn full_siblings(&self, a: Id, b: Id) -> bool {
        let sets = |x: Id| -> Vec<Vec<Id>> {
            self.tree
                .parent_sets_of(x)
                .iter()
                .filter(|(_, s)| s.kind().is_kinship())
                .map(|(_, s)| s.parents.clone())
                .collect()
        };
        let sb = sets(b);
        sets(a).iter().any(|s| sb.contains(s))
    }

    fn same_birthday(&self, a: Id, b: Id) -> bool {
        let date = |x: Id| {
            self.tree
                .person(x)
                .and_then(|p| p.birth.date)
                .map(|d| *d.sort_point())
                .filter(|p| p.year.is_some() && p.month.is_some() && p.day.is_some())
        };
        matches!((date(a), date(b)), (Some(x), Some(y)) if x == y)
    }

    fn blood_from_focus(&self, to: Id) -> Option<Relationship> {
        self.blood(self.focus, &self.focus_ancestors, to)
    }

    fn is_blood(&self, rel: &Option<Relationship>, up: u32, down: u32) -> bool {
        matches!(rel, Some(Relationship::Blood { up: u, down: d, .. }) if *u == up && *d == down)
    }

    /// How `target` is related to the focus person.
    pub fn of(&self, target: Id) -> Relationship {
        let tree = &self.tree;
        let focus = self.focus;
        if target == focus {
            return Relationship::Myself;
        }
        if let Some(rel) = self.blood_from_focus(target) {
            return rel;
        }

        // Direct non-kinship parent and child links.
        for (_, s) in tree.parent_sets_of(focus) {
            if s.parents.contains(&target) && !s.kind().is_kinship() {
                return Relationship::ParentFigure(s.kind(), s.kind_description.clone());
            }
        }
        for (_, s) in tree.parent_sets_of(target) {
            if s.parents.contains(&focus) && !s.kind().is_kinship() {
                return Relationship::ChildFigure(s.kind(), s.kind_description.clone());
            }
        }

        if let Some((_, p)) = tree.partnership_between(focus, target) {
            let late = p.current && tree.person(target).is_some_and(Person::is_deceased);
            return Relationship::Partner {
                current: p.current,
                kind: p.kind,
                late,
            };
        }

        // Through the focus person's partners.
        let my_partners = current_partners(tree, focus);
        for &partner in &my_partners {
            let anc = self.ancestors_of(partner);
            match self.blood(partner, &anc, target) {
                Some(Relationship::Blood { up: 0, down: 1, .. }) => {
                    if !kin_parents(tree, target).contains(&focus) {
                        return Relationship::StepChild;
                    }
                }
                Some(Relationship::Blood { up: 1, down: 0, .. }) => {
                    return Relationship::ParentInLaw;
                }
                Some(Relationship::Blood { up: 1, down: 1, .. }) => {
                    return Relationship::SiblingInLaw;
                }
                _ => {}
            }
        }

        // Through the target's partners.
        let their_partners = current_partners(tree, target);
        for &partner in &their_partners {
            let rel = self.blood_from_focus(partner);
            if self.is_blood(&rel, 1, 1) {
                return Relationship::SiblingInLaw;
            }
            if self.is_blood(&rel, 0, 1) {
                return Relationship::ChildInLaw;
            }
            if self.is_blood(&rel, 1, 0) {
                return Relationship::StepParent;
            }
            if let Some(Relationship::Blood {
                up, down: 1, half, ..
            }) = rel
                && up >= 2
            {
                return Relationship::AuntUncleByMarriage { up, half };
            }
        }

        // Step-siblings: children of a step-parent (a parent's partner, or a step parent set).
        let mut step_parents = BTreeSet::new();
        for parent in kin_parents(tree, focus) {
            for p in current_partners(tree, parent) {
                if !kin_parents(tree, focus).contains(&p) {
                    step_parents.insert(p);
                }
            }
        }
        for (_, s) in tree.parent_sets_of(focus) {
            if s.kind() == ParentKind::Step {
                step_parents.extend(s.parents.iter().copied());
            }
        }
        if kin_parents(tree, target)
            .iter()
            .any(|p| step_parents.contains(p))
        {
            return Relationship::StepSibling;
        }

        // Partner of a blood relative, closest relative first.
        let mut best: Option<(u32, Id, Relationship)> = None;
        // Co-parents with no partnership record count as former partners.
        let co_parents = tree
            .child_sets_of(target)
            .into_iter()
            .flat_map(|(_, s)| s.parents.clone())
            .filter(|p| *p != target);
        let all_partners: BTreeSet<Id> = tree
            .partnerships_of(target)
            .into_iter()
            .filter_map(|(_, p)| p.other(target))
            .chain(co_parents)
            .collect();
        for partner in all_partners {
            if let Some(rel @ Relationship::Blood { up, down, .. }) = self.blood_from_focus(partner)
                && best.as_ref().is_none_or(|(d, _, _)| up + down < *d)
            {
                best = Some((up + down, partner, rel));
            }
        }
        if let Some((_, relative, relation)) = best {
            return Relationship::PartnerOfRelative {
                relative,
                relation: Box::new(relation),
            };
        }

        // Blood relative of one of the focus person's partners.
        for &partner in &my_partners {
            let anc = self.ancestors_of(partner);
            if let Some(rel @ Relationship::Blood { .. }) = self.blood(partner, &anc, target) {
                return Relationship::RelativeOfPartner {
                    partner,
                    relation: Box::new(rel),
                };
            }
            if let Some(rel) = self.partner_link(partner, target) {
                return Relationship::RelativeOfPartner {
                    partner,
                    relation: Box::new(rel),
                };
            }
        }

        // A blood relative of a relative's partner.
        for (relative, relation, partner) in self.bridges() {
            let anc = self.ancestors_of(*partner);
            let found = match self.blood(*partner, &anc, target) {
                Some(rel @ Relationship::Blood { .. }) => Some(rel),
                _ => self.partner_link(*partner, target),
            };
            if let Some(rel) = found {
                return Relationship::RelativeOfRelativesPartner {
                    relative: *relative,
                    relation: Box::new(relation.clone()),
                    partner: *partner,
                    partner_relation: Box::new(rel),
                };
            }
        }

        if self.connected(target) {
            Relationship::ByMarriage
        } else {
            Relationship::Unrelated
        }
    }

    /// The partnership between two people as a [`Relationship::Partner`], if any.
    fn partner_link(&self, a: Id, b: Id) -> Option<Relationship> {
        let (_, p) = self.tree.partnership_between(a, b)?;
        Some(Relationship::Partner {
            current: p.current,
            kind: p.kind,
            late: p.current && self.tree.person(b).is_some_and(Person::is_deceased),
        })
    }

    fn bridges(&self) -> &[(Id, Relationship, Id)] {
        self.bridges.get_or_init(|| {
            let tree = &self.tree;
            // Blood relatives: everyone descended from one of the focus person's ancestors.
            let mut blood: BTreeSet<Id> = BTreeSet::new();
            let mut queue: VecDeque<Id> = self.focus_ancestors.keys().copied().collect();
            while let Some(x) = queue.pop_front() {
                if !blood.insert(x) {
                    continue;
                }
                for (_, s) in tree.child_sets_of(x) {
                    if s.kind().is_kinship()
                        && let Some(c) = s.child
                    {
                        queue.push_back(c);
                    }
                }
            }
            let mut out: Vec<(u32, Id, Relationship, Id)> = Vec::new();
            for &r in &blood {
                let Some(rel) = self.blood_from_focus(r) else {
                    continue;
                };
                let dist = match &rel {
                    Relationship::Blood { up, down, .. } => up + down,
                    _ => 0,
                };
                let partners = tree
                    .partnerships_of(r)
                    .into_iter()
                    .filter_map(|(_, p)| p.other(r))
                    .chain(
                        tree.child_sets_of(r)
                            .into_iter()
                            .flat_map(|(_, s)| s.parents.clone()),
                    )
                    .filter(|q| *q != r && !blood.contains(q))
                    .collect::<BTreeSet<Id>>();
                for q in partners {
                    out.push((dist, r, rel.clone(), q));
                }
            }
            out.sort_by_key(|(d, r, _, q)| (*d, *r, *q));
            out.into_iter().map(|(_, r, rel, q)| (r, rel, q)).collect()
        })
    }

    /// Whether `target` can be reached at all through parent and partner links.
    fn connected(&self, target: Id) -> bool {
        self.component
            .get_or_init(|| {
                let tree = &self.tree;
                let mut seen = HashSet::from([self.focus]);
                let mut queue = VecDeque::from([self.focus]);
                while let Some(x) = queue.pop_front() {
                    let parents = tree
                        .parent_sets_of(x)
                        .into_iter()
                        .flat_map(|(_, s)| s.parents.clone());
                    let children = tree
                        .child_sets_of(x)
                        .into_iter()
                        .filter_map(|(_, s)| s.child);
                    let partners = tree
                        .partnerships_of(x)
                        .into_iter()
                        .filter_map(|(_, p)| p.other(x));
                    for n in parents.chain(children).chain(partners).collect::<Vec<_>>() {
                        if seen.insert(n) {
                            queue.push_back(n);
                        }
                    }
                }
                seen
            })
            .contains(&target)
    }

    /// The English label for how `target` relates to the focus person, e.g. "great-aunt".
    pub fn describe(&self, target: Id) -> String {
        describe(&self.tree, self.focus, &self.of(target), target)
    }
}

// ---- Wording --------------------------------------------------------------------------------

fn gendered(tree: &Tree, person: Id, female: &str, male: &str, neutral: &str) -> String {
    match tree.person(person).and_then(|p| p.gender) {
        Some(Gender::Female) => female,
        Some(Gender::Male) => male,
        _ => neutral,
    }
    .to_owned()
}

/// "", "great-", "great-great-", "great-great-great-", then "4× great-".
fn greats(n: u32) -> String {
    match n {
        0..=3 => "great-".repeat(n as usize),
        n => format!("{n}× great-"),
    }
}

fn ordinal(n: u32) -> String {
    const WORDS: [&str; 10] = [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth",
    ];
    match WORDS.get(n as usize - 1) {
        Some(w) => (*w).to_owned(),
        None => {
            let suffix = match (n % 10, n % 100) {
                (_, 11..=13) => "th",
                (1, _) => "st",
                (2, _) => "nd",
                (3, _) => "rd",
                _ => "th",
            };
            format!("{n}{suffix}")
        }
    }
}

fn removed(n: u32) -> String {
    match n {
        0 => String::new(),
        1 => " once removed".into(),
        2 => " twice removed".into(),
        n => format!(" {n}× removed"),
    }
}

/// Ancestor words for `n` generations up: parent, grandparent, great-grandparent …
fn ancestor_word(n: u32, base: &str) -> String {
    match n {
        1 => base.to_owned(),
        n => format!("{}grand{base}", greats(n - 2)),
    }
}

fn blood_word(tree: &Tree, t: Id, up: u32, down: u32, twin: bool) -> String {
    let g = |f: &str, m: &str, n: &str| gendered(tree, t, f, m, n);
    match (up, down) {
        (0, 0) => "you".into(),
        (0, d) => ancestor_word(d, &g("daughter", "son", "child")),
        (u, 0) => ancestor_word(u, &g("mother", "father", "parent")),
        (1, 1) if twin => format!("twin {}", g("sister", "brother", ""))
            .trim()
            .to_owned(),
        (1, 1) => g("sister", "brother", "sibling"),
        (1, d) => match tree.person(t).and_then(|p| p.gender) {
            Some(Gender::Female) | Some(Gender::Male) => {
                let base = g("niece", "nephew", "");
                if d == 2 {
                    base
                } else {
                    format!("{}grand{base}", greats(d - 3))
                }
            }
            _ => format!("sibling's {}", ancestor_word(d - 1, "child")),
        },
        (u, 1) => match tree.person(t).and_then(|p| p.gender) {
            Some(Gender::Female) | Some(Gender::Male) => {
                format!("{}{}", greats(u - 2), g("aunt", "uncle", ""))
            }
            _ => format!("{}'s sibling", ancestor_word(u - 1, "parent")),
        },
        (u, d) => format!("{} cousin{}", ordinal(u.min(d) - 1), removed(u.abs_diff(d))),
    }
}

fn partner_word(
    tree: &Tree,
    t: Id,
    current: bool,
    kind: Option<PartnershipKind>,
    late: bool,
) -> String {
    let g = |f: &str, m: &str, n: &str| gendered(tree, t, f, m, n);
    let married = matches!(
        kind,
        Some(PartnershipKind::Married | PartnershipKind::Remarried | PartnershipKind::Divorced)
    );
    let spouse = || g("wife", "husband", "spouse");
    if late {
        let base = if married { spouse() } else { "partner".into() };
        return format!("late {base}");
    }
    if !current {
        let base = if married { spouse() } else { "partner".into() };
        return format!("ex-{base}");
    }
    match kind {
        Some(PartnershipKind::Engaged) => g("fiancée", "fiancé", "fiancé(e)"),
        _ if married => spouse(),
        _ => "partner".into(),
    }
}

fn figure_word(tree: &Tree, t: Id, kind: ParentKind, description: &str, parent: bool) -> String {
    let g = |f: &str, m: &str, n: &str| gendered(tree, t, f, m, n);
    match (kind, parent) {
        (ParentKind::Step, true) => g("stepmother", "stepfather", "step-parent"),
        (ParentKind::Step, false) => g("stepdaughter", "stepson", "stepchild"),
        (ParentKind::Foster, true) => g("foster mother", "foster father", "foster parent"),
        (ParentKind::Foster, false) => g("foster daughter", "foster son", "foster child"),
        (ParentKind::Guardian, true) => "guardian".into(),
        (ParentKind::Guardian, false) => "ward".into(),
        (ParentKind::Godparent, true) => g("godmother", "godfather", "godparent"),
        (ParentKind::Godparent, false) => g("goddaughter", "godson", "godchild"),
        (ParentKind::Owner, true) => "owner".into(),
        (ParentKind::Owner, false) => "pet".into(),
        _ if !description.is_empty() => description.to_lowercase(),
        (_, true) => "parent figure".into(),
        (_, false) => "child figure".into(),
    }
}

/// English wording of a relationship, from the focus person's point of view.
pub fn describe(tree: &Tree, focus: Id, rel: &Relationship, target: Id) -> String {
    let g = |f: &str, m: &str, n: &str| gendered(tree, target, f, m, n);
    match rel {
        Relationship::Myself => "you".into(),
        Relationship::Blood {
            up,
            down,
            half,
            twin,
        } => {
            let word = blood_word(tree, target, *up, *down, *twin);
            if *half { format!("half-{word}") } else { word }
        }
        Relationship::ParentFigure(kind, d) => figure_word(tree, target, *kind, d, true),
        Relationship::ChildFigure(kind, d) => figure_word(tree, target, *kind, d, false),
        Relationship::Partner {
            current,
            kind,
            late,
        } => partner_word(tree, target, *current, *kind, *late),
        Relationship::ParentInLaw => g("mother-in-law", "father-in-law", "parent-in-law"),
        Relationship::SiblingInLaw => g("sister-in-law", "brother-in-law", "sibling-in-law"),
        Relationship::ChildInLaw => g("daughter-in-law", "son-in-law", "child-in-law"),
        Relationship::StepParent => g("stepmother", "stepfather", "step-parent"),
        Relationship::StepChild => g("stepdaughter", "stepson", "stepchild"),
        Relationship::StepSibling => g("stepsister", "stepbrother", "step-sibling"),
        Relationship::AuntUncleByMarriage { up, half } => {
            let base = format!("{}{}", greats(up - 2), g("aunt", "uncle", "aunt or uncle"));
            let base = if *half { format!("half-{base}") } else { base };
            format!("{base} by marriage")
        }
        Relationship::PartnerOfRelative { relative, relation } => {
            let rel_word = describe(tree, focus, relation, *relative);
            let (current, kind) = tree
                .partnership_between(*relative, target)
                .map_or((false, None), |(_, p)| (p.current, p.kind));
            let late = current && tree.person(target).is_some_and(Person::is_deceased);
            format!(
                "{rel_word}'s {}",
                partner_word(tree, target, current, kind, late)
            )
        }
        Relationship::RelativeOfPartner { partner, relation } => {
            let (current, kind) = tree
                .partnership_between(focus, *partner)
                .map_or((true, None), |(_, p)| (p.current, p.kind));
            let pw = partner_word(tree, *partner, current, kind, false);
            format!("{pw}'s {}", describe(tree, *partner, relation, target))
        }
        Relationship::RelativeOfRelativesPartner {
            relative,
            relation,
            partner,
            partner_relation,
        } => {
            let (current, kind) = tree
                .partnership_between(*relative, *partner)
                .map_or((false, None), |(_, p)| (p.current, p.kind));
            let late = current && tree.person(*partner).is_some_and(Person::is_deceased);
            let pw = partner_word(tree, *partner, current, kind, late);
            let tail = describe(tree, *partner, partner_relation, target);
            if *relative == focus {
                format!("{pw}'s {tail}")
            } else {
                let rw = describe(tree, focus, relation, *relative);
                format!("{rw}'s {pw}'s {tail}")
            }
        }
        Relationship::ByMarriage => "related by marriage".into(),
        Relationship::Unrelated => "not related".into(),
    }
}
