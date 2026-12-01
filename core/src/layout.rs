//! Tree layout around a focus person. The rules are in `docs/layout.md`.
//!
//! The layout is built from blocks: groups of boxes with a contour (the leftmost and rightmost
//! edge on each row). Blocks are packed side by side as tightly as their contours allow, so
//! boxes never overlap. Lines are routed at the end from the recorded family relations.

use std::collections::{BTreeMap, BTreeSet};

use crate::index::Index;
use crate::model::{ColourBy, Gender, Id, NameSettings, NameShow, ParentKind, Person, Tree};
use crate::relationship::Relations;

pub const BOX_WIDTH: f64 = 160.0;
pub const BOX_HEIGHT: f64 = 72.0;
pub const BOX_HEIGHT_WITH_LABEL: f64 = 88.0;
/// Extra height for the round photo at the top of each box when photos are shown.
pub const PHOTO_SPACE: f64 = 60.0;
pub const PHOTO_SIZE: f64 = 52.0;
pub const SIBLING_GAP: f64 = 16.0;
pub const PARTNER_GAP: f64 = 24.0;
pub const GENERATION_GAP: f64 = 56.0;
/// A child line within this distance of its parents' drop is drawn straight down from the drop.
const SNAP: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutOptions {
    pub parents: u8,
    pub children: u8,
    pub others: u8,
    pub show_labels: bool,
    pub show_photos: bool,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            parents: 3,
            children: 3,
            others: 1,
            show_labels: false,
            show_photos: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Focus,
    Ancestor,
    Descendant,
    Partner,
    Collateral,
    /// A second appearance of someone drawn elsewhere; see `ghost_of`.
    Ghost,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PersonBox {
    pub person: Id,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub role: Role,
    /// The two name lines, top to bottom, worded by the tree's name settings. Apps ellipsise
    /// them to fit.
    pub names: [String; 2],
    /// Shown in place of a missing photo.
    pub initials: String,
    pub years: String,
    /// Relationship to the focus person, when labels are shown.
    pub label: String,
    pub deceased: bool,
    pub fill: Fill,
    /// The media id of the person's profile photo, when photos are shown.
    pub photo: Option<Id>,
}

/// A box's fill colour, chosen by the tree's `colourBy` setting (`layout.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fill {
    Female,
    Male,
    OtherGender,
    UnknownGender,
    Living,
    Deceased,
    /// A colour label, as RGB. Apps draw it as is, with dark text.
    Label(u32),
    Plain,
}

impl Fill {
    /// The fill as RGB on a light background: SVG, print and the light theme.
    pub fn light_rgb(self) -> u32 {
        match self {
            Fill::Female => 0xfbe3ec,
            Fill::Male => 0xdfeaf8,
            Fill::OtherGender => 0xeee6f6,
            Fill::UnknownGender | Fill::Plain => 0xefefef,
            Fill::Living => 0xdcefd8,
            Fill::Deceased => 0xe2e0dc,
            Fill::Label(rgb) => rgb,
        }
    }
}

impl PersonBox {
    /// Whether apps draw this box's fill through [`grey_out`]: deceased people, unless the fill
    /// already marks them as deceased.
    pub fn greyed(&self) -> bool {
        self.deceased && self.fill != Fill::Deceased
    }

    /// The colour to draw this box with, given its fill in the app's palette: greyed out when
    /// [`greyed`](Self::greyed).
    pub fn shade(&self, rgb: u32) -> u32 {
        if self.greyed() { grey_out(rgb) } else { rgb }
    }
}

/// A deceased person's fill: the colour mostly washed to grey of the same lightness, keeping a
/// fifth of it, as RGB (`layout.md`).
pub fn grey_out(rgb: u32) -> u32 {
    let [_, r, g, b] = rgb.to_be_bytes().map(f64::from);
    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
    let mix = |c: f64| (luma + (c - luma) * 0.2).round().clamp(0.0, 255.0) as u32;
    (mix(r) << 16) | (mix(g) << 8) | mix(b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Partner,
    ExPartner,
    /// A kinship parent-child line.
    Child,
    /// A non-kinship parent-child line (step, foster …), drawn dashed.
    ChildOther,
    GhostLink,
}

/// How a line is drawn, so every app and export agrees (`layout.md`). Apps pick the colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub width: f64,
    /// Dash and gap lengths; empty for a solid line.
    pub dash: &'static [f64],
    /// Applied to the app's line colour.
    pub opacity: f64,
}

impl LineKind {
    pub fn stroke(self) -> Stroke {
        let (width, dash, opacity): (f64, &'static [f64], f64) = match self {
            // Couples are joined by a heavy line, broken once they have parted; parents and
            // children by a light one, dashed for step, foster and other non-kinship links.
            LineKind::Partner => (3.0, &[], 1.0),
            LineKind::ExPartner => (3.0, &[5.0, 4.0], 0.7),
            LineKind::Child => (1.5, &[], 1.0),
            LineKind::ChildOther => (1.5, &[4.0, 3.0], 1.0),
            LineKind::GhostLink => (1.0, &[2.0, 4.0], 0.5),
        };
        Stroke {
            width,
            dash,
            opacity,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connector {
    pub kind: LineKind,
    pub points: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub boxes: Vec<PersonBox>,
    pub lines: Vec<Connector>,
    pub width: f64,
    pub height: f64,
    /// Whether boxes have room for a photo at the top (see [`PHOTO_SPACE`]).
    pub show_photos: bool,
}

impl Layout {
    /// The box under a point, for hit testing.
    pub fn hit(&self, x: f64, y: f64) -> Option<&PersonBox> {
        self.boxes
            .iter()
            .find(|b| x >= b.x && x <= b.x + b.width && y >= b.y && y <= b.y + b.height)
    }

    /// The box of the person themselves (not a ghost).
    pub fn box_of(&self, person: Id) -> Option<&PersonBox> {
        self.boxes
            .iter()
            .find(|b| b.person == person && b.role != Role::Ghost)
    }
}

// ---- Blocks ---------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Placed {
    person: Id,
    x: f64,
    row: i32,
    role: Role,
}

#[derive(Debug, Clone)]
enum Rel {
    Couple {
        a: usize,
        b: usize,
        current: bool,
    },
    Family {
        parents: Vec<usize>,
        children: Vec<(usize, bool)>,
    },
}

#[derive(Debug, Clone, Default)]
struct Block {
    boxes: Vec<Placed>,
    rels: Vec<Rel>,
    /// Per row: (left edge, right edge).
    contour: BTreeMap<i32, (f64, f64)>,
}

impl Block {
    fn single(person: Id, row: i32, role: Role) -> (Self, usize) {
        let mut b = Block::default();
        b.push(person, 0.0, row, role);
        (b, 0)
    }

    fn push(&mut self, person: Id, x: f64, row: i32, role: Role) -> usize {
        self.boxes.push(Placed {
            person,
            x,
            row,
            role,
        });
        let e = self.contour.entry(row).or_insert((x, x + BOX_WIDTH));
        e.0 = e.0.min(x);
        e.1 = e.1.max(x + BOX_WIDTH);
        self.boxes.len() - 1
    }

    fn shift(&mut self, dx: f64) {
        for b in &mut self.boxes {
            b.x += dx;
        }
        for e in self.contour.values_mut() {
            e.0 += dx;
            e.1 += dx;
        }
    }

    /// Adds `other` without moving it. Returns the index offset of its boxes.
    fn absorb(&mut self, other: Block) -> usize {
        let offset = self.boxes.len();
        for b in other.boxes {
            self.push(b.person, b.x, b.row, b.role);
        }
        for r in other.rels {
            self.rels.push(match r {
                Rel::Couple { a, b, current } => Rel::Couple {
                    a: a + offset,
                    b: b + offset,
                    current,
                },
                Rel::Family { parents, children } => Rel::Family {
                    parents: parents.iter().map(|p| p + offset).collect(),
                    children: children.iter().map(|(c, k)| (c + offset, *k)).collect(),
                },
            });
        }
        offset
    }

    /// Places `other` to the right of this block, as close as the contours allow with `gap`
    /// between them on every shared row. Returns the index offset of its boxes.
    fn append(&mut self, mut other: Block, gap: f64) -> usize {
        if self.boxes.is_empty() {
            return self.absorb(other);
        }
        let shared = self
            .contour
            .iter()
            .filter_map(|(row, (_, right))| other.contour.get(row).map(|(left, _)| right - left))
            .fold(None, |acc: Option<f64>, d| {
                Some(acc.map_or(d, |a| a.max(d)))
            });
        let dx = match shared {
            Some(d) => d + gap,
            // No shared rows: put it just right of everything, so lines stay readable.
            None => {
                let right = self.contour.values().map(|c| c.1).fold(f64::MIN, f64::max);
                let left = other.contour.values().map(|c| c.0).fold(f64::MAX, f64::min);
                right - left + gap
            }
        };
        other.shift(dx);
        self.absorb(other)
    }

    fn centre_of(&self, indices: &[usize]) -> f64 {
        let lo = indices
            .iter()
            .map(|&i| self.boxes[i].x)
            .fold(f64::MAX, f64::min);
        let hi = indices
            .iter()
            .map(|&i| self.boxes[i].x)
            .fold(f64::MIN, f64::max);
        (lo + hi + BOX_WIDTH) / 2.0
    }
}

// ---- The builder ----------------------------------------------------------------------------

struct Builder<'a> {
    tree: Index<'a>,
    opts: LayoutOptions,
    placed: BTreeSet<Id>,
    /// Ghost box person ids, so lines can join them to the real box at the end.
    ghosts: Vec<Id>,
}

/// Sort key for siblings: birth date, then birth order, then id.
fn birth_key(tree: &Tree, id: Id) -> (i64, i64, Id) {
    tree.birth_key(id)
}

impl Builder<'_> {
    /// Takes a person for drawing; returns `Role::Ghost` if they are already drawn.
    fn claim(&mut self, person: Id, role: Role) -> Role {
        if self.placed.insert(person) {
            role
        } else {
            self.ghosts.push(person);
            Role::Ghost
        }
    }

    /// The primary (rank 1) parent set of a child: its parents, left to right, and whether it
    /// is a kinship link.
    fn primary_parents(&self, child: Id) -> Option<(Vec<Id>, bool)> {
        let sets = self.tree.parent_sets_of(child);
        let (_, set) = sets.first()?;
        let mut parents = set.parents.clone();
        // Father left, mother right; otherwise lower id left (they are already sorted).
        let g = |p: &Id| self.tree.person(*p).and_then(|p| p.gender);
        if parents.len() == 2
            && (g(&parents[0]) == Some(Gender::Female) || g(&parents[1]) == Some(Gender::Male))
            && g(&parents[0]) != g(&parents[1])
        {
            parents.swap(0, 1);
        }
        Some((parents, set.kind().is_kinship()))
    }

    /// Children whose primary parent set is exactly `parents` (in any order).
    fn children_of(&self, parents: &[Id]) -> Vec<(Id, bool)> {
        let want: BTreeSet<Id> = parents.iter().copied().collect();
        let mut kids: Vec<(Id, bool)> = self
            .tree
            .child_sets_of(parents[0])
            .into_iter()
            .filter_map(|(_, s)| {
                let child = s.child?;
                let primary = self.tree.parent_sets_of(child).first().map(|(id, _)| *id)?;
                let this = self.tree.parent_sets.get(&primary)?;
                (this.parents.iter().copied().collect::<BTreeSet<_>>() == want
                    && self.tree.person(child).is_some())
                .then_some((child, this.kind().is_kinship()))
            })
            .collect();
        kids.sort_by_key(|(c, _)| birth_key(&self.tree, *c));
        kids.dedup();
        kids
    }

    /// A person's partners in drawing order, with whether each is current. Co-parents without
    /// a partnership record count as former partners.
    fn partners_of(&self, person: Id) -> Vec<(Id, bool)> {
        let mut list: Vec<((bool, i64, i64, Id), bool)> = self
            .tree
            .partnerships_of(person)
            .into_iter()
            .filter_map(|(_, p)| {
                let other = p.other(person)?;
                self.tree.person(other)?;
                let start = [&p.events.start, &p.events.marriage]
                    .iter()
                    .find_map(|e| e.date.and_then(|d| d.sort_key()))
                    .unwrap_or(i64::MAX);
                let order = p.order.map_or(i64::MAX, |o| (o * 1000.0) as i64);
                Some(((!p.current, order, start, other), p.current))
            })
            .collect();
        let known: BTreeSet<Id> = list.iter().map(|((_, _, _, id), _)| *id).collect();
        let mut co_parents = BTreeSet::new();
        for (_, s) in self.tree.child_sets_of(person) {
            let Some(child) = s.child else { continue };
            if self
                .tree
                .parent_sets_of(child)
                .first()
                .map(|(_, f)| f.parents.clone())
                != Some(s.parents.clone())
            {
                continue; // only primary sets shape the tree
            }
            for p in &s.parents {
                if *p != person && !known.contains(p) && self.tree.person(*p).is_some() {
                    co_parents.insert(*p);
                }
            }
        }
        list.extend(
            co_parents
                .into_iter()
                .map(|id| ((true, i64::MAX, i64::MAX, id), false)),
        );
        list.sort_by_key(|(k, _)| *k);
        list.into_iter().map(|((_, _, _, id), c)| (id, c)).collect()
    }

    /// A person with their partners and `depth` generations of descendants.
    fn down(&mut self, person: Id, row: i32, depth: u8, role: Role) -> (Block, usize) {
        let role = self.claim(person, role);
        let (mut block, me) = Block::single(person, row, role);
        if role == Role::Ghost {
            return (block, me);
        }

        // Partners alternate right and left of the person: the first two are adjacent.
        let partners = self.partners_of(person);
        let mut right = BOX_WIDTH + PARTNER_GAP;
        let mut left = -(BOX_WIDTH + PARTNER_GAP);
        // Each slot is a family whose children hang below: (parent boxes, parents, x).
        let mut slots: Vec<(Vec<usize>, Vec<Id>, f64)> = Vec::new();
        let step = BOX_WIDTH + PARTNER_GAP;
        for (i, (partner, current)) in partners.iter().enumerate() {
            let on_right = i % 2 == 0;
            let x = if on_right { right } else { left };
            let prole = self.claim(*partner, Role::Partner);
            let idx = block.push(*partner, x, row, prole);
            block.rels.push(Rel::Couple {
                a: me,
                b: idx,
                current: *current,
            });
            slots.push((vec![me, idx], vec![person, *partner], x));
            let mut cursor = x;
            // For the focus person, their partners' other families too (step-children), so
            // nobody close disappears from view.
            if role == Role::Focus && prole != Role::Ghost && depth > 0 {
                for (other, other_current) in self.partners_of(*partner) {
                    if other == person {
                        continue;
                    }
                    cursor += if on_right { step } else { -step };
                    let orole = self.claim(other, Role::Partner);
                    let oidx = block.push(other, cursor, row, orole);
                    block.rels.push(Rel::Couple {
                        a: idx,
                        b: oidx,
                        current: other_current,
                    });
                    slots.push((vec![idx, oidx], vec![*partner, other], (x + cursor) / 2.0));
                }
                slots.push((
                    vec![idx],
                    vec![*partner],
                    x + if on_right { 0.1 } else { -0.1 },
                ));
            }
            if on_right {
                right = cursor + step;
            } else {
                left = cursor - step;
            }
        }
        slots.push((vec![me], vec![person], 0.0)); // children with no known co-parent

        if depth == 0 {
            return (block, me);
        }
        // Children, grouped by co-parent, groups ordered left to right like the partners.
        slots.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mut kids_block = Block::default();
        let mut families = Vec::new();
        for (pidx, parents, _) in slots {
            let kids = self.children_of(&parents);
            let mut heads = Vec::new();
            for (kid, kinship) in kids {
                let (kb, head) = self.down(kid, row + 1, depth - 1, Role::Descendant);
                let offset = kids_block.append(kb, SIBLING_GAP);
                heads.push((head + offset, kinship));
            }
            if !heads.is_empty() {
                families.push((pidx, heads));
            }
        }
        if kids_block.boxes.is_empty() {
            return (block, me);
        }
        // Centre the children under the person and their partners.
        let unit: Vec<usize> = (0..block.boxes.len()).collect();
        let heads: Vec<usize> = families
            .iter()
            .flat_map(|(_, h)| h.iter().map(|(i, _)| *i))
            .collect();
        kids_block.shift(block.centre_of(&unit) - kids_block.centre_of(&heads));
        let offset = block.absorb(kids_block);
        for (pidx, heads) in families {
            block.rels.push(Rel::Family {
                parents: pidx,
                children: heads.into_iter().map(|(h, k)| (h + offset, k)).collect(),
            });
        }
        (block, me)
    }

    /// Adds `x`'s parents (and their siblings and ancestors) above `group`, whose boxes
    /// `heads` are the parents' children in this drawing.
    fn add_ancestors(
        &mut self,
        mut group: Block,
        heads: Vec<(usize, bool)>,
        parents: Vec<Id>,
        row: i32,
        gens: u8,
        outer: Side,
    ) -> Block {
        let head_idx: Vec<usize> = heads.iter().map(|(h, _)| *h).collect();
        let centre = group.centre_of(&head_idx);
        // Build both sides first (left parent first, so who is drawn and who is a ghost doesn't
        // depend on the placement order below).
        let mut built: Vec<Option<(Block, usize)>> = parents
            .iter()
            .enumerate()
            .map(|(i, parent)| {
                let side = if i == 0 { Side::Left } else { Side::Right };
                let co_parent = parents.iter().copied().find(|p| p != parent);
                Some(self.with_relatives(*parent, row, gens - 1, side, co_parent))
            })
            .collect();
        // The group stays where it is (so the focus stays put). Each parent's side is placed as
        // close to centred over the children as it can be without overlapping anything already
        // placed, and only ever moves outwards: within the father's side of the family
        // (`outer` Left) everything goes left of the children, within the mother's everything
        // goes right, and at the focus person the father's side goes left and the mother's
        // right. So nobody ends up between a couple, and their line to the children stays
        // clear.
        let two = parents.len() == 2;
        let order: &[usize] = match (outer, two) {
            (_, false) => &[0],
            (Side::Left, true) => &[1, 0],
            _ => &[0, 1],
        };
        let mut pidx = vec![0; parents.len()];
        let mut placed_x: Vec<Option<f64>> = vec![None; parents.len()];
        for &i in order {
            let (mut b, idx) = built[i].take().expect("built once");
            let x = b.boxes[idx].x;
            let other = if two { placed_x[1 - i] } else { None };
            let target = match (two, i, other) {
                (false, _, _) => centre - BOX_WIDTH / 2.0,
                (true, 0, None) => centre - PARTNER_GAP / 2.0 - BOX_WIDTH,
                (true, 0, Some(rx)) => rx - PARTNER_GAP - BOX_WIDTH,
                (true, _, None) => centre + PARTNER_GAP / 2.0,
                (true, _, Some(lx)) => {
                    (lx + BOX_WIDTH).min(centre - PARTNER_GAP / 2.0) + PARTNER_GAP
                }
            };
            let leftwards = match outer {
                Side::Left => true,
                Side::Right => false,
                Side::ByAge => i == 0,
            };
            let dx = if leftwards {
                (target - x).min(max_left_shift(&group, &b, row))
            } else {
                (target - x).max(min_right_shift(&group, &b, row))
            };
            b.shift(dx);
            placed_x[i] = Some(x + dx);
            pidx[i] = idx + group.absorb(b);
        }
        if pidx.len() == 2 {
            let current = self
                .tree
                .partnership_between(parents[0], parents[1])
                .is_none_or(|(_, p)| p.current);
            group.rels.push(Rel::Couple {
                a: pidx[0],
                b: pidx[1],
                current,
            });
        }
        group.rels.push(Rel::Family {
            parents: pidx,
            children: heads,
        });
        group
    }

    /// An ancestor with their siblings beside them (on the outer `side`) and their own
    /// ancestors above, `gens` more generations up.
    fn with_relatives(
        &mut self,
        person: Id,
        row: i32,
        gens: u8,
        side: Side,
        co_parent: Option<Id>,
    ) -> (Block, usize) {
        let role = self.claim(person, Role::Ancestor);
        let (mut core, me) = Block::single(person, row, role);
        if role == Role::Ghost {
            return (core, me);
        }
        if self.opts.others > 0 {
            self.add_other_families(&mut core, me, person, row, side, co_parent);
        }
        self.siblings_and_parents(person, core, me, row, gens, side)
    }

    /// An ancestor's other partners (beside them, on the outer side) and their children with
    /// those partners or alone: the half-siblings of the child below.
    fn add_other_families(
        &mut self,
        core: &mut Block,
        me: usize,
        person: Id,
        row: i32,
        side: Side,
        co_parent: Option<Id>,
    ) {
        let step = if side == Side::Left {
            -(BOX_WIDTH + PARTNER_GAP)
        } else {
            BOX_WIDTH + PARTNER_GAP
        };
        let mut groups: Vec<(Option<usize>, Vec<Id>, f64)> = Vec::new();
        let mut x = 0.0;
        for (partner, current) in self.partners_of(person) {
            if Some(partner) == co_parent {
                continue;
            }
            x += step;
            let prole = self.claim(partner, Role::Partner);
            let idx = core.push(partner, x, row, prole);
            core.rels.push(Rel::Couple {
                a: me,
                b: idx,
                current,
            });
            groups.push((Some(idx), vec![person, partner], x));
        }
        if co_parent.is_some() {
            groups.push((None, vec![person], 0.0));
        }
        groups.sort_by(|a, b| a.2.total_cmp(&b.2));
        let depth = self.opts.others.saturating_sub(1);
        let mut kids_block = Block::default();
        let mut families = Vec::new();
        for (pidx, parents, _) in groups {
            let mut heads = Vec::new();
            for (kid, kinship) in self.children_of(&parents) {
                let (kb, head) = self.down(kid, row + 1, depth, Role::Collateral);
                let offset = kids_block.append(kb, SIBLING_GAP);
                heads.push((head + offset, kinship));
            }
            if !heads.is_empty() {
                families.push((pidx, heads));
            }
        }
        if kids_block.boxes.is_empty() {
            return;
        }
        let unit: Vec<usize> = (0..core.boxes.len()).collect();
        let heads: Vec<usize> = families
            .iter()
            .flat_map(|(_, h)| h.iter().map(|(i, _)| *i))
            .collect();
        kids_block.shift(core.centre_of(&unit) - kids_block.centre_of(&heads));
        let offset = core.absorb(kids_block);
        for (pidx, heads) in families {
            core.rels.push(Rel::Family {
                parents: [Some(me), pidx].into_iter().flatten().collect(),
                children: heads.into_iter().map(|(h, k)| (h + offset, k)).collect(),
            });
        }
    }

    /// Lays out `person`'s siblings around `core` (which holds `person` at index `me`), then
    /// their parents above if `gens` allows.
    fn siblings_and_parents(
        &mut self,
        person: Id,
        core: Block,
        me: usize,
        row: i32,
        gens: u8,
        side: Side,
    ) -> (Block, usize) {
        let Some((parents, kinship)) = self.primary_parents(person).filter(|_| gens > 0) else {
            return (core, me);
        };
        let mut siblings: Vec<(Id, bool)> = if self.opts.others > 0 {
            self.children_of(&parents)
                .into_iter()
                .filter(|(c, _)| *c != person)
                .collect()
        } else {
            Vec::new()
        };
        siblings.sort_by_key(|(c, _)| birth_key(&self.tree, *c));
        let my_key = birth_key(&self.tree, person);
        let (before, after): (Vec<_>, Vec<_>) = match side {
            Side::Left => (siblings, Vec::new()),
            Side::Right => (Vec::new(), siblings),
            Side::ByAge => siblings
                .into_iter()
                .partition(|(c, _)| birth_key(&self.tree, *c) < my_key),
        };
        let mut group = Block::default();
        let mut heads = Vec::new();
        let depth = self.opts.others.saturating_sub(1);
        for (sib, k) in &before {
            let (b, h) = self.down(*sib, row, depth, Role::Collateral);
            let off = group.append(b, SIBLING_GAP);
            heads.push((h + off, *k));
        }
        let off = group.append(core, SIBLING_GAP);
        let me = me + off;
        heads.push((me, kinship));
        for (sib, k) in &after {
            let (b, h) = self.down(*sib, row, depth, Role::Collateral);
            let off = group.append(b, SIBLING_GAP);
            heads.push((h + off, *k));
        }
        let block = self.add_ancestors(group, heads, parents, row - 1, gens, side);
        (block, me)
    }
}

/// The gap between two blocks on `row`: the partner gap on `couple_row`, where a family's two
/// parents meet (each is the inner edge of their side of the family), else the sibling gap.
fn gap_on(row: i32, couple_row: i32) -> f64 {
    if row == couple_row {
        PARTNER_GAP
    } else {
        SIBLING_GAP
    }
}

/// The largest shift of `b` that keeps it left of `placed` on every shared row.
fn max_left_shift(placed: &Block, b: &Block, couple_row: i32) -> f64 {
    b.contour
        .iter()
        .filter_map(|(row, (_, right))| {
            placed
                .contour
                .get(row)
                .map(|(left, _)| left - gap_on(*row, couple_row) - right)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The smallest shift of `b` that keeps it right of `placed` on every shared row.
fn min_right_shift(placed: &Block, b: &Block, couple_row: i32) -> f64 {
    b.contour
        .iter()
        .filter_map(|(row, (left, _))| {
            placed
                .contour
                .get(row)
                .map(|(_, right)| right + gap_on(*row, couple_row) - left)
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    ByAge,
}

// ---- Public entry ---------------------------------------------------------------------------

/// A box's two name lines and initials, worded by the tree's name settings (`layout.md`,
/// "Names and colours").
pub fn box_names(p: &Person, settings: &NameSettings) -> ([String; 2], String) {
    let n = &p.name;
    let or = |a: &str, b: &str| if a.is_empty() { b } else { a }.trim().to_owned();
    let (now_given, now_surname) = (
        or(&n.given, &n.birth_given),
        or(&n.surname, &n.birth_surname),
    );
    let (birth_given, birth_surname) = (
        or(&n.birth_given, &n.given),
        or(&n.birth_surname, &n.surname),
    );
    let with = |first: &str, second: &str| {
        if second.is_empty() || first == second {
            first.to_owned()
        } else if first.is_empty() {
            second.to_owned()
        } else {
            format!("{first} ({second})")
        }
    };
    let (given, surname_initial, surname) = match settings.show {
        NameShow::Now => (now_given, now_surname.clone(), now_surname),
        NameShow::Birth => (birth_given, birth_surname.clone(), birth_surname),
        NameShow::NowAndBirth => {
            let s = with(&now_surname, &birth_surname);
            (now_given, now_surname, s)
        }
        NameShow::BirthAndNow => {
            let s = with(&birth_surname, &now_surname);
            (birth_given, birth_surname, s)
        }
    };
    let first = given.split_whitespace().next().unwrap_or("");
    let initials = [first, surname_initial.as_str()]
        .iter()
        .filter_map(|s| s.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    let mut given = if settings.middle_names {
        given.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        first.to_owned()
    };
    let nickname = n.nickname.trim();
    if settings.nicknames && !nickname.is_empty() && nickname != first {
        if !given.is_empty() {
            given.push(' ');
        }
        given.push_str(&format!("“{nickname}”"));
    }
    let lines = if settings.given_first {
        [given, surname]
    } else {
        [surname, given]
    };
    (lines, initials)
}

/// A box's fill under the tree's `colourBy` setting.
pub fn fill(p: &Person, by: ColourBy) -> Fill {
    match by {
        ColourBy::Gender => match p.gender {
            Some(Gender::Female) => Fill::Female,
            Some(Gender::Male) => Fill::Male,
            Some(Gender::Other) => Fill::OtherGender,
            None => Fill::UnknownGender,
        },
        ColourBy::Living if p.is_deceased() => Fill::Deceased,
        ColourBy::Living => Fill::Living,
        ColourBy::Colour => p.colour_rgb().map_or(Fill::Plain, Fill::Label),
        ColourBy::None => Fill::Plain,
    }
}

/// "1931–2008", "b. 1990", "d. 1931" or "".
pub fn years(p: &Person) -> String {
    let year = |e: &crate::model::Event| {
        e.date.and_then(|d| d.sort_point().year).map(|y| {
            if y < 0 {
                format!("{} BCE", -y)
            } else {
                y.to_string()
            }
        })
    };
    match (year(&p.birth), year(&p.death)) {
        (Some(b), Some(d)) => format!("{b}–{d}"),
        (Some(b), None) => format!("b. {b}"),
        (None, Some(d)) => format!("d. {d}"),
        (None, None) if p.is_deceased() => "deceased".into(),
        (None, None) => String::new(),
    }
}

/// Lays out the tree around `focus`. Returns an empty layout if `focus` doesn't exist.
pub fn layout(tree: &Tree, focus: Id, opts: &LayoutOptions) -> Layout {
    if tree.person(focus).is_none() {
        return Layout::default();
    }
    let mut builder = Builder {
        tree: Index::new(tree),
        opts: *opts,
        placed: BTreeSet::new(),
        ghosts: Vec::new(),
    };
    let (core, me) = builder.down(focus, 0, opts.children, Role::Focus);
    let (block, _) = builder.siblings_and_parents(focus, core, me, 0, opts.parents, Side::ByAge);
    finish(tree, focus, opts, block)
}

fn finish(tree: &Tree, focus: Id, opts: &LayoutOptions, block: Block) -> Layout {
    let index = Index::new(tree);
    let height = if opts.show_labels {
        BOX_HEIGHT_WITH_LABEL
    } else {
        BOX_HEIGHT
    } + if opts.show_photos { PHOTO_SPACE } else { 0.0 };
    let min_x = block.contour.values().map(|c| c.0).fold(f64::MAX, f64::min);
    let min_row = block.contour.keys().next().copied().unwrap_or(0);
    let row_y = |row: i32| f64::from(row - min_row) * (height + GENERATION_GAP);
    // Labels describe everyone from the tree's point of view ("me", else the starting person),
    // whoever is focused.
    let viewer = tree.perspective().unwrap_or(focus);
    let relations = opts.show_labels.then(|| Relations::new(tree, viewer));

    let boxes: Vec<PersonBox> = block
        .boxes
        .iter()
        .map(|b| {
            let p = tree.person(b.person);
            let (names, initials) = p
                .map(|p| box_names(p, &tree.settings.names))
                .unwrap_or_default();
            PersonBox {
                person: b.person,
                x: b.x - min_x,
                y: row_y(b.row),
                width: BOX_WIDTH,
                height,
                role: b.role,
                names,
                initials,
                years: p.map(years).unwrap_or_default(),
                label: relations
                    .as_ref()
                    .map(|r| r.describe(b.person))
                    .unwrap_or_default(),
                deceased: p.is_some_and(Person::is_deceased),
                fill: p.map_or(Fill::Plain, |p| fill(p, tree.settings.colour_by)),
                photo: p.and_then(|p| p.photo).filter(|_| opts.show_photos),
            }
        })
        .collect();

    let mut lines = Vec::new();
    // Child lines, family by family, drawn once every rail can be placed.
    let mut pending: Vec<Sibship> = Vec::new();
    let mid_y = |b: &PersonBox| b.y + b.height / 2.0;
    for rel in &block.rels {
        match rel {
            Rel::Couple { a, b, current } => {
                let (l, r) = if boxes[*a].x < boxes[*b].x {
                    (&boxes[*a], &boxes[*b])
                } else {
                    (&boxes[*b], &boxes[*a])
                };
                let kind = if *current {
                    LineKind::Partner
                } else {
                    LineKind::ExPartner
                };
                let adjacent = clear_between(&boxes, l, r);
                let points = if adjacent {
                    vec![(l.x + l.width, mid_y(l)), (r.x, mid_y(r))]
                } else {
                    // Not side by side: route over the top of the boxes between them.
                    let top = l.y - GENERATION_GAP / 4.0;
                    let (lx, rx) = (l.x + l.width * 0.75, r.x + r.width * 0.25);
                    vec![(lx, l.y), (lx, top), (rx, top), (rx, r.y)]
                };
                lines.push(Connector { kind, points });
            }
            Rel::Family { parents, children } => {
                let (ax, ay) = match parents.as_slice() {
                    [p] => (boxes[*p].x + BOX_WIDTH / 2.0, boxes[*p].y + height),
                    [p, q] => {
                        let (l, r) = if boxes[*p].x < boxes[*q].x {
                            (&boxes[*p], &boxes[*q])
                        } else {
                            (&boxes[*q], &boxes[*p])
                        };
                        let adjacent = clear_between(&boxes, l, r);
                        let x = (l.x + l.width + r.x) / 2.0;
                        (x, if adjacent { mid_y(l) } else { l.y + height })
                    }
                    _ => continue,
                };
                let child_top = children
                    .iter()
                    .map(|(c, _)| boxes[*c].y)
                    .fold(f64::MAX, f64::min);
                let base = child_top - GENERATION_GAP / 2.0;
                for (kind, group) in [(LineKind::Child, true), (LineKind::ChildOther, false)] {
                    let xs: Vec<f64> = children
                        .iter()
                        .filter(|(_, k)| *k == group)
                        .map(|(c, _)| boxes[*c].x + BOX_WIDTH / 2.0)
                        // A child just off the drop joins it straight down, inside their box.
                        .map(|x| if (x - ax).abs() <= SNAP { ax } else { x })
                        .collect();
                    if xs.is_empty() {
                        continue;
                    }
                    let lo = xs.iter().copied().fold(ax, f64::min);
                    let hi = xs.iter().copied().fold(ax, f64::max);
                    pending.push(Sibship {
                        kind,
                        drop: (ax, ay),
                        xs,
                        lo,
                        hi,
                        base,
                        child_top,
                    });
                }
            }
        }
    }
    // Rails go in widest first, each at the level that crosses the fewest lines already drawn:
    // a family whose rail runs past a neighbouring family's drop sits below it.
    pending.sort_by(|a, b| (b.hi - b.lo).total_cmp(&(a.hi - a.lo)));
    // Only lines into the same row of children, and near this family, can meet its lines.
    let mut drawn: BTreeMap<i64, Segments> = BTreeMap::new();
    for s in pending {
        let row = drawn.entry(s.child_top.round() as i64).or_default();
        let near = row.near(s.lo - SIBLING_GAP, s.hi + SIBLING_GAP);
        let rail = [0.0, -8.0, 8.0, -16.0, 16.0]
            .iter()
            .map(|d| s.base + d)
            .min_by_key(|&y| near.conflicts(&s.segments(y)))
            .unwrap_or(s.base);
        let segs = s.segments(rail);
        for &(a, b) in &segs {
            lines.push(Connector {
                kind: s.kind,
                points: vec![a, b],
            });
        }
        row.0.extend(segs);
    }

    // Secondary parent sets, when both ends are on screen.
    let visible: BTreeMap<Id, &PersonBox> = boxes
        .iter()
        .filter(|b| b.role != Role::Ghost)
        .map(|b| (b.person, b))
        .collect();
    for (&child, cbox) in &visible {
        for (_, set) in index.parent_sets_of(child).iter().skip(1) {
            for parent in &set.parents {
                if let Some(pbox) = visible.get(parent) {
                    let kind = if set.kind() == ParentKind::Biological {
                        LineKind::Child
                    } else {
                        LineKind::ChildOther
                    };
                    let (px, py) = (pbox.x + BOX_WIDTH / 2.0, pbox.y + height);
                    let (cx, cy) = (cbox.x + BOX_WIDTH / 2.0, cbox.y);
                    let mid = (py + cy) / 2.0;
                    lines.push(Connector {
                        kind,
                        points: vec![(px, py), (px, mid), (cx, mid), (cx, cy)],
                    });
                }
            }
        }
    }

    // Ghosts point at the real box.
    for g in boxes.iter().filter(|b| b.role == Role::Ghost) {
        if let Some(real) = visible.get(&g.person) {
            lines.push(Connector {
                kind: LineKind::GhostLink,
                points: vec![
                    (g.x + BOX_WIDTH / 2.0, g.y + height / 2.0),
                    (real.x + BOX_WIDTH / 2.0, real.y + height / 2.0),
                ],
            });
        }
    }

    let width = boxes.iter().map(|b| b.x + b.width).fold(0.0, f64::max);
    let height_total = boxes.iter().map(|b| b.y + b.height).fold(0.0, f64::max);
    Layout {
        boxes,
        lines,
        width,
        height: height_total,
        show_photos: opts.show_photos,
    }
}

type Segment = ((f64, f64), (f64, f64));

/// One family's children of one kind (kinship or not), waiting for their rail's height.
struct Sibship {
    kind: LineKind,
    /// Where the line leaves the parents.
    drop: (f64, f64),
    /// Where each child's line meets them, left to right.
    xs: Vec<f64>,
    lo: f64,
    hi: f64,
    /// The rail's default height, halfway between the rows.
    base: f64,
    child_top: f64,
}

impl Sibship {
    /// The drop, the rail and the line down to each child, with the rail at `rail`.
    fn segments(&self, rail: f64) -> Vec<Segment> {
        let (ax, ay) = self.drop;
        let mut out = vec![((ax, ay), (ax, rail))];
        if self.hi > self.lo {
            out.push(((self.lo, rail), (self.hi, rail)));
        }
        out.extend(self.xs.iter().map(|&x| ((x, rail), (x, self.child_top))));
        out
    }
}

/// Child line segments already drawn, each horizontal or vertical.
#[derive(Default)]
struct Segments(Vec<Segment>);

impl Segments {
    /// The segments reaching into the band from `lo` to `hi` across.
    fn near(&self, lo: f64, hi: f64) -> Segments {
        Segments(
            self.0
                .iter()
                .filter(|s| s.0.0.max(s.1.0) >= lo && s.0.0.min(s.1.0) <= hi)
                .copied()
                .collect(),
        )
    }

    /// How many times `new` crosses or runs along the drawn lines.
    fn conflicts(&self, new: &[Segment]) -> usize {
        let horizontal = |s: &Segment| (s.0.1 - s.1.1).abs() < 0.5;
        let within = |v: f64, a: f64, b: f64| v > a.min(b) + 0.5 && v < a.max(b) - 0.5;
        let crosses =
            |h: &Segment, v: &Segment| within(v.0.0, h.0.0, h.1.0) && within(h.0.1, v.0.1, v.1.1);
        let mut n = 0;
        for a in new {
            for b in &self.0 {
                n += match (horizontal(a), horizontal(b)) {
                    (true, false) => usize::from(crosses(a, b)),
                    (false, true) => usize::from(crosses(b, a)),
                    // Two rails on one level that overlap or nearly meet read as one.
                    (true, true) => usize::from(
                        (a.0.1 - b.0.1).abs() < 0.5
                            && a.0.0.min(a.1.0) < b.0.0.max(b.1.0) + SIBLING_GAP
                            && a.0.0.max(a.1.0) > b.0.0.min(b.1.0) - SIBLING_GAP,
                    ),
                    (false, false) => 0,
                };
            }
        }
        n
    }
}

/// True when no other box sits between `l` and `r` on their row.
fn clear_between(boxes: &[PersonBox], l: &PersonBox, r: &PersonBox) -> bool {
    !boxes.iter().any(|b| b.y == l.y && b.x > l.x && b.x < r.x)
}
