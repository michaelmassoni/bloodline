# Tree layout

The core computes the tree drawing. Both apps receive a list of boxes and connector lines with
coordinates and draw them. Neither app positions anything itself, so the tree looks the same
on Linux and Android, in exports and in print.

## Input and output

```rust
layout(tree: &Tree, focus: PersonId, opts: &LayoutOptions) -> Layout

LayoutOptions { parents: u8, children: u8, others: u8, direction: Down, show_labels: bool }

Layout {
    boxes: Vec<PersonBox>,      // person, x, y, w, h, role, relationship label, ghost-of
    lines: Vec<Connector>,      // kind, polyline points
    bounds: Rect,
}
```

- **Units** are abstract points. Boxes are fixed size: 160 × 72, or 160 × 88 with labels shown.
  Gaps: 16 between siblings, 8 between partners, 56 between generations.
- **Fixed-size boxes** keep the layout independent of fonts. Each app draws, top to bottom:
  - given names (ellipsised),
  - surname (ellipsised),
  - years ("1931–2008", "b. 1990", "d. 1931"),
  - the optional relationship label.
- `role` is one of `focus`, `ancestor`, `descendant`, `partner`, `collateral` or `ghost`, so
  the apps can style boxes (the focus box is emphasised).
- Connector `kind` is one of `partner`, `exPartner`, `child` (kinship link), `childOther`
  (step, foster, and so on: dashed) or `ghostLink`.

## What is shown (Family Echo's "partial" view)

From the focus F:
- **Direct line:** F's ancestors up to `parents` generations, through rank-1 parent sets.
  Descendants go down `children` generations.
- **Partners:** F and every shown descendant appear with all their partners. Current partners
  sit next to the person, then former partners, in `order` or date order.
- **Collateral relatives** (`others`):
  - `0`: none.
  - `1`: siblings of F and of every shown ancestor (aunts, great-aunts …), with their partners.
  - `n`: also n − 1 generations of those siblings' descendants (nephews, first cousins …).
- Each person is drawn at most once. If someone would appear twice (cousin marriage, pedigree
  collapse), the second place gets a small **ghost** box joined to the real one by a `ghostLink`
  line. Clicking the ghost focuses the real box.
- **Step-families of the focus:** the focused person's partners also get their own other
  partners beside them (outward) with those children below, labelled as step-children.
- **Half-relatives:** when `others` ≥ 1, each shown ancestor also gets their other partners
  beside them (on the outer side: left for the father's side, right for the mother's), with the
  children of those partnerships (half-siblings of the person below) under them.
- **Secondary parent sets** (ranks 2 and 3) are drawn as `childOther` lines to those parents when
  they are already on screen. Otherwise they are listed in the sidebar only.

## Algorithm

The tree is laid out in two halves that share F's row.

1. **Down half:** family units. A unit is a person plus their partners in a row, with each
   partnership's children as sub-units centred below the midpoint of that partnership's line. A
   person's children with no known co-parent hang from the person alone. The units are laid out
   as a tidy tree (Reingold–Tilford with Walker's linear-time improvements): it places subtrees
   left to right, pushes each one against the right contour of the previous, and centres parents
   over their children.
2. **Up half:** a tree growing upward. The father's side is placed as close to centred over
   the children as the contours allow, but may only move left; the mother's side sits right
   beside him where there is room, and may only move right. Neither side is ever pushed into
   boxes already placed. Each ancestor couple sits above their child on the
   direct line. Collateral siblings sit beside that child (older to the left, younger to the
   right, by the birth sort key), each with their own small down-tree of `others − 1`
   generations. Father's side goes to the left and mother's side to the right; for same-sex or
   unknown-gender parents, the parent with the lower uuid goes to the left.
3. **Join:** align both halves on F's box, then shift the up half's collateral subtrees apart
   wherever their contours collide with the down half's on F's row.
4. **Normalise:** translate so `bounds` starts at (0, 0), and route connectors as orthogonal
   polylines: partner bars at mid-box height, child lines dropping from the bar's midpoint to a
   sibling rail, then down to each child.

**Ordering is fully deterministic:**
- siblings by sort key, then `birthOrder`, then uuid;
- partners by current first, then `order`, then start date, then uuid.

The same input always gives the same layout.

## Interaction contract

- Changing focus produces a new `Layout`. Apps animate each box from its old position to its
  new one, matched by person id, over about 250 ms, and fade boxes in or out.
- Apps keep the focus box at the same screen position during the animation, so the tree slides
  around the person you clicked.
- Hit testing uses the box rectangles. Apps don't need anything else from the core to draw.

## Later views (not in 1.0)

- Family Echo's "complete" view, with everyone in one drawing, using the same unit packer from
  the oldest ancestor.
- Left-to-right or upward directions, which transform the output coordinates.

## Tests

- Golden snapshots of `Layout` (as JSON) and of the SVG render for fixture trees: a simple
  family, multiple marriages, half siblings, adoption, cousin marriage (ghosts), a deep
  pedigree, and a wide sibship.
- Property tests on random trees:
  - boxes never overlap,
  - every connector ends on a box edge,
  - the same input gives the same output,
  - every person within the configured generations is shown exactly once (plus ghosts).
