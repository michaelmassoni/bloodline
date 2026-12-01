# The `.bloodline` file format, version 1

A `.bloodline` file holds one family tree: people, partnerships, parent links, custom fields,
photos and attached files. Both apps read and write exactly this format through `bloodline-core`.
This document is the contract; the code follows it, and a change here comes first.

Goals, in priority order:
1. **Never lose data.** Crash-safe saves, unknown fields kept, deletes recorded as tombstones.
2. **Merge cleanly** when a sync service (OpenCloud, Nextcloud, Syncthing) produces two copies.
3. **Readable and diffable.** Unzip it and the tree is plain, stable, pretty-printed JSON.
4. **Easy to convert** to and from FamilyScript and GEDCOM without losing what they hold.

## Container

A standard zip archive (deflate or stored; no encryption, no zip64 needed under 4 GB).

| Entry | Required | Contents |
|---|---|---|
| `mimetype` | yes, **first**, **stored** (uncompressed) | `application/vnd.bloodline+zip`, no newline |
| `tree.json` | yes | The tree (below). UTF-8, no BOM. Deflated. |
| `media/<uuid>.<ext>` | no | Photos and attached files, one per `media` record. Stored, not deflated (already compressed). |

- Putting `mimetype` first and uncompressed (as ODF and EPUB do) lets tools identify the file
  from its first bytes.
- Readers ignore entries they don't know and writers drop them. Only `tree.json` and media
  referenced from it are meaningful.
- Entry names are UTF-8 with `/` separators. A reader rejects names containing `..`, a leading
  `/` or a backslash.

## `tree.json`

Pretty-printed with two-space indentation, object keys sorted, a trailing newline. Saving a file
without changes gives a byte-identical `tree.json`, so diffs show only real edits.

```json
{
  "format": "bloodline",
  "version": 1,
  "id": "0193b7e2-…",
  "name": "My Family",
  "created": "2026-12-01T02:45:00.000Z",
  "settings": { … },
  "fields": { "<uuid>": CustomField, … },
  "people": { "<uuid>": Person, … },
  "partnerships": { "<uuid>": Partnership, … },
  "parentSets": { "<uuid>": ParentSet, … },
  "media": { "<uuid>": Media, … }
}
```

- `format` must be `"bloodline"`. `version` is an integer (see Versioning).
- `id` identifies the tree, so two copies of the same tree can be recognised as such when merging.
- Each collection is an object keyed by the record's id, which keeps diffs and merges per record.

### Common rules

- **Ids** are lowercase UUIDv7 strings (time-ordered). They never change and are never reused.
- **Every record** has these keys:
  - `created`: RFC 3339 UTC timestamp with milliseconds.
  - `modified`: RFC 3339 UTC timestamp, set on every change to the record.
  - `deleted`: `true` when the record is deleted (a tombstone); absent otherwise. A tombstone keeps
    only `created`, `modified` and `deleted`. Tombstones let a merge tell "deleted here" apart from
    "added there", and are pruned after 365 days.
- **Empty values are omitted**: no `null`, `""`, `[]` or `{}` in the output. A missing key means
  unknown or not set.
- **Unknown keys are preserved.** A reader keeps any key it doesn't understand, in any object, and
  writes it back unchanged. This lets an older app edit a file written by a newer one without
  losing the newer data.
- Free text is stored exactly as entered, with `\n` for line breaks. No HTML or markup.

### Dates (`FuzzyDate`)

A string in a subset of EDTF (ISO 8601-2):

| Example | Meaning |
|---|---|
| `1968-07-14` | exact day |
| `1968-07` | some time in July 1968 |
| `1968` | some time in 1968 |
| `XXXX-11-06` | 6 November, year unknown (a birthday with no year) |
| `1968-XX-14` | the 14th of an unknown month in 1968 |
| `1968~` / `1968-07~` | approximately |
| `1968?` | uncertain (recorded but unsure) |
| `1968%` | approximate and uncertain |
| `../1968` | before 1968 |
| `1968/..` | after 1968 |
| `1960/1965-03` | between 1960 and March 1965 |
| `-0027-03-30` | 30 March 27 BCE |
| `Y12345` | years with more than four digits |

- All dates are Gregorian. Years have at least four digits. A leading minus means BCE as
  historians count it (`-0027` is 27 BCE), not ISO astronomical numbering.
- `X` marks a whole unknown component: `XXXX` for the year, `XX` for the month. A known day
  needs a month component, and a known month needs a year component.
- `~`, `?` and `%` apply to the whole date they end. In a range, each end has its own.
- An event can carry a `datePhrase` alongside or instead of `date` for anything that doesn't fit,
  such as "Easter 1903" or "shortly after the war". It is shown as written and not used for sorting.
- **Sort key:** year × 10000 + month × 100 + day, with unknown parts as 0. This matches
  FamilyScript, so siblings order the same way in both apps. A date with an unknown year has no
  sort key. Before, after and between sort by their first known end.

### `Event`

`{ "date": FuzzyDate, "datePhrase": string, "place": string, "note": string }`, all optional.
Places are free text for now. Structured places (with coordinates) are a possible later version.

### `Person`

```json
{
  "created": "…", "modified": "…",
  "name": {
    "given": "Mary Alice",
    "surname": "Smith",
    "birthGiven": "Mary Alice",
    "birthSurname": "Jones",
    "nickname": "Molly",
    "title": "Dr",
    "suffix": "Jr"
  },
  "gender": "female",
  "genderDescription": "",
  "deceased": true,
  "birth":  Event,
  "death":  Event,
  "deathCause": "",
  "burial": Event,
  "birthOrder": 2,
  "contact": {
    "email": "", "website": "", "blog": "", "photoSite": "",
    "homePhone": "", "workPhone": "", "mobilePhone": "",
    "address": "", "other": ""
  },
  "bio": {
    "profession": "", "company": "",
    "interests": "", "activities": "",
    "notes": ""
  },
  "custom": { "<field uuid>": "value" },
  "photo": "<media uuid>",
  "colour": "#c0392b",
  "flag": "AU",
  "pet": "Dog",
  "externalIds": { "familyecho": "R3QK8", "gedcom": "@I12@" }
}
```

- `name.birthGiven` and `name.birthSurname` are kept only when they differ from the current name.
- `gender` is `female`, `male` or `other`. With `other`, `genderDescription` holds free text.
  Missing means unknown. Gender affects only labels ("aunt" or "uncle") and box colour, never
  structure: same-sex parents and partners work exactly the same as any other pair.
- `deceased` is `true` when the person has died, even with no date known. A death date implies it.
- `birthOrder` is a number (decimals allowed, lower is older). It orders siblings only when
  neither has a birth year.
- `colour` is a `#rrggbb` hex string or one of: pink, red, orange, yellow, green, blue, purple,
  white, silver, gold, black. Named colours are drawn as pink `#f6c3d5`, red `#f2a6a6`,
  orange `#f7c99b`, yellow `#f6e7a1`, green `#bfe3b4`, blue `#b5d0f2`, purple `#d3c1ec`, white
  `#ffffff`, silver `#d8d8d8`, gold `#e9d48f` and black `#555555`. Boxes show it only when
  `settings.colourBy` is `colour`.
- `flag` is an ISO 3166-1 alpha-2 country code.
- `pet` is present only for pets. Its value is the kind of animal (free text, "Pet" when unknown). Pets have an owner through a `ParentSet` of kind `owner`.
- `externalIds` maps a source system to its id in that system, to make re-importing from it
  idempotent. Known keys: `familyecho`, `gedcom`, `gedcomUid`.

### `Partnership`

Two people who are or were partners. There is at most one partnership record per pair; its events
cover the whole history (married, divorced, remarried).

```json
{
  "created": "…", "modified": "…",
  "people": ["<person uuid>", "<person uuid>"],
  "current": true,
  "kind": "married",
  "kindDescription": "",
  "events": {
    "start": Event, "engagement": Event, "marriage": Event,
    "separation": Event, "divorce": Event, "annulment": Event,
    "restart": Event, "remarriage": Event, "end": Event, "finalEnd": Event
  },
  "order": 1,
  "notes": ""
}
```

- `people` is sorted (lowest uuid first), so the same pair always gives the same record.
- `current`: `true` for a current partnership, `false` for a former one (ex, widowed and so on).
- `kind`: `married`, `engaged`, `relationship`, `friendship`, `divorced`, `separated`, `annulled`,
  `remarried`, `reconciled` or `other` (with `kindDescription`). This is the partnership's status as
  shown, and the events hold the dates. Missing means unspecified, shown as "partner".
- `current` is always written, even when `false`.
- `order` sorts a person's partners when drawing them (lower first). If absent, the order is by
  start or marriage date.
- Two people who share a child but have no partnership record are drawn as former partners, as in
  Family Echo. No record is created for them until the user edits that partnership.

### `ParentSet`

Links a child to one or two parents of one kind. A person may have up to three parent sets:
for example, birth parents, adoptive parents and step-parents.

```json
{
  "created": "…", "modified": "…",
  "child": "<person uuid>",
  "parents": ["<person uuid>", "<person uuid>"],
  "kind": "biological",
  "kindDescription": "",
  "rank": 1
}
```

- `parents` has one or two ids, sorted. With one, the other parent is unknown.
- `kind`: `biological`, `adopted`, `foster`, `step`, `guardian`, `surrogate`, `godparent`,
  `owner` (pets) or `other` (with `kindDescription`).
- `rank` is 1, 2 or 3. Rank 1 is the parent set the tree draws the child under. The others are
  shown as secondary lines and listed in the sidebar. Ranks are unique per child.
- There are no "mother" and "father" slots. Labels come from each parent's gender.
- Full and half siblings come from parent sets: people who share both parents of a biological set
  are full siblings; people who share exactly one biological parent are half siblings; step
  siblings are the children of a person's step-parent from another partnership.

### `CustomField`

`{ "created", "modified", "label": "Nationality", "order": 1 }`. People store values in
`custom` keyed by the field's uuid. A tree has at most 20 custom fields (Family Echo allows 9).

### `Media`

```json
{
  "created": "…", "modified": "…",
  "file": "media/0193b7e2-….jpg",
  "mime": "image/jpeg",
  "name": "Wedding photo",
  "description": "",
  "date": FuzzyDate,
  "people": ["<person uuid>"],
  "sha256": "…"
}
```

- `file` must exist in the zip. `sha256` is of the file's bytes, so a merge can tell whether two
  copies hold the same file.
- `people` lists who the file is attached to. A person's profile photo is `person.photo`, which
  must point to a media record with an `image/*` mime type.
- Apps should downscale profile photos to at most 1024 px on the long side when importing, but
  attached files are stored unchanged.

### `settings`

Tree-wide settings that travel with the file, unlike per-device preferences such as zoom, theme
and recent files.

```json
{
  "defaultFocus": "<person uuid>",
  "me": "<person uuid>",
  "generations": { "parents": 3, "children": 3, "others": 1 },
  "names": { "show": "now", "givenFirst": true, "middleNames": true, "nicknames": false },
  "colourBy": "gender"
}
```

- `defaultFocus` is who the tree opens on and "Back to start" returns to. `me` is the person
  relationship labels are worded from when no one else is focused ("my cousin").
- `names.show`: `now`, `birth`, `nowAndBirth` or `birthAndNow`. How names and `colourBy` change the
  boxes is in `layout.md` ("Names and colours").
- `colourBy`: `gender`, `living`, `colour` (the person's colour label) or `none`.

## Saving

- **Desktop:** write the whole zip to `<name>.bloodline.tmp` in the same directory, fsync it,
  then rename it over the original (atomic on the same file system).
- **Android (SAF):** copy the current file to the app's private backup directory, then write
  through `openOutputStream(uri, "wt")`. If the write fails, restore from the backup.
- **Both:** keep the 10 most recent versions per tree in the app's private backup directory,
  keyed by tree `id`.
- **Before writing,** check whether the file changed on disk since it was loaded (size, mtime and
  the sha256 of `tree.json`). If it did, merge first (see below), then write.

## Merging

Sync services resolve simultaneous edits by keeping both copies, for example
`Family.sync-conflict-20261201-123456-ABC1234.bloodline` (Syncthing) or
`Family (conflicted copy 2026-12-01).bloodline` (Nextcloud, OpenCloud). Bloodline merges them back.

- **Base:** each app keeps, privately, the last few (5) versions of `tree.json` it loaded or saved
  for each tree `id`. The newest is the common ancestor for changes found on disk, which makes
  the merge a three-way merge. For a conflict copy, the base is the newest kept version that is
  neither side (a conflict copy is often this device's own last save).
- **Per record:** a record changed on only one side takes that side. A record added on either side
  is kept. A record deleted on one side and unchanged on the other is deleted.
- **Per field:** when both sides changed the same record, fields changed on only one side are
  combined. Fields changed on both sides to different values are **conflicts**, shown in a review
  dialog that lets the user pick a side per field. A delete on one side against an edit on the other
  is also a conflict.
- **No base** (for example, a copy that arrived from elsewhere): the newer `modified` wins per
  record, and every record that differs is listed for review.
- **Invariants** are checked after merging, and broken ones are reported for the user to fix
  rather than silently "repaired": unique parent-set ranks, at most three sets per child, and
  references to records that exist.
- After a successful merge the conflict copy is moved to the backup directory, never deleted.
- **When merging happens (desktop):** the app watches the open file. When another device's save
  arrives it is merged in at once (no unsaved edits: the tree simply updates). Saving always
  merges first if the file changed since it was read, so a save never overwrites another
  device's changes. Conflicting fields wait for the user, who may postpone; the file is then not
  saved until they are reviewed. Conflict copies beside the file are offered in a banner.
- **Backups:** before each save the previous file is copied to the app's backup folder; the
  newest 10 per tree are kept (menu: Show Backups). Code: `core/src/merge.rs`, `core/src/sync.rs`.

## Versioning

- `version` increases only for changes an older reader cannot safely ignore. New optional keys
  don't need a bump, since unknown keys are preserved.
- A reader opens files with `version` ≤ its own version, migrating them in memory, and writes
  them back as its own version.
- A reader refuses to **write** a file with a higher `version`, and opens it read-only with a
  message to update the app.

## Mapping from FamilyScript

The FamilyScript importer is exact. Every FamilyScript fact has a home:

| FamilyScript | Bloodline |
|---|---|
| `i` id | `externalIds.familyecho` |
| `p` / `n` / `N` / `T` / `J` | `name.given` / `birthGiven` / `nickname` / `title` / `suffix` |
| `l` / `q` | `name.surname` / `birthSurname` |
| `g` (`m`, `f`, `o…`) | `gender` (+ `genderDescription`) |
| `z` | `deceased` |
| `b`+`v`, `d`+`y`+`Z`, `F`+`U` | `birth`, `death` + `deathCause`, `burial` |
| `O` | `birthOrder` |
| `R` (`1`, a known type such as `dog`, or `o<text>`) | `pet` ("Pet", the type, or the text); a pet's `m`/`f`/`X`… ids become a `ParentSet` of kind `owner` |
| `G` / `H` | `colour` / `flag` |
| `e w B P t k u a C` | `contact.*` |
| `j E I A o` | `bio.*` |
| `1`–`9` + `f` lines | `custom` + `fields` |
| `r` (image id) | `photo` → `media` (if `image-<id>.jpg` sits next to the file) |
| `m`/`f`/`V`, `X`/`Y`/`W`, `K`/`L`/`Q` | `ParentSet` ranks 1, 2, 3 (`V` etc. → `kind`) |
| `s` (current partner) and `p` lines | `Partnership` (`e2` or mutual `s` → `current: true`) |
| `p` line `g` (`o<text>` → `other` + `kindDescription`) | `kind` |
| `p` line `b r m+w t n+y s d a f z` | `events.start`, `engagement`, `marriage`, `restart`, `remarriage`, `separation`, `divorce`, `annulment`, `end`, `finalEnd` |


FamilyScript dates convert as follows. `YYYYMMDD` (years of 4 to 9 digits) becomes EDTF, with `00`
or `0000` parts becoming `X`s or being dropped from the end. The `B` prefix (BCE) becomes a minus.
The suffixes `~` (approximate), `>` (before) and `<` (after) become `~`, `../d` and `d/..`. A
hyphenated range `a-b` becomes `a/b`. For example, `00001106` → `XXXX-11-06`,
`20050400~` → `2005-04~`, `B00270330` → `-0027-03-30`, `19530000>` → `../1953`.

## Mapping to and from GEDCOM

Bloodline reads GEDCOM 5.5.1 and 7.0 (`.ged`) and GEDZIP (`.gdz`), and writes GEDCOM 7.0 by
default, 5.5.1 for older programs, or GEDZIP with photos. The code is in `core/src/gedcom/`.

| Bloodline | GEDCOM |
|---|---|
| Person | `INDI`, with `UID` (7.0) or `_UID` (5.5.1) set to the person's id, so re-importing keeps ids |
| `name.given`, `title`, `nickname`, `suffix` | `NAME` value and `GIVN`, `NPFX`, `NICK`, `NSFX` |
| birth surname / current surname | `NAME /birth surname/` + `SURN`; the current surname as `_MARNM` (5.5.1, as Family Echo writes it) or a second `NAME` with `TYPE MARRIED` (7.0) |
| `gender` | `SEX` `F`/`M`; other is `X` in 7.0, `U` in 5.5.1 |
| birth, death (+ cause), burial | `BIRT`, `DEAT` (`DEAT Y` when deceased with no details) + `CAUS`, `BURI` |
| `bio.profession`, `company` | `OCCU` + `AGNC` |
| contact | `RESI` with `ADDR`, `PHON` (home, mobile, work in that order), `EMAIL`, `WWW` |
| custom fields | `FACT` with `TYPE` = the field's label |
| interests, activities, colour, flag, pet | `_INTERESTS`, `_ACTIVITIES`, `_COLOR`, `_FLAG`, `_PET` |
| notes | `NOTE` (multi-line with `CONT`) |
| photos and files | `OBJE` records with `FILE` (paths `media/<uuid>.<ext>`, inside a GEDZIP) |
| starting person | `HEAD._ROOT` (import also accepts Family Echo's `HEAD.SUBM` pointing at a person) |
| Partnership | `FAM` with `HUSB` (the male partner, or the first) and `WIFE`; `MARR`, `ENGA`, `DIV`, `ANUL`; `EVEN` with `TYPE Relationship`, `Separation`, `Reconciliation`, `Remarriage`, `Ending`; `_CURRENT Y`/`N` |
| Parent set | `CHIL` on the parents' `FAM`, `FAMC` on the child in rank order with `PEDI`: adopted, foster, or (7.0) `OTHER` + `PHRASE` step/guardian/godparent/owner |
| co-parents with no partnership | a `FAM` marked `_COPARENTS Y`, so re-importing doesn't invent a partnership |
| dates | `14 JUL 1968`, `ABT`, `BEF`, `AFT`, `BET … AND …`, `BCE`/`B.C.`; dates GEDCOM can't express (a birthday with no year) go in `PHRASE` (7.0) or `(…)` (5.5.1) |

On import, structures Bloodline doesn't map are kept verbatim in the record's `extra.gedcom`
and written back on export. `CHAN`, `CREA` and `RIN` are dropped. Partnership `kind` comes from the
events (annulled, divorced, married, engaged), or `Relationship` for Family Echo's unmarried
couples with a start date.

**Family Echo users should import FamilyScript rather than GEDCOM:** Family Echo's GEDCOM export
leaves out companies, partnership types without dates, and birthdays with no year.
