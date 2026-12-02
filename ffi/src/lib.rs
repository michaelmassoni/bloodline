//! The core as the Android app sees it, through UniFFI.
//!
//! One [`Session`] per open file wraps the core's `Editor`. Kotlin passes ids as strings and gets
//! flat records back (a laid-out tree, box by box), so every rule stays in the core and Kotlin
//! only draws.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use bloodline_core::layout::{self, Fill, LineKind, Role};
use bloodline_core::{Editor, Id, Tree, file, sync};

mod person;
mod save;

pub use person::*;
pub use save::*;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum BloodlineError {
    /// The file couldn't be opened; the message is worded for the user.
    #[error("{reason}")]
    File { reason: String },
    #[error("no person with id {id}")]
    NoSuchPerson { id: String },
    /// An edit was refused; the message is worded for the user.
    #[error("{reason}")]
    Edit { reason: String },
}

/// How much of the tree to show and how boxes look. Per device, not stored in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct LayoutOptions {
    pub parents: u8,
    pub children: u8,
    pub others: u8,
    pub show_labels: bool,
    pub show_photos: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BoxRole {
    Focus,
    Ancestor,
    Descendant,
    Partner,
    Collateral,
    Ghost,
}

/// A box's fill, chosen by the tree's `colourBy` setting. Apps map it to their palettes;
/// `Label` is drawn as is, with dark text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BoxFill {
    Female,
    Male,
    OtherGender,
    UnknownGender,
    Living,
    Deceased,
    Label { rgb: u32 },
    Plain,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PersonBox {
    pub person: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub role: BoxRole,
    /// The two name lines, top to bottom. Apps ellipsise them to fit.
    pub name_lines: Vec<String>,
    pub initials: String,
    pub years: String,
    pub label: String,
    pub deceased: bool,
    /// Whether to draw the fill through [`grey_out`]: deceased people (`layout.md`).
    pub greyed: bool,
    pub fill: BoxFill,
    /// The fill on a light background (the light theme and print).
    pub light_rgb: u32,
    /// The media id of the profile photo, when photos are shown.
    pub photo: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LineStyle {
    Partner,
    ExPartner,
    Child,
    /// A non-kinship parent-child line (step, foster …), drawn dashed.
    ChildOther,
    GhostLink,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Line {
    pub style: LineStyle,
    /// How to draw it, from the core (`layout.md`): width, dash and gap lengths (empty when
    /// solid), and the opacity to apply to the app's line colour.
    pub width: f64,
    pub dash: Vec<f64>,
    pub opacity: f64,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TreeLayout {
    pub boxes: Vec<PersonBox>,
    pub lines: Vec<Line>,
    pub width: f64,
    pub height: f64,
    pub show_photos: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct Sizes {
    pub photo_space: f64,
    pub photo_size: f64,
}

/// Layout constants the app needs to draw boxes the way the desktop does.
#[uniffi::export]
pub fn sizes() -> Sizes {
    Sizes {
        photo_space: layout::PHOTO_SPACE,
        photo_size: layout::PHOTO_SIZE,
    }
}

/// A deceased person's box fill, from their fill in either palette.
#[uniffi::export]
pub fn grey_out(rgb: u32) -> u32 {
    layout::grey_out(rgb)
}

/// An open tree.
#[derive(uniffi::Object)]
pub struct Session {
    state: Mutex<State>,
    issues: Vec<String>,
}

/// Everything a session changes, behind one lock so the tree and what is known about its file
/// never disagree.
pub(crate) struct State {
    pub(crate) editor: Editor,
    /// The app's private folder for merge bases and backups (`sync`), if it has one.
    pub(crate) root: Option<PathBuf>,
    /// The fingerprint of the file's bytes as this session last read or wrote them.
    pub(crate) fingerprint: Option<String>,
    /// The tree as it was in the file then: the base for merging changes made elsewhere.
    pub(crate) base: Option<Tree>,
    /// Changes from another device waiting for the user to settle conflicts.
    pub(crate) pending: Option<save::Pending>,
}

#[uniffi::export]
impl Session {
    /// Opens a `.bloodline` file from its bytes (Android reads them through SAF). `data_dir` is
    /// the app's private folder, where merge bases and backups are kept.
    #[uniffi::constructor]
    pub fn open(bytes: Vec<u8>, data_dir: Option<String>) -> Result<Arc<Self>, BloodlineError> {
        let opened = file::from_bytes(&bytes).map_err(|e| BloodlineError::File {
            reason: e.to_string(),
        })?;
        let root = data_dir.map(PathBuf::from);
        if let Some(root) = &root {
            // Best effort: without a base, a later merge falls back to the newer change winning.
            let _ = sync::store_base(root, &opened.document.tree);
        }
        Ok(Arc::new(Self {
            issues: opened.issues.iter().map(ToString::to_string).collect(),
            state: Mutex::new(State {
                base: Some(opened.document.tree.clone()),
                fingerprint: Some(sync::fingerprint(&bytes)),
                editor: Editor::new(opened.document, opened.read_only),
                root,
                pending: None,
            }),
        }))
    }

    /// A new tree with one person in it, who is "me" and where the tree starts. Save it to a
    /// new file with [`Session::prepare_save`] (passing no current bytes).
    #[uniffi::constructor]
    pub fn create(name: String, data_dir: Option<String>) -> Arc<Self> {
        let (editor, _) = Editor::new_tree(
            name.trim(),
            bloodline_core::edit::IdSource::Random,
            bloodline_core::edit::Clock::System,
        );
        Arc::new(Self {
            issues: Vec::new(),
            state: Mutex::new(State {
                editor,
                root: data_dir.map(PathBuf::from),
                fingerprint: None,
                base: None,
                pending: None,
            }),
        })
    }

    pub fn tree_name(&self) -> String {
        self.state().editor.tree().name.clone()
    }

    /// True when the file is from a newer Bloodline: show it, don't save it.
    pub fn is_read_only(&self) -> bool {
        self.state().editor.is_read_only()
    }

    /// Problems found in the file, for the user to fix.
    pub fn issues(&self) -> Vec<String> {
        self.issues.clone()
    }

    /// Who the tree opens on and "Back to start" returns to.
    pub fn start_person(&self) -> Option<String> {
        self.state()
            .editor
            .tree()
            .start_person()
            .map(|id| id.to_string())
    }

    /// Whether `person` is (still) in the tree.
    pub fn has_person(&self, person: String) -> bool {
        parse_id(&person).is_some_and(|id| self.state().editor.tree().person(id).is_some())
    }

    /// The tree's own generation settings, with photos shown when anyone has one.
    pub fn default_options(&self) -> LayoutOptions {
        let st = self.state();
        let tree = st.editor.tree();
        let g = tree.settings.generations;
        LayoutOptions {
            parents: g.parents,
            children: g.children,
            others: g.others,
            show_labels: false,
            show_photos: tree.has_photos(),
        }
    }

    /// The tree laid out around `focus`.
    pub fn layout(
        &self,
        focus: String,
        options: LayoutOptions,
    ) -> Result<TreeLayout, BloodlineError> {
        let st = self.state();
        let tree = st.editor.tree();
        let focus = parse_id(&focus)
            .filter(|id| tree.person(*id).is_some())
            .ok_or(BloodlineError::NoSuchPerson { id: focus })?;
        let opts = layout::LayoutOptions {
            parents: options.parents,
            children: options.children,
            others: options.others,
            show_labels: options.show_labels,
            show_photos: options.show_photos,
        };
        Ok(convert(layout::layout(tree, focus, &opts)))
    }

    /// The bytes of a media file (a profile photo), by media id.
    pub fn media(&self, media: String) -> Option<Vec<u8>> {
        let st = self.state();
        let doc = st.editor.document();
        let m = doc.tree.media.get(&parse_id(&media)?)?;
        doc.media.get(&m.file).cloned()
    }
}

impl Session {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock can't leave the editor half-changed (edits are
        // transactions), so a poisoned lock is still safe to use.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(crate) fn parse_id(s: &str) -> Option<Id> {
    s.parse().ok()
}

fn convert(l: layout::Layout) -> TreeLayout {
    TreeLayout {
        boxes: l
            .boxes
            .into_iter()
            .map(|b| PersonBox {
                greyed: b.greyed(),
                person: b.person.to_string(),
                x: b.x,
                y: b.y,
                width: b.width,
                height: b.height,
                role: match b.role {
                    Role::Focus => BoxRole::Focus,
                    Role::Ancestor => BoxRole::Ancestor,
                    Role::Descendant => BoxRole::Descendant,
                    Role::Partner => BoxRole::Partner,
                    Role::Collateral => BoxRole::Collateral,
                    Role::Ghost => BoxRole::Ghost,
                },
                name_lines: b.names.to_vec(),
                initials: b.initials,
                years: b.years,
                label: b.label,
                deceased: b.deceased,
                light_rgb: b.fill.light_rgb(),
                fill: match b.fill {
                    Fill::Female => BoxFill::Female,
                    Fill::Male => BoxFill::Male,
                    Fill::OtherGender => BoxFill::OtherGender,
                    Fill::UnknownGender => BoxFill::UnknownGender,
                    Fill::Living => BoxFill::Living,
                    Fill::Deceased => BoxFill::Deceased,
                    Fill::Label(rgb) => BoxFill::Label { rgb },
                    Fill::Plain => BoxFill::Plain,
                },
                photo: b.photo.map(|id| id.to_string()),
            })
            .collect(),
        lines: l
            .lines
            .into_iter()
            .map(|c| Line {
                width: c.kind.stroke().width,
                dash: c.kind.stroke().dash.to_vec(),
                opacity: c.kind.stroke().opacity,
                style: match c.kind {
                    LineKind::Partner => LineStyle::Partner,
                    LineKind::ExPartner => LineStyle::ExPartner,
                    LineKind::Child => LineStyle::Child,
                    LineKind::ChildOther => LineStyle::ChildOther,
                    LineKind::GhostLink => LineStyle::GhostLink,
                },
                points: c.points.into_iter().map(|(x, y)| Point { x, y }).collect(),
            })
            .collect(),
        width: l.width,
        height: l.height,
        show_photos: l.show_photos,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bloodline_core::edit::{Clock, IdSource, Relative};
    use bloodline_core::model::Timestamp;

    /// A small invented family, saved to bytes the way a file on disk would be.
    fn family() -> (Vec<u8>, Id, Id) {
        let (mut e, me) = Editor::new_tree(
            "Fixture",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        );
        let mut p = e.tree().people[&me].clone();
        p.name.given = "Ann".into();
        p.name.surname = "Lee".into();
        e.update_person(me, p).unwrap();
        let mum = e.add_relative(me, Relative::Parent, None).unwrap();
        let mut m = e.tree().people[&mum].clone();
        m.deceased = true;
        e.update_person(mum, m).unwrap();
        e.add_relative(me, Relative::Partner { current: true }, None)
            .unwrap();
        (file::to_bytes(e.document()).unwrap(), me, mum)
    }

    #[test]
    fn opens_a_file_and_lays_it_out() {
        let (bytes, me, mum) = family();
        let s = Session::open(bytes, None).unwrap();
        assert_eq!(s.tree_name(), "Fixture");
        assert!(!s.is_read_only());
        assert!(s.issues().is_empty());
        assert_eq!(s.start_person(), Some(me.to_string()));

        let l = s.layout(me.to_string(), s.default_options()).unwrap();
        assert_eq!(l.boxes.len(), 3);
        let focus = l.boxes.iter().find(|b| b.role == BoxRole::Focus).unwrap();
        assert_eq!(focus.person, me.to_string());
        assert_eq!(focus.name_lines.join(" ").trim(), "Ann Lee");
        assert!(!focus.greyed);
        let m = l
            .boxes
            .iter()
            .find(|b| b.person == mum.to_string())
            .unwrap();
        assert!(m.greyed && m.deceased);
        assert_eq!(grey_out(0x808080), 0x808080);
        assert!(l.lines.iter().any(|x| x.style == LineStyle::Partner));
        assert!(l.lines.iter().any(|x| x.style == LineStyle::Child));
        let partner = l
            .lines
            .iter()
            .find(|x| x.style == LineStyle::Partner)
            .unwrap();
        assert!(
            partner.width
                > l.lines
                    .iter()
                    .find(|x| x.style == LineStyle::Child)
                    .unwrap()
                    .width
        );
    }

    #[test]
    fn layout_matches_the_core() {
        let (bytes, me, _) = family();
        let s = Session::open(bytes.clone(), None).unwrap();
        let ours = s.layout(me.to_string(), s.default_options()).unwrap();
        let doc = file::from_bytes(&bytes).unwrap().document;
        let core = layout::layout(&doc.tree, me, &layout::LayoutOptions::default());
        assert_eq!(ours, convert(core));
    }

    #[test]
    fn refuses_garbage_and_unknown_people() {
        assert!(matches!(
            Session::open(b"not a zip".to_vec(), None),
            Err(BloodlineError::File { .. })
        ));
        let (bytes, _, _) = family();
        let s = Session::open(bytes, None).unwrap();
        let opts = s.default_options();
        assert!(matches!(
            s.layout("nonsense".into(), opts),
            Err(BloodlineError::NoSuchPerson { .. })
        ));
        assert!(s.layout(Id::nil().to_string(), opts).is_err());
        assert_eq!(s.media("nonsense".into()), None);
    }
}
