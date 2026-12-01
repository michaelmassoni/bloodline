# Tree layout

The core computes the tree drawing. Both apps receive a list of boxes and connector lines with
coordinates and draw them. Neither app positions anything itself, so the tree looks the same
on Linux and Android, in exports and in print.

## Input and output

```rust
layout(tree: &Tree, focus: PersonId, opts: &LayoutOptions) -> Layout

LayoutOptions { parents: u8, children: u8, others: u8, direction: Down, show_labels: bool }

Layout {
    boxes: Vec<PersonBox>,      // person, x, y, w, h, role, name lines, years, label, fill
    lines: Vec<Connector>,      // kind, polyline points
    bounds: Rect,
}
```

- **Units** are abstract points. Boxes are fixed size: 160 × 72, or 160 × 88 with labels shown.
  Gaps: 16 between siblings, 24 between partners (so the partner line is clearly visible), 56
  between generations.
- **Fixed-size boxes** keep the layout independent of fonts. Each app draws, top to bottom:
  - two name lines (ellipsised), worded by the core as described below,
  - years ("1931–2008", "b. 1990", "d. 1931"),
  - the optional relationship label.
- `role` is one of `focus`, `ancestor`, `descendant`, `partner`, `collateral` or `ghost`, so
  the apps can style boxes (the focus box is emphasised).
- Connector `kind` is one of `partner`, `exPartner`, `child` (kinship link), `childOther`
  (step, foster, and so on) or `ghostLink`. The core also says how each is drawn
  (`LineKind::stroke`: width, dash, opacity of the app's line colour), as in Family Echo:
  couples get a heavy line (3), solid while together and dashed once parted; parents and
  children a light one (1.5), dashed for non-kinship links; ghost links a faint dotted one.

### Names and colours

The tree's `settings.names` and `settings.colourBy` (`format.md`) decide what each box says and
its colour. The core works both out, so every app and export agrees:

- **Name parts.** A current name falls back to the birth name and the other way round, so a
  box is never blank when either is known.
- **`names.show`** picks the given names and surname: `now` uses the current ones, `birth` the
  birth ones. `nowAndBirth` shows the current surname with a different birth surname after it
  in brackets ("Smith (Jones)"); `birthAndNow` the other way round ("Jones (Smith)"). Given
  names follow the first of the two.
- **`names.middleNames`** off keeps only the first given name.
- **`names.nicknames`** on adds the nickname after the given names in quotes
  ("Robert “Bob”"), unless it is the same as the first given name.
- **`names.givenFirst`** off puts the surname line above the given names.
- **Initials** (shown in place of a missing photo) are the first letters of the given names and
  surname that `names.show` picks, in that order.
- **`colourBy`** gives each box one fill:
  - `gender`: female, male, other or unknown;
  - `living`: living or deceased;
  - `colour`: the person's colour label as RGB, or plain when they have none;
  - `none`: plain.

  Apps map the gender, living, deceased and plain fills to their own light and dark palettes.
  Colour labels are drawn as given, with dark text.
- **Deceased people** are greyed out, as in Family Echo: apps pass their box fill (from either
  palette, colour labels included) through the core's `PersonBox::shade`, which keeps a fifth of
  the colour (`grey_out`) when `PersonBox::greyed`. Under `colourBy: living` the deceased fill
  is grey already, so it is left alone.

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
2. **Up half:** a tree growing upward. Each side of the family keeps all its relatives on its own outer side:
   within the father's ancestry everything (his siblings, cousins, his parents' other
   families) is placed left of the children, within the mother's everything goes right, and at
   the focus person the father's side goes left and the mother's right. Sides are placed as
   close to centred as the contours allow but only ever move outwards, so nobody is drawn
   between a couple whose children are shown, and their line always starts between them.
3. **Join:** align both halves on F's box, then shift the up half's collateral subtrees apart
   wherever their contours collide with the down half's on F's row.
4. **Normalise:** translate so `bounds` starts at (0, 0), and route connectors as orthogonal
   polylines: partner bars at mid-box height, child lines dropping from the bar's midpoint to a
   sibling rail, then down to each child. A child whose centre is within 12 of the drop is
   joined straight down from the drop (still inside their box), so a few units of offset never
   shows as a kink or as two lines side by side. Rails are placed widest first, each at whichever
   of five heights (halfway between the rows, or 8 or 16 above or below) crosses, overlaps or
   nearly meets the fewest child lines already placed, so a family whose rail runs past a
   neighbouring family's drop sits below it rather than across it. In the up half the gap between the two parents
   is the partner gap, not the sibling gap, so the drop sits over the child.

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
