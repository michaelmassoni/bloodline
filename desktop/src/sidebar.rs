//! The sidebar: details of the focused person, edited in place. Every change goes through the
//! core editor (one undo step per field), so the tree, labels and undo stay consistent.
//!
//! The form is built once and kept. Showing another person fills in the fixed fields' values
//! and rebuilds only the parts whose shape depends on the person (partners, parents, custom
//! fields), which keeps clicking around the tree fast. Each field remembers which person its
//! value was loaded for, so an edit always lands on that person.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use bloodline_core::FuzzyDate;
use bloodline_core::edit::Relative;
use bloodline_core::layout;
use bloodline_core::model::{
    ColourBy, Event, Gender, Id, NAMED_COLOURS, ParentKind, Partnership, PartnershipKind, Person,
    Tree,
};
use bloodline_core::relationship::Relations;
use gtk::glib;

use crate::window::Ui;

const PARTNERSHIP_KINDS: [(&str, Option<PartnershipKind>); 11] = [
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

const PARENT_KINDS: [(&str, ParentKind); 9] = [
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

const GENDERS: [Option<Gender>; 4] = [
    None,
    Some(Gender::Female),
    Some(Gender::Male),
    Some(Gender::Other),
];

/// Finds a descendant widget by its widget name.
fn find(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        if let Some(found) = find(&c, name) {
            return Some(found);
        }
        child = c.next_sibling();
    }
    None
}

fn header_text(tree: &Tree, focus: Id) -> (String, String) {
    let Some(p) = tree.person(focus) else {
        return (String::new(), String::new());
    };
    let mut sub = Vec::new();
    match tree.perspective() {
        Some(me) if me == focus => sub.push("You".to_owned()),
        Some(me) => sub.push(format!("Your {}", Relations::new(tree, me).describe(focus))),
        None => {}
    }
    let years = layout::years(p);
    if !years.is_empty() {
        sub.push(years);
    }
    (p.display_name(), sub.join(" · "))
}

/// Updates the name and subtitle at the top after an edit.
pub fn update_header(slot: &adw::Bin, tree: &Tree, focus: Id) {
    let Some(root) = slot.child() else { return };
    let (name, sub) = header_text(tree, focus);
    if let Some(l) = find(&root, "sidebar-name").and_downcast::<gtk::Label>() {
        l.set_label(&name);
    }
    if let Some(l) = find(&root, "sidebar-sub").and_downcast::<gtk::Label>() {
        l.set_label(&sub);
    }
}

/// Puts the cursor in the first name field (after adding a person).
pub fn focus_first_field(slot: &adw::Bin) {
    let slot = slot.clone();
    glib::idle_add_local_once(move || {
        if let Some(root) = slot.child()
            && let Some(w) = find(&root, "first-field")
        {
            w.grab_focus();
        }
    });
}

/// A text row (for the per-person parts) that saves when Enter is pressed or focus leaves it.
fn entry(
    ui: &Rc<Ui>,
    title: &str,
    value: &str,
    commit: impl Fn(&Rc<Ui>, String) + 'static,
) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(title)
        .text(value)
        .show_apply_button(false)
        .build();
    let last = Rc::new(RefCell::new(value.to_owned()));
    let commit = Rc::new(commit);
    let save = {
        let ui = Rc::downgrade(ui);
        let row = row.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let text = row.text().to_string();
            if *last.borrow() == text {
                return;
            }
            *last.borrow_mut() = text.clone();
            if ui.building.get() {
                let commit = commit.clone();
                glib::idle_add_local_once(move || commit(&ui, text));
            } else {
                commit(&ui, text);
            }
        }
    };
    let save = Rc::new(save);
    let s = save.clone();
    row.connect_entry_activated(move |_| s());
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave(move |_| save());
    row.add_controller(focus);
    row
}

fn date_text(e: &Event) -> String {
    match &e.date {
        Some(d) => d.to_human(),
        None => e.date_phrase.clone(),
    }
}

/// Applies typed date text to an event: understood dates are stored as dates, anything
/// else is kept as written (and not used for sorting).
fn set_date(ui: &Rc<Ui>, e: &mut Event, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        e.date = None;
        e.date_phrase.clear();
    } else if let Some(d) = FuzzyDate::parse_human(text) {
        e.date = Some(d);
        e.date_phrase.clear();
    } else {
        e.date = None;
        e.date_phrase = text.to_owned();
        ui.toast("Saved the date as text: Bloodline didn't recognise it as a date");
    }
}

fn group(title: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder().title(title).build()
}

fn combo(title: &str, options: &[&str], selected: usize) -> adw::ComboRow {
    adw::ComboRow::builder()
        .title(title)
        .use_markup(false)
        .model(&gtk::StringList::new(options))
        .selected(selected as u32)
        .build()
}

fn partnership_status(p: &Partnership) -> String {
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

fn edit_partnership(ui: &Rc<Ui>, id: Id, f: impl FnOnce(&mut Partnership)) {
    if ui.building.get() {
        return;
    }
    let Some(Some(mut p)) =
        ui.with_tree(|t| t.partnerships.get(&id).filter(|p| !p.meta.deleted).cloned())
    else {
        return;
    };
    f(&mut p);
    ui.edit(true, |e| e.update_partnership(id, p));
}

// ---- Fixed fields ---------------------------------------------------------------------------

type Getter = Box<dyn Fn(&Person) -> String>;
type Setter = Rc<dyn Fn(&Rc<Ui>, &mut Person, String)>;
type Loaded = Rc<RefCell<(Option<Id>, String)>>;

/// A text field of the person, kept across people.
struct Field {
    row: adw::EntryRow,
    get: Getter,
    /// The person and value currently shown, so edits go to the right person and unchanged
    /// text isn't saved.
    loaded: Loaded,
}

impl Field {
    fn new(ui: &Rc<Ui>, title: &str, get: Getter, set: Setter) -> Rc<Self> {
        let row = adw::EntryRow::builder()
            .title(title)
            .show_apply_button(false)
            .build();
        let loaded: Loaded = Rc::default();
        let save = {
            let ui = Rc::downgrade(ui);
            let row = row.clone();
            let loaded = loaded.clone();
            move || {
                let Some(ui) = ui.upgrade() else { return };
                let text = row.text().to_string();
                let (person, before) = loaded.borrow().clone();
                let Some(person) = person else { return };
                if before == text || ui.building.get() {
                    return;
                }
                loaded.borrow_mut().1 = text.clone();
                let set = set.clone();
                let ui2 = ui.clone();
                ui.update_person(person, false, move |p| set(&ui2, p, text.trim().to_owned()));
            }
        };
        let save = Rc::new(save);
        let s = save.clone();
        row.connect_entry_activated(move |_| s());
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(move |_| save());
        row.add_controller(focus);
        Rc::new(Self { row, get, loaded })
    }

    fn show(&self, id: Id, person: &Person) {
        let value = (self.get)(person);
        *self.loaded.borrow_mut() = (Some(id), value.clone());
        if self.row.text() != value {
            self.row.set_text(&value);
        }
    }
}

type Get = fn(&Person) -> &String;
type Set = fn(&mut Person) -> &mut String;

/// A plain text field: `get` and `set` reach the string in the person.
fn text_field(ui: &Rc<Ui>, title: &str, get: Get, set: Set) -> Rc<Field> {
    Field::new(
        ui,
        title,
        Box::new(move |p| get(p).clone()),
        Rc::new(move |_, p, v| *set(p) = v),
    )
}

/// A date field of one of the person's events.
fn date_field(ui: &Rc<Ui>, title: &str, event: fn(&mut Person) -> &mut Event) -> Rc<Field> {
    let f = Field::new(
        ui,
        title,
        Box::new(move |p| {
            let mut p = p.clone();
            date_text(event(&mut p))
        }),
        Rc::new(move |ui, p, v| set_date(ui, event(p), &v)),
    );
    f.row.set_tooltip_text(Some(
        "For example: 14 July 1968, July 1968, about 1920, before 1953",
    ));
    f
}

pub struct Sidebar {
    pub root: gtk::Box,
    avatar: adw::Avatar,
    name: gtk::Label,
    sub: gtk::Label,
    choose_photo: gtk::Button,
    remove_photo: gtk::Button,
    /// (button, needs a free parent slot, needs a parent)
    add_buttons: Vec<(gtk::Button, bool, bool)>,
    fields: Vec<Rc<Field>>,
    gender: adw::ComboRow,
    gender_description: Rc<Field>,
    deceased: adw::SwitchRow,
    death_rows: Vec<gtk::Widget>,
    colour: adw::ComboRow,
    notes: gtk::TextView,
    notes_loaded: Loaded,
    /// Partners, parents and custom fields: rebuilt for each person.
    dynamic: gtk::Box,
    start: adw::ButtonRow,
    me: adw::ButtonRow,
    person: Rc<Cell<Option<Id>>>,
}

impl Sidebar {
    pub fn new(ui: &Rc<Ui>) -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 18);
        root.set_margin_top(18);
        root.set_margin_bottom(24);
        root.set_margin_start(12);
        root.set_margin_end(12);
        let person: Rc<Cell<Option<Id>>> = Rc::default();

        // Header: photo, name, relationship and years.
        let name = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .name("sidebar-name")
            .build();
        name.add_css_class("title-2");
        let sub = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .name("sidebar-sub")
            .build();
        sub.add_css_class("dim-label");
        let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
        text.set_valign(gtk::Align::Center);
        text.append(&name);
        text.append(&sub);
        let avatar = adw::Avatar::new(80, None, true);
        let photo_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let choose_photo = gtk::Button::builder().label("Add Photo…").build();
        choose_photo.add_css_class("flat");
        let (w, p) = (Rc::downgrade(ui), person.clone());
        choose_photo.connect_clicked(move |_| {
            if let (Some(ui), Some(id)) = (w.upgrade(), p.get()) {
                ui.choose_photo(id);
            }
        });
        let remove_photo = gtk::Button::builder().label("Remove").build();
        remove_photo.add_css_class("flat");
        let (w, p) = (Rc::downgrade(ui), person.clone());
        remove_photo.connect_clicked(move |_| {
            if let (Some(ui), Some(id)) = (w.upgrade(), p.get()) {
                ui.edit(true, |e| e.remove_photo(id));
            }
        });
        photo_buttons.append(&choose_photo);
        photo_buttons.append(&remove_photo);
        text.append(&photo_buttons);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        header.append(&avatar);
        header.append(&text);
        root.append(&header);

        // Add relatives.
        let grid = gtk::FlowBox::builder()
            .column_spacing(6)
            .row_spacing(6)
            .homogeneous(true)
            .min_children_per_line(2)
            .max_children_per_line(4)
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let buttons: [(&str, Relative, Option<Gender>, bool, bool); 8] = [
            (
                "Mother",
                Relative::Parent,
                Some(Gender::Female),
                true,
                false,
            ),
            ("Father", Relative::Parent, Some(Gender::Male), true, false),
            (
                "Partner",
                Relative::Partner { current: true },
                None,
                false,
                false,
            ),
            (
                "Ex-partner",
                Relative::Partner { current: false },
                None,
                false,
                false,
            ),
            (
                "Daughter",
                Relative::Child { with: None },
                Some(Gender::Female),
                false,
                false,
            ),
            (
                "Son",
                Relative::Child { with: None },
                Some(Gender::Male),
                false,
                false,
            ),
            (
                "Sister",
                Relative::Sibling,
                Some(Gender::Female),
                false,
                true,
            ),
            (
                "Brother",
                Relative::Sibling,
                Some(Gender::Male),
                false,
                true,
            ),
        ];
        let mut add_buttons = Vec::new();
        for (label, relative, gender, needs_slot, needs_parent) in buttons {
            let b = gtk::Button::builder()
                .child(&gtk::Label::new(Some(label)))
                .tooltip_text(format!("Add {}", label.to_lowercase()))
                .build();
            let w = Rc::downgrade(ui);
            b.connect_clicked(move |_| {
                if let Some(ui) = w.upgrade() {
                    ui.add_relative(relative, gender);
                }
            });
            grid.append(&b);
            add_buttons.push((b, needs_slot, needs_parent));
        }
        // People already in the tree (a second marriage between cousins, a parent added twice).
        for (label, tip, needs_slot) in [
            (
                "Existing partner…",
                "Make someone already in the tree a partner",
                false,
            ),
            (
                "Existing parent…",
                "Make someone already in the tree a parent",
                true,
            ),
        ] {
            let b = gtk::Button::builder()
                .child(&gtk::Label::new(Some(label)))
                .tooltip_text(tip)
                .build();
            let (w, p) = (Rc::downgrade(ui), person.clone());
            b.connect_clicked(move |_| {
                if let (Some(ui), Some(id)) = (w.upgrade(), p.get()) {
                    if needs_slot {
                        choose_existing_parent(&ui, id);
                    } else {
                        choose_existing_partner(&ui, id);
                    }
                }
            });
            grid.append(&b);
            add_buttons.push((b, needs_slot, false));
        }
        let add_label = gtk::Label::builder().label("Add").xalign(0.0).build();
        add_label.add_css_class("heading");
        root.append(&add_label);
        root.append(&grid);

        let mut fields = Vec::new();
        // Name.
        let names = group("Name");
        let name_fields: [(&str, Get, Set); 7] = [
            ("Given names", |p| &p.name.given, |p| &mut p.name.given),
            ("Surname", |p| &p.name.surname, |p| &mut p.name.surname),
            (
                "Surname at birth",
                |p| &p.name.birth_surname,
                |p| &mut p.name.birth_surname,
            ),
            (
                "Given names at birth",
                |p| &p.name.birth_given,
                |p| &mut p.name.birth_given,
            ),
            ("Nickname", |p| &p.name.nickname, |p| &mut p.name.nickname),
            ("Title", |p| &p.name.title, |p| &mut p.name.title),
            ("Suffix", |p| &p.name.suffix, |p| &mut p.name.suffix),
        ];
        for (title, get, set) in name_fields {
            let f = text_field(ui, title, get, set);
            names.add(&f.row);
            fields.push(f);
        }
        fields[0].row.set_widget_name("first-field");
        root.append(&names);

        // Life.
        let life = group("Life");
        let gender = combo("Gender", &["Unknown", "Female", "Male", "Other"], 0);
        let (w, p) = (Rc::downgrade(ui), person.clone());
        gender.connect_selected_notify(move |c| {
            if let (Some(ui), Some(id)) = (w.upgrade(), p.get()) {
                let g = GENDERS[c.selected() as usize];
                ui.update_person(id, true, move |p| p.gender = g);
            }
        });
        life.add(&gender);
        let gender_description = text_field(
            ui,
            "Gender description",
            |p| &p.gender_description,
            |p| &mut p.gender_description,
        );
        life.add(&gender_description.row);
        for f in [
            date_field(ui, "Birth date", |p| &mut p.birth),
            text_field(
                ui,
                "Birth place",
                |p| &p.birth.place,
                |p| &mut p.birth.place,
            ),
        ] {
            life.add(&f.row);
            fields.push(f);
        }
        let deceased = adw::SwitchRow::builder().title("Deceased").build();
        let (w, p) = (Rc::downgrade(ui), person.clone());
        deceased.connect_active_notify(move |r| {
            if let (Some(ui), Some(id)) = (w.upgrade(), p.get()) {
                let on = r.is_active();
                ui.update_person(id, true, move |p| p.deceased = on);
            }
        });
        life.add(&deceased);
        let mut death_rows = Vec::new();
        for f in [
            date_field(ui, "Death date", |p| &mut p.death),
            text_field(
                ui,
                "Death place",
                |p| &p.death.place,
                |p| &mut p.death.place,
            ),
            text_field(
                ui,
                "Cause of death",
                |p| &p.death_cause,
                |p| &mut p.death_cause,
            ),
            date_field(ui, "Burial date", |p| &mut p.burial),
            text_field(
                ui,
                "Burial place",
                |p| &p.burial.place,
                |p| &mut p.burial.place,
            ),
        ] {
            life.add(&f.row);
            death_rows.push(f.row.clone().upcast());
            fields.push(f);
        }
        root.append(&life);

        // Partners, parents and custom fields go here, per person.
        let dynamic = gtk::Box::new(gtk::Orientation::Vertical, 18);
        root.append(&dynamic);

        // Contact.
        let contact = group("Contact");
        let contact_fields: [(&str, Get, Set); 5] = [
            ("Email", |p| &p.contact.email, |p| &mut p.contact.email),
            (
                "Mobile phone",
                |p| &p.contact.mobile_phone,
                |p| &mut p.contact.mobile_phone,
            ),
            (
                "Home phone",
                |p| &p.contact.home_phone,
                |p| &mut p.contact.home_phone,
            ),
            (
                "Work phone",
                |p| &p.contact.work_phone,
                |p| &mut p.contact.work_phone,
            ),
            (
                "Website",
                |p| &p.contact.website,
                |p| &mut p.contact.website,
            ),
        ];
        for (title, get, set) in contact_fields {
            let f = text_field(ui, title, get, set);
            contact.add(&f.row);
            fields.push(f);
        }
        let address = Field::new(
            ui,
            "Address",
            Box::new(|p| p.contact.address.replace('\n', ", ")),
            Rc::new(|_, p, v| p.contact.address = v),
        );
        contact.add(&address.row);
        fields.push(address);
        root.append(&contact);

        // Biography.
        let bio = group("Biography");
        let bio_fields: [(&str, Get, Set); 4] = [
            (
                "Profession",
                |p| &p.bio.profession,
                |p| &mut p.bio.profession,
            ),
            ("Company", |p| &p.bio.company, |p| &mut p.bio.company),
            ("Interests", |p| &p.bio.interests, |p| &mut p.bio.interests),
            (
                "Activities",
                |p| &p.bio.activities,
                |p| &mut p.bio.activities,
            ),
        ];
        for (title, get, set) in bio_fields {
            let f = text_field(ui, title, get, set);
            bio.add(&f.row);
            fields.push(f);
        }
        root.append(&bio);

        let notes_group = group("Notes");
        let notes = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(10)
            .bottom_margin(10)
            .left_margin(10)
            .right_margin(10)
            .height_request(100)
            .build();
        notes.update_property(&[gtk::accessible::Property::Label("Notes")]);
        let frame = gtk::Frame::builder().child(&notes).build();
        frame.add_css_class("card");
        let notes_loaded: Loaded = Rc::default();
        let focus = gtk::EventControllerFocus::new();
        let (w, loaded) = (Rc::downgrade(ui), notes_loaded.clone());
        focus.connect_leave(move |c| {
            let Some(ui) = w.upgrade() else { return };
            let Some(view) = c.widget().and_downcast::<gtk::TextView>() else {
                return;
            };
            let buf = view.buffer();
            let text = buf
                .text(&buf.start_iter(), &buf.end_iter(), false)
                .to_string();
            let (person, before) = loaded.borrow().clone();
            if let Some(id) = person
                && before != text
                && !ui.building.get()
            {
                loaded.borrow_mut().1 = text.clone();
                ui.update_person(id, false, move |p| p.bio.notes = text);
            }
        });
        notes.add_controller(focus);
        notes_group.add(&frame);
        root.append(&notes_group);

        // More actions.
        let more = group("");
        let mut colour_names = vec!["None".to_owned()];
        colour_names.extend(
            NAMED_COLOURS
                .iter()
                .map(|(n, _)| crate::window::capitalise(n)),
        );
        colour_names.push("Other".to_owned());
        let colour_names: Vec<&str> = colour_names.iter().map(String::as_str).collect();
        let colour = combo("Colour label", &colour_names, 0);
        let (w, p) = (Rc::downgrade(ui), person.clone());
        colour.connect_selected_notify(move |c| {
            let (Some(ui), Some(id)) = (w.upgrade(), p.get()) else {
                return;
            };
            // "Other" stands for a colour set elsewhere (a `#rrggbb` value): keep it.
            let i = c.selected() as usize;
            if i <= NAMED_COLOURS.len() {
                let value = i
                    .checked_sub(1)
                    .map_or(String::new(), |i| NAMED_COLOURS[i].0.to_owned());
                ui.update_person(id, true, move |p| p.colour = value);
            }
        });
        more.add(&colour);
        let start = adw::ButtonRow::new();
        let (w, p) = (Rc::downgrade(ui), person.clone());
        start.connect_activated(move |_| {
            if let (Some(ui), Some(id)) = (w.upgrade(), p.get()) {
                let Some(mut s) = ui.with_tree(|t| t.settings.clone()) else {
                    return;
                };
                s.default_focus = Some(id);
                ui.edit(true, |e| e.update_settings(s));
            }
        });
        more.add(&start);
        let me = adw::ButtonRow::new();
        let (w, p) = (Rc::downgrade(ui), person.clone());
        me.connect_activated(move |_| {
            if let (Some(ui), Some(id)) = (w.upgrade(), p.get()) {
                let Some(mut s) = ui.with_tree(|t| t.settings.clone()) else {
                    return;
                };
                s.me = Some(id);
                ui.edit(true, |e| e.update_settings(s));
            }
        });
        more.add(&me);
        let delete = adw::ButtonRow::builder().title("Delete Person…").build();
        delete.add_css_class("destructive-action");
        let (w, p) = (Rc::downgrade(ui), person.clone());
        delete.connect_activated(move |_| {
            let (Some(ui), Some(id)) = (w.upgrade(), p.get()) else {
                return;
            };
            let display = ui
                .with_tree(|t| t.person(id).map(Person::display_name))
                .flatten()
                .unwrap_or_default();
            let dialog = adw::AlertDialog::new(
                Some(&format!("Delete {display}?")),
                Some("Their partnerships and parent links are removed too. You can undo this."),
            );
            dialog.add_responses(&[("cancel", "_Cancel"), ("delete", "_Delete")]);
            dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
            dialog.set_close_response("cancel");
            let w = Rc::downgrade(&ui);
            dialog.choose(Some(&ui.window), gtk::gio::Cancellable::NONE, move |r| {
                if r == "delete"
                    && let Some(ui) = w.upgrade()
                {
                    ui.edit(true, |e| e.delete_person(id));
                }
            });
        });
        more.add(&delete);
        root.append(&more);

        Rc::new(Self {
            root,
            avatar,
            name,
            sub,
            choose_photo,
            remove_photo,
            add_buttons,
            fields,
            gender,
            gender_description,
            deceased,
            death_rows,
            colour,
            notes,
            notes_loaded,
            dynamic,
            start,
            me,
            person,
        })
    }

    /// Shows a person. The caller sets `ui.building` so programmatic changes aren't saved.
    pub fn show(&self, ui: &Rc<Ui>, tree: &Tree, id: Id) {
        let Some(person) = tree.person(id) else {
            return;
        };
        self.person.set(Some(id));

        let (name, sub) = header_text(tree, id);
        self.name.set_label(&name);
        self.sub.set_label(&sub);
        self.avatar.set_text(Some(&person.display_name()));
        let texture = person.photo.and_then(|mid| {
            ui.with_document(|d| {
                let m = d.tree.media.get(&mid)?;
                let bytes = d.media.get(&m.file)?;
                gtk::gdk::Texture::from_bytes(&glib::Bytes::from(bytes)).ok()
            })
            .flatten()
        });
        self.avatar.set_custom_image(texture.as_ref());
        self.choose_photo.set_label(if texture.is_some() {
            "Change Photo…"
        } else {
            "Add Photo…"
        });
        self.remove_photo.set_visible(texture.is_some());

        let parents = tree
            .parent_sets_of(id)
            .iter()
            .find(|(_, s)| s.rank == 1)
            .map_or(0, |(_, s)| s.parents.len());
        for (b, needs_slot, needs_parent) in &self.add_buttons {
            b.set_sensitive((!needs_slot || parents < 2) && (!needs_parent || parents > 0));
        }

        for f in &self.fields {
            f.show(id, person);
        }
        self.gender.set_selected(
            GENDERS
                .iter()
                .position(|g| *g == person.gender)
                .unwrap_or(0) as u32,
        );
        self.gender_description.show(id, person);
        self.gender_description
            .row
            .set_visible(person.gender == Some(Gender::Other));
        self.deceased.set_active(person.is_deceased());
        for r in &self.death_rows {
            r.set_visible(person.is_deceased());
        }
        let label = person.colour.trim();
        self.colour.set_selected(if label.is_empty() {
            0
        } else {
            NAMED_COLOURS
                .iter()
                .position(|(n, _)| n.eq_ignore_ascii_case(label))
                .map_or(NAMED_COLOURS.len() + 1, |i| i + 1) as u32
        });
        self.colour
            .set_subtitle(if tree.settings.colour_by == ColourBy::Colour {
                ""
            } else {
                "Shown when boxes are coloured by label"
            });
        *self.notes_loaded.borrow_mut() = (Some(id), person.bio.notes.clone());
        self.notes.buffer().set_text(&person.bio.notes);

        let is_start = tree.settings.default_focus == Some(id);
        self.start.set_title(if is_start {
            "Starting Person"
        } else {
            "Set as Starting Person"
        });
        self.start.set_sensitive(!is_start);
        let is_me = tree.settings.me == Some(id);
        self.me
            .set_title(if is_me { "This Is You" } else { "This Is Me" });
        self.me.set_sensitive(!is_me);

        while let Some(child) = self.dynamic.first_child() {
            self.dynamic.remove(&child);
        }
        self.partners(ui, tree, id);
        self.parents(ui, tree, id);
        self.custom_fields(ui, tree, id, person);
        self.files(ui, tree, id);
    }

    fn partners(&self, ui: &Rc<Ui>, tree: &Tree, id: Id) {
        let partnerships = tree.partnerships_of(id);
        if partnerships.is_empty() {
            return;
        }
        let g = group("Partners");
        for (pid, p) in partnerships {
            let Some(other) = p.other(id) else { continue };
            let other_name = tree
                .person(other)
                .map(Person::display_name)
                .unwrap_or_default();
            let row = adw::ExpanderRow::builder()
                .title(other_name.as_str())
                .use_markup(false)
                .subtitle(partnership_status(p))
                .build();
            let selected = PARTNERSHIP_KINDS
                .iter()
                .position(|(_, k)| *k == p.kind)
                .unwrap_or(0);
            let names: Vec<&str> = PARTNERSHIP_KINDS.iter().map(|(n, _)| *n).collect();
            let kind = combo("Relationship", &names, selected);
            let w = Rc::downgrade(ui);
            kind.connect_selected_notify(move |c| {
                if let Some(ui) = w.upgrade() {
                    let k = PARTNERSHIP_KINDS[c.selected() as usize].1;
                    edit_partnership(&ui, pid, move |p| p.kind = k);
                }
            });
            row.add_row(&kind);
            let current = adw::SwitchRow::builder()
                .title("Current partner")
                .active(p.current)
                .build();
            let w = Rc::downgrade(ui);
            current.connect_active_notify(move |r| {
                if let Some(ui) = w.upgrade() {
                    let on = r.is_active();
                    edit_partnership(&ui, pid, move |p| p.current = on);
                }
            });
            row.add_row(&current);
            type Pick = fn(&mut Partnership) -> &mut Event;
            let dates: [(&str, Pick); 4] = [
                ("Start date", |p| &mut p.events.start),
                ("Marriage date", |p| &mut p.events.marriage),
                ("Divorce date", |p| &mut p.events.divorce),
                ("End date", |p| &mut p.events.end),
            ];
            for (title, pick) in dates {
                let mut copy = p.clone();
                let r = entry(ui, title, &date_text(pick(&mut copy)), move |ui, text| {
                    let ui2 = ui.clone();
                    edit_partnership(ui, pid, move |p| set_date(&ui2, pick(p), &text));
                });
                row.add_row(&r);
            }
            let place = entry(
                ui,
                "Marriage place",
                &p.events.marriage.place,
                move |ui, text| {
                    edit_partnership(ui, pid, move |p| {
                        p.events.marriage.place = text.trim().to_owned()
                    });
                },
            );
            row.add_row(&place);
            let show = adw::ButtonRow::builder()
                .title(format!("Show {other_name}"))
                .build();
            let w = Rc::downgrade(ui);
            show.connect_activated(move |_| {
                if let Some(ui) = w.upgrade() {
                    ui.set_focus(other, false);
                }
            });
            row.add_row(&show);
            let remove = adw::ButtonRow::builder()
                .title("Remove Partnership")
                .build();
            remove.add_css_class("destructive-action");
            let w = Rc::downgrade(ui);
            remove.connect_activated(move |_| {
                if let Some(ui) = w.upgrade() {
                    ui.edit(true, |e| e.delete_partnership(pid));
                }
            });
            row.add_row(&remove);
            g.add(&row);
        }
        self.dynamic.append(&g);
    }

    fn parents(&self, ui: &Rc<Ui>, tree: &Tree, id: Id) {
        let sets = tree.parent_sets_of(id);
        let several = sets.len() > 1;
        for (_, s) in sets {
            let g = group(match (s.rank, several) {
                (1, false) => "Parents",
                (1, true) => "First Parents",
                (2, _) => "Second Parents",
                _ => "Third Parents",
            });
            let kind = s.kind();
            for parent in &s.parents {
                let Some(pp) = tree.person(*parent) else {
                    continue;
                };
                let role = match (kind, pp.gender) {
                    (ParentKind::Owner, _) => "Owner",
                    (ParentKind::Godparent, Some(Gender::Female)) => "Godmother",
                    (ParentKind::Godparent, Some(Gender::Male)) => "Godfather",
                    (ParentKind::Godparent, _) => "Godparent",
                    (ParentKind::Guardian, _) => "Guardian",
                    (_, Some(Gender::Female)) => "Mother",
                    (_, Some(Gender::Male)) => "Father",
                    _ => "Parent",
                };
                let row = adw::ActionRow::builder()
                    .title(pp.display_name())
                    .use_markup(false)
                    .subtitle(role)
                    .activatable(true)
                    .build();
                row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                let w = Rc::downgrade(ui);
                let target = *parent;
                row.connect_activated(move |_| {
                    if let Some(ui) = w.upgrade() {
                        ui.set_focus(target, false);
                    }
                });
                g.add(&row);
            }
            let selected = PARENT_KINDS
                .iter()
                .position(|(_, k)| *k == kind)
                .unwrap_or(0);
            let labels: Vec<&str> = PARENT_KINDS.iter().map(|(n, _)| *n).collect();
            if s.rank == 1 {
                birth_order_row(ui, tree, id, &g);
            }
            let row = combo("Type", &labels, selected);
            let (rank, parents, description) =
                (s.rank, s.parents.clone(), s.kind_description.clone());
            let w = Rc::downgrade(ui);
            row.connect_selected_notify(move |c| {
                if let Some(ui) = w.upgrade() {
                    let kind = PARENT_KINDS[c.selected() as usize].1;
                    let (parents, description) = (parents.clone(), description.clone());
                    ui.edit(true, |e| {
                        e.set_parents(id, rank, parents, kind, description)
                    });
                }
            });
            g.add(&row);
            self.dynamic.append(&g);
        }
    }

    fn custom_fields(&self, ui: &Rc<Ui>, tree: &Tree, id: Id, person: &Person) {
        let fields: Vec<_> = tree
            .fields
            .iter()
            .filter(|(_, f)| !f.meta.deleted)
            .collect();
        if fields.is_empty() {
            return;
        }
        let g = group("Other Details");
        let edit = gtk::Button::builder()
            .label("Edit Fields…")
            .valign(gtk::Align::Center)
            .build();
        edit.add_css_class("flat");
        let w = Rc::downgrade(ui);
        edit.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                crate::dialogs::manage_fields(&ui);
            }
        });
        g.set_header_suffix(Some(&edit));
        for (field_id, field) in fields {
            let value = person.custom.get(field_id).cloned().unwrap_or_default();
            let fid = *field_id;
            let row = entry(ui, &field.label, &value, move |ui, v| {
                let v = v.trim().to_owned();
                ui.update_person(id, false, move |p| {
                    if v.is_empty() {
                        p.custom.remove(&fid);
                    } else {
                        p.custom.insert(fid, v);
                    }
                });
            });
            g.add(&row);
        }
        self.dynamic.append(&g);
    }
}

impl Sidebar {
    /// Files attached to the person (certificates, letters, scans), with open and remove.
    fn files(&self, ui: &Rc<Ui>, tree: &Tree, id: Id) {
        let photo = tree.person(id).and_then(|p| p.photo);
        let mut files: Vec<(Id, String, String, usize)> = tree
            .media
            .iter()
            .filter(|(mid, m)| !m.meta.deleted && m.people.contains(&id) && Some(**mid) != photo)
            .map(|(mid, m)| {
                let size = ui
                    .with_document(|d| d.media.get(&m.file).map_or(0, Vec::len))
                    .unwrap_or(0);
                (*mid, m.name.clone(), m.mime.clone(), size)
            })
            .collect();
        files.sort_by(|a, b| a.1.cmp(&b.1));
        let g = group("Files");
        let attach = gtk::Button::builder()
            .label("Attach…")
            .valign(gtk::Align::Center)
            .tooltip_text("Attach a document, scan or picture")
            .build();
        attach.add_css_class("flat");
        let w = Rc::downgrade(ui);
        attach.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.attach_file(id);
            }
        });
        g.set_header_suffix(Some(&attach));
        if files.is_empty() {
            g.set_description(Some("Certificates, letters and other documents"));
        }
        for (mid, name, mime, size) in files {
            let kind = gtk::gio::content_type_get_description(&mime);
            let row = adw::ActionRow::builder()
                .title(name.as_str())
                .subtitle(format!("{kind} · {}", glib::format_size(size as u64)))
                .use_markup(false)
                .activatable(true)
                .build();
            let w = Rc::downgrade(ui);
            row.connect_activated(move |_| {
                if let Some(ui) = w.upgrade() {
                    ui.open_file(mid);
                }
            });
            let remove = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text(format!("Remove {name}"))
                .valign(gtk::Align::Center)
                .build();
            remove.add_css_class("flat");
            let w = Rc::downgrade(ui);
            remove.connect_clicked(move |_| {
                if let Some(ui) = w.upgrade() {
                    ui.edit(true, |e| e.detach_file(mid, id));
                }
            });
            row.add_suffix(&remove);
            g.add(&row);
        }
        self.dynamic.append(&g);
    }
}

/// "Birth order: 2nd of 4", with buttons to move earlier or later among undated siblings.
fn birth_order_row(ui: &Rc<Ui>, tree: &Tree, id: Id, g: &adw::PreferencesGroup) {
    let order = tree.siblings_in_order(id);
    if order.len() < 2 {
        return;
    }
    let at = order.iter().position(|p| *p == id).unwrap_or(0);
    let dated = |p: Id| {
        tree.person(p)
            .and_then(|p| p.birth.date)
            .and_then(|d| d.sort_key())
            .is_some()
    };
    let ordinal = match at + 1 {
        n @ (11..=13) => format!("{n}th"),
        n if n % 10 == 1 => format!("{n}st"),
        n if n % 10 == 2 => format!("{n}nd"),
        n if n % 10 == 3 => format!("{n}rd"),
        n => format!("{n}th"),
    };
    let row = adw::ActionRow::builder()
        .title("Birth order")
        .subtitle(format!("{ordinal} of {}", order.len()))
        .build();
    for (icon, tip, earlier, neighbour) in [
        ("go-up-symbolic", "Born earlier", true, at.checked_sub(1)),
        (
            "go-down-symbolic",
            "Born later",
            false,
            Some(at + 1).filter(|i| *i < order.len()),
        ),
    ] {
        let movable = neighbour.is_some_and(|n| !dated(order[n])) && !dated(id);
        let b = gtk::Button::builder()
            .icon_name(icon)
            .tooltip_text(if movable {
                tip
            } else {
                "Birth dates decide the order"
            })
            .valign(gtk::Align::Center)
            .sensitive(movable)
            .build();
        b.add_css_class("flat");
        let w = Rc::downgrade(ui);
        b.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.edit(true, |e| e.move_in_birth_order(id, earlier));
            }
        });
        row.add_suffix(&b);
    }
    g.add(&row);
}

fn choose_existing_partner(ui: &Rc<Ui>, id: Id) {
    let exclude: Vec<Id> = ui
        .with_tree(|t| {
            std::iter::once(id)
                .chain(
                    t.partnerships_of(id)
                        .into_iter()
                        .filter_map(|(_, p)| p.other(id)),
                )
                .collect()
        })
        .unwrap_or_default();
    crate::dialogs::pick_person(ui, "Choose a Partner", exclude, move |ui, other| {
        ui.edit(true, |e| e.link_partners(id, other, true));
    });
}

fn choose_existing_parent(ui: &Rc<Ui>, id: Id) {
    let primary = ui
        .with_tree(|t| {
            t.parent_sets_of(id)
                .into_iter()
                .find(|(_, s)| s.rank == 1)
                .map(|(_, s)| (s.parents.clone(), s.kind(), s.kind_description.clone()))
        })
        .flatten();
    let mut exclude = vec![id];
    exclude.extend(primary.iter().flat_map(|(p, _, _)| p.clone()));
    crate::dialogs::pick_person(ui, "Choose a Parent", exclude, move |ui, parent| {
        let (mut parents, kind, description) =
            primary
                .clone()
                .unwrap_or((Vec::new(), ParentKind::Biological, String::new()));
        parents.push(parent);
        ui.edit(true, |e| e.set_parents(id, 1, parents, kind, description));
    });
}
