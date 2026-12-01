# Relationship labels

Bloodline labels every person relative to "me", the person marked as the tree's owner ("This Is
Me"), whoever is focused: focusing on your grandfather changes the view, not the words. A tree
with no "me" uses its starting person (`settings.defaultFocus`) instead, and only a tree with
neither is labelled relative to the focused person. The sidebar shows the label for the
selected person, and the tree can show one under each box.
`bloodline-core` computes the labels, so both apps word them identically.

## Which links count

| Parent-set kind | Counts as kinship? | Label of the direct link |
|---|---|---|
| `biological`, `surrogate` | yes | mother / father / parent; daughter / son / child |
| `adopted` | yes: adoptive families are family | as biological, with "(adoptive)" in the sidebar only |
| `step` | no; direct link only | stepmother / stepfather / step-parent; stepdaughter / stepson / stepchild |
| `foster` | no; direct link only | foster mother / father / parent; foster daughter / son / child |
| `guardian` | no; direct link only | guardian; ward |
| `godparent` | no; direct link only | godmother / godfather / godparent; goddaughter / godson / godchild |
| `owner` (pets) | no; direct link only | pet; owner |
| `other` | no; direct link only | its `kindDescription`, or "parent figure" / "child figure" |

A tree setting can later treat adoptive links as direct-only too. The default counts them,
because that is what most families expect.

## Blood relatives

Search upward from the focus F and the target T over kinship links, recording each ancestor's
distance from each of them. Pick the common ancestor(s) that minimise `a + b`, where `a` is the
number of generations from F up to the ancestor and `b` from T up to it. Ties pick the smallest
`max(a, b)`.

| a | b | Label (female / male / neutral) |
|---|---|---|
| 0 | 0 | (the focus) "you" / the person's own name in the sidebar |
| 0 | 1 | daughter / son / child |
| 0 | 2 | granddaughter / grandson / grandchild |
| 0 | n ≥ 3 | great-…-granddaughter: n − 2 "great-"s; from 4 greats on, "4× great-granddaughter" |
| 1 | 0 | mother / father / parent |
| n | 0 | grandmother… and great-…, as for descendants |
| 1 | 1 | sister / brother / sibling |
| 1 | 2 | niece / nephew / sibling's child |
| 1 | n ≥ 3 | grandniece / grandnephew, then great-grandniece… (n − 3 "great-"s) |
| 2 | 1 | aunt / uncle / parent's sibling |
| n ≥ 3 | 1 | great-aunt / great-uncle, then great-great-… (n − 2 "great-"s) |
| a ≥ 2 | b ≥ 2 | cousin: degree `min(a, b) − 1`, removed `|a − b|` |

Cousins are written "first cousin", "second cousin", … ("cousin" alone in the tree box when space is
short), then "once removed", "twice removed", "3× removed". Removed cousins don't say up or down;
the sidebar adds "(your parent's first cousin)" when `a > b` to make it clear.

**Half relations:** when F and T descend from just one of the common ancestors (not both of a
couple), prefix "half-": half-sister, half-aunt, half-first cousin. Two people are full siblings
when they have kinship parent sets with the same parents (two siblings with the same single
known mother are full siblings); sharing only some parents makes them half siblings. Siblings with the same parents in different
parent-set ranks (one adopted) are still full siblings.

**Double relations** (two pairs of siblings marrying, pedigree collapse): use the closest path for
the label and list the other paths in the sidebar under "Also related as".

**Twins:** siblings with the same birth date are "twin sister" / "twin brother" / "twin".

## Partners and in-laws

Checked only when T is not a blood relative of F. If T is both, the blood label wins and the
sidebar lists the other.

| T is… | Label |
|---|---|
| F's current partner, `kind` married | wife / husband / spouse |
| F's current partner, other kinds | partner, fiancée / fiancé (engaged) |
| F's former partner | ex-wife / ex-husband / ex-partner; "late wife / husband" when the partner died during the partnership |
| parent of F's partner | mother-in-law / father-in-law / parent-in-law |
| sibling of F's partner, or partner of F's sibling | sister-in-law / brother-in-law / sibling-in-law |
| partner of F's child | daughter-in-law / son-in-law / child-in-law |
| child of F's partner, not F's child | stepdaughter / stepson / stepchild |
| partner of F's parent, not F's parent | stepmother / stepfather / step-parent |
| child of F's step-parent, not F's sibling | stepsister / stepbrother / step-sibling |
| partner of F's aunt or uncle | aunt / uncle "by marriage" |
| any other partner of a blood relative R | "<R's label>'s wife / husband / partner", e.g. "cousin's husband" |
| any blood relative of F's partner | "<partner word>'s <label>", e.g. "husband's cousin" |

In-law and step labels use only current partnerships and partnerships ended by death, unless the
tree setting "Keep in-laws after divorce" is on. Anyone else connected only through two or more
marriages is "related by marriage", with the path in the sidebar.

## Neutral wording

People with `gender: other` or unknown get the neutral form in every row. Only the target's
gender matters ("your aunt"). The focus person's gender is never used.

## Tests

`core/tests/relationships.rs` builds a fixed fixture family of about 40 people, with every row above
plus half, double, adopted, step and same-sex cases, and asserts the label for each pair.
Translations (Fluent) come after 1.0; the label code returns a structured `Relationship` value,
and only a final formatting step produces English text.
