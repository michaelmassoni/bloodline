//! The sidebar: details of the focused person, edited in place. Every change goes through the
//! core editor (one undo step per field), so the tree, labels and undo stay consistent.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use bloodline_core::FuzzyDate;
use bloodline_core::edit::Relative;
use bloodline_core::layout;
use bloodline_core::model::{
    Event, Gender, Id, ParentKind, Partnership, PartnershipKind, Person, Tree,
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

/// Updates the name and subtitle at the top after an edit, without rebuilding the form.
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

/// A text row that saves when Enter is pressed or focus leaves it.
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
                // Rebuilding: save once the new form is in place.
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
    let s = save.clone();
    focus.connect_leave(move |_| s());
    row.add_controller(focus);
    row
}

/// A text row for one of the focused person's fields.
fn person_entry(
    ui: &Rc<Ui>,
    id: Id,
    title: &str,
    value: &str,
    set: impl Fn(&mut Person, String) + 'static,
) -> adw::EntryRow {
    let set = Rc::new(set);
    entry(ui, title, value, move |ui, text| {
        let set = set.clone();
        ui.update_person(id, false, move |p| set(p, text.trim().to_owned()));
    })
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

fn date_entry(
    ui: &Rc<Ui>,
    id: Id,
    title: &str,
    event: &Event,
    get: impl Fn(&mut Person) -> &mut Event + 'static,
) -> adw::EntryRow {
    let get = Rc::new(get);
    let row = entry(ui, title, &date_text(event), move |ui, text| {
        let get = get.clone();
        let ui2 = ui.clone();
        ui.update_person(id, false, move |p| set_date(&ui2, get(p), &text));
    });
    row.set_tooltip_text(Some(
        "For example: 14 July 1968, July 1968, about 1920, before 1953",
    ));
    row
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

pub fn build(ui: &Rc<Ui>, tree: &Tree, id: Id) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 18);
    root.set_margin_top(18);
    root.set_margin_bottom(24);
    root.set_margin_start(12);
    root.set_margin_end(12);
    let Some(person) = tree.person(id).cloned() else {
        return root.upcast();
    };

    // Header.
    let (name, sub) = header_text(tree, id);
    let name_label = gtk::Label::builder()
        .label(name)
        .wrap(true)
        .xalign(0.0)
        .name("sidebar-name")
        .build();
    name_label.add_css_class("title-2");
    let sub_label = gtk::Label::builder()
        .label(sub)
        .wrap(true)
        .xalign(0.0)
        .name("sidebar-sub")
        .build();
    sub_label.add_css_class("dim-label");
    let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
    text.set_valign(gtk::Align::Center);
    text.append(&name_label);
    text.append(&sub_label);

    // Photo: the portrait (or initials), with buttons to change or remove it.
    let avatar = adw::Avatar::new(80, Some(&person.display_name()), true);
    let texture = person.photo.and_then(|mid| {
        ui.with_document(|d| {
            let m = d.tree.media.get(&mid)?;
            let bytes = d.media.get(&m.file)?;
            gtk::gdk::Texture::from_bytes(&glib::Bytes::from(bytes)).ok()
        })
        .flatten()
    });
    let has_photo = texture.is_some();
    avatar.set_custom_image(texture.as_ref());
    let photo_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let choose = gtk::Button::builder()
        .label(if has_photo {
            "Change Photo…"
        } else {
            "Add Photo…"
        })
        .build();
    choose.add_css_class("flat");
    let w = Rc::downgrade(ui);
    choose.connect_clicked(move |_| {
        if let Some(ui) = w.upgrade() {
            ui.choose_photo(id);
        }
    });
    photo_buttons.append(&choose);
    if has_photo {
        let remove = gtk::Button::builder().label("Remove").build();
        remove.add_css_class("flat");
        let w = Rc::downgrade(ui);
        remove.connect_clicked(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.edit(true, |e| e.remove_photo(id));
            }
        });
        photo_buttons.append(&remove);
    }
    text.append(&photo_buttons);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    header.append(&avatar);
    header.append(&text);
    root.append(&header);

    // Add relatives.
    let parent_count = tree
        .parent_sets_of(id)
        .iter()
        .find(|(_, s)| s.rank == 1)
        .map_or(0, |(_, s)| s.parents.len());
    let grid = gtk::FlowBox::builder()
        .column_spacing(6)
        .row_spacing(6)
        .homogeneous(true)
        .min_children_per_line(2)
        .max_children_per_line(4)
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let buttons: [(&str, Relative, Option<Gender>, bool, &str); 8] = [
        (
            "Mother",
            Relative::Parent,
            Some(Gender::Female),
            parent_count < 2,
            "This person already has two parents",
        ),
        (
            "Father",
            Relative::Parent,
            Some(Gender::Male),
            parent_count < 2,
            "This person already has two parents",
        ),
        (
            "Partner",
            Relative::Partner { current: true },
            None,
            true,
            "",
        ),
        (
            "Ex-partner",
            Relative::Partner { current: false },
            None,
            true,
            "",
        ),
        (
            "Daughter",
            Relative::Child { with: None },
            Some(Gender::Female),
            true,
            "",
        ),
        (
            "Son",
            Relative::Child { with: None },
            Some(Gender::Male),
            true,
            "",
        ),
        (
            "Sister",
            Relative::Sibling,
            Some(Gender::Female),
            parent_count > 0,
            "Add a parent first",
        ),
        (
            "Brother",
            Relative::Sibling,
            Some(Gender::Male),
            parent_count > 0,
            "Add a parent first",
        ),
    ];
    for (label, relative, gender, enabled, why) in buttons {
        let text = gtk::Label::builder().label(label).build();
        let b = gtk::Button::builder()
            .child(&text)
            .sensitive(enabled)
            .tooltip_text(if enabled {
                format!("Add {}", label.to_lowercase())
            } else {
                why.to_owned()
            })
            .build();
        let ui = Rc::downgrade(ui);
        b.connect_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.add_relative(relative, gender);
            }
        });
        grid.append(&b);
    }
    let add_label = gtk::Label::builder().label("Add").xalign(0.0).build();
    add_label.add_css_class("heading");
    root.append(&add_label);
    root.append(&grid);

    // Name.
    let names = group("Name");
    let n = &person.name;
    let given = person_entry(ui, id, "Given names", &n.given, |p, v| p.name.given = v);
    given.set_widget_name("first-field");
    names.add(&given);
    names.add(&person_entry(ui, id, "Surname", &n.surname, |p, v| {
        p.name.surname = v
    }));
    names.add(&person_entry(
        ui,
        id,
        "Surname at birth",
        &n.birth_surname,
        |p, v| p.name.birth_surname = v,
    ));
    names.add(&person_entry(
        ui,
        id,
        "Given names at birth",
        &n.birth_given,
        |p, v| p.name.birth_given = v,
    ));
    names.add(&person_entry(ui, id, "Nickname", &n.nickname, |p, v| {
        p.name.nickname = v
    }));
    names.add(&person_entry(ui, id, "Title", &n.title, |p, v| {
        p.name.title = v
    }));
    names.add(&person_entry(ui, id, "Suffix", &n.suffix, |p, v| {
        p.name.suffix = v
    }));
    root.append(&names);

    // Life.
    let life = group("Life");
    let gender_index = match person.gender {
        None => 0,
        Some(Gender::Female) => 1,
        Some(Gender::Male) => 2,
        Some(Gender::Other) => 3,
    };
    let gender = combo(
        "Gender",
        &["Unknown", "Female", "Male", "Other"],
        gender_index,
    );
    let w = Rc::downgrade(ui);
    gender.connect_selected_notify(move |c| {
        if let Some(ui) = w.upgrade() {
            let g = [
                None,
                Some(Gender::Female),
                Some(Gender::Male),
                Some(Gender::Other),
            ][c.selected() as usize];
            ui.update_person(id, true, move |p| p.gender = g);
        }
    });
    life.add(&gender);
    if person.gender == Some(Gender::Other) {
        life.add(&person_entry(
            ui,
            id,
            "Gender description",
            &person.gender_description,
            |p, v| p.gender_description = v,
        ));
    }
    life.add(&date_entry(ui, id, "Birth date", &person.birth, |p| {
        &mut p.birth
    }));
    life.add(&person_entry(
        ui,
        id,
        "Birth place",
        &person.birth.place,
        |p, v| p.birth.place = v,
    ));
    let deceased = adw::SwitchRow::builder()
        .title("Deceased")
        .active(person.is_deceased())
        .build();
    let w = Rc::downgrade(ui);
    deceased.connect_active_notify(move |r| {
        if let Some(ui) = w.upgrade() {
            let on = r.is_active();
            ui.update_person(id, true, move |p| p.deceased = on);
        }
    });
    life.add(&deceased);
    if person.is_deceased() {
        life.add(&date_entry(ui, id, "Death date", &person.death, |p| {
            &mut p.death
        }));
        life.add(&person_entry(
            ui,
            id,
            "Death place",
            &person.death.place,
            |p, v| p.death.place = v,
        ));
        life.add(&person_entry(
            ui,
            id,
            "Cause of death",
            &person.death_cause,
            |p, v| p.death_cause = v,
        ));
        life.add(&date_entry(ui, id, "Burial date", &person.burial, |p| {
            &mut p.burial
        }));
        life.add(&person_entry(
            ui,
            id,
            "Burial place",
            &person.burial.place,
            |p, v| p.burial.place = v,
        ));
    }
    root.append(&life);

    // Partners.
    let partnerships = tree.partnerships_of(id);
    if !partnerships.is_empty() {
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
            for (title, pick) in [
                (
                    "Start date",
                    (|p: &mut Partnership| &mut p.events.start)
                        as fn(&mut Partnership) -> &mut Event,
                ),
                ("Marriage date", |p| &mut p.events.marriage),
                ("Divorce date", |p| &mut p.events.divorce),
                ("End date", |p| &mut p.events.end),
            ] {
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
        root.append(&g);
    }

    // Parents: one group per parent set, one row per parent (click to go to them), then the
    // kind of link.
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
        let row = combo("Type", &labels, selected);
        let (rank, parents, description) = (s.rank, s.parents.clone(), s.kind_description.clone());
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
        root.append(&g);
    }

    // Contact.
    let contact = group("Contact");
    let c = &person.contact;
    contact.add(&person_entry(ui, id, "Email", &c.email, |p, v| {
        p.contact.email = v
    }));
    contact.add(&person_entry(
        ui,
        id,
        "Mobile phone",
        &c.mobile_phone,
        |p, v| p.contact.mobile_phone = v,
    ));
    contact.add(&person_entry(
        ui,
        id,
        "Home phone",
        &c.home_phone,
        |p, v| p.contact.home_phone = v,
    ));
    contact.add(&person_entry(
        ui,
        id,
        "Work phone",
        &c.work_phone,
        |p, v| p.contact.work_phone = v,
    ));
    contact.add(&person_entry(
        ui,
        id,
        "Address",
        &c.address.replace('\n', ", "),
        |p, v| p.contact.address = v,
    ));
    contact.add(&person_entry(ui, id, "Website", &c.website, |p, v| {
        p.contact.website = v
    }));
    root.append(&contact);

    // Biography.
    let bio = group("Biography");
    let b = &person.bio;
    bio.add(&person_entry(
        ui,
        id,
        "Profession",
        &b.profession,
        |p, v| p.bio.profession = v,
    ));
    bio.add(&person_entry(ui, id, "Company", &b.company, |p, v| {
        p.bio.company = v
    }));
    bio.add(&person_entry(ui, id, "Interests", &b.interests, |p, v| {
        p.bio.interests = v
    }));
    bio.add(&person_entry(
        ui,
        id,
        "Activities",
        &b.activities,
        |p, v| p.bio.activities = v,
    ));
    for (field_id, field) in tree.fields.iter().filter(|(_, f)| !f.meta.deleted) {
        let value = person.custom.get(field_id).cloned().unwrap_or_default();
        let fid = *field_id;
        bio.add(&person_entry(ui, id, &field.label, &value, move |p, v| {
            if v.is_empty() {
                p.custom.remove(&fid);
            } else {
                p.custom.insert(fid, v);
            }
        }));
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
    notes.buffer().set_text(&b.notes);
    notes.update_property(&[gtk::accessible::Property::Label("Notes")]);
    let frame = gtk::Frame::builder().child(&notes).build();
    frame.add_css_class("card");
    let focus = gtk::EventControllerFocus::new();
    let w = Rc::downgrade(ui);
    let original = RefCell::new(b.notes.clone());
    focus.connect_leave(move |c| {
        let Some(ui) = w.upgrade() else { return };
        let Some(view) = c.widget().and_downcast::<gtk::TextView>() else {
            return;
        };
        let buf = view.buffer();
        let text = buf
            .text(&buf.start_iter(), &buf.end_iter(), false)
            .to_string();
        if *original.borrow() != text {
            *original.borrow_mut() = text.clone();
            ui.update_person(id, false, move |p| p.bio.notes = text);
        }
    });
    notes.add_controller(focus);
    notes_group.add(&frame);
    root.append(&notes_group);

    // More actions.
    let more = group("");
    let is_start = tree.settings.default_focus == Some(id);
    let is_me = tree.settings.me == Some(id);
    let start = adw::ButtonRow::builder()
        .title(if is_start {
            "Starting Person"
        } else {
            "Set as Starting Person"
        })
        .sensitive(!is_start)
        .build();
    let w = Rc::downgrade(ui);
    start.connect_activated(move |_| {
        if let Some(ui) = w.upgrade() {
            let Some(mut s) = ui.with_tree(|t| t.settings.clone()) else {
                return;
            };
            s.default_focus = Some(id);
            ui.edit(true, |e| e.update_settings(s));
        }
    });
    more.add(&start);
    let me = adw::ButtonRow::builder()
        .title(if is_me { "This Is You" } else { "This Is Me" })
        .sensitive(!is_me)
        .build();
    let w = Rc::downgrade(ui);
    me.connect_activated(move |_| {
        if let Some(ui) = w.upgrade() {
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
    let w = Rc::downgrade(ui);
    let display = person.display_name();
    delete.connect_activated(move |_| {
        let Some(ui) = w.upgrade() else { return };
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

    root.upcast()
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
