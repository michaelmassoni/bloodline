//! Dialogs: choosing a person already in the tree, and managing custom fields.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use bloodline_core::layout;
use bloodline_core::model::Id;
use bloodline_core::relationship::Relations;

use crate::window::Ui;

/// Asks for a person already in the tree (with a search box). `exclude` are never offered.
pub fn pick_person(
    ui: &Rc<Ui>,
    title: &str,
    exclude: Vec<Id>,
    done: impl Fn(&Rc<Ui>, Id) + 'static,
) {
    let Some(mut people) = ui.with_tree(|t| {
        let rel = t.perspective().map(|me| Relations::new(t, me));
        t.living_people()
            .filter(|(id, _)| !exclude.contains(id))
            .map(|(id, p)| {
                let mut sub = Vec::new();
                if let Some(r) = &rel {
                    sub.push(r.describe(*id));
                }
                let years = layout::years(p);
                if !years.is_empty() {
                    sub.push(years);
                }
                (*id, p.display_name(), sub.join(" · "))
            })
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    people.sort_by_key(|p| p.1.to_lowercase());

    let search = gtk::SearchEntry::builder()
        .placeholder_text("Search by name")
        .margin_start(12)
        .margin_end(12)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_margin_start(12);
    list.set_margin_end(12);
    list.set_margin_bottom(12);
    list.set_selection_mode(gtk::SelectionMode::None);
    for (id, name, sub) in &people {
        let row = adw::ActionRow::builder()
            .title(name.as_str())
            .subtitle(sub.as_str())
            .use_markup(false)
            .activatable(true)
            .name(id.to_string())
            .build();
        list.append(&row);
    }
    let names: Vec<String> = people
        .iter()
        .map(|(_, n, s)| format!("{n} {s}").to_lowercase())
        .collect();
    let s = search.clone();
    list.set_filter_func(move |row| {
        let q = s.text().to_lowercase();
        let i = row.index() as usize;
        q.is_empty()
            || names
                .get(i)
                .is_some_and(|n| q.split_whitespace().all(|w| n.contains(w)))
    });
    let l = list.clone();
    search.connect_search_changed(move |_| l.invalidate_filter());

    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&search);
    content.append(&scroll);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(420)
        .content_height(560)
        .child(&toolbar)
        .build();

    let done = Rc::new(done);
    let w = Rc::downgrade(ui);
    let d = dialog.clone();
    list.connect_row_activated(move |_, row| {
        if let (Some(ui), Ok(id)) = (w.upgrade(), row.widget_name().parse::<Id>()) {
            d.close();
            done(&ui, id);
        }
    });
    let l = list.clone();
    search.connect_activate(move |_| {
        // Enter picks the first match.
        let mut i = 0;
        while let Some(row) = l.row_at_index(i) {
            if row.is_child_visible() {
                row.activate();
                return;
            }
            i += 1;
        }
    });
    dialog.present(Some(&ui.window));
    search.grab_focus();
}

/// Lists the tree's custom fields to rename, remove or add to.
pub fn manage_fields(ui: &Rc<Ui>) {
    let group = adw::PreferencesGroup::builder()
        .description(
            "Extra details to record for everyone, such as Nationality or Religion. Each \
             person\u{2019}s values are filled in on their details.",
        )
        .build();
    let rows: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();

    fn fill(ui: &Rc<Ui>, group: &adw::PreferencesGroup, rows: &Rc<RefCell<Vec<gtk::Widget>>>) {
        for r in rows.borrow_mut().drain(..) {
            group.remove(&r);
        }
        let mut fields: Vec<(Id, String, f64)> = ui
            .with_tree(|t| {
                t.fields
                    .iter()
                    .filter(|(_, f)| !f.meta.deleted)
                    .map(|(id, f)| (*id, f.label.clone(), f.order.unwrap_or(0.0)))
                    .collect()
            })
            .unwrap_or_default();
        fields.sort_by(|a, b| a.2.total_cmp(&b.2));
        for (id, label, _) in fields {
            let row = adw::EntryRow::builder()
                .title("Field name")
                .text(label.as_str())
                .show_apply_button(true)
                .build();
            let w = Rc::downgrade(ui);
            row.connect_apply(move |r| {
                if let Some(ui) = w.upgrade() {
                    let label = r.text().trim().to_owned();
                    if !label.is_empty() {
                        ui.edit(true, |e| e.rename_field(id, label));
                    }
                }
            });
            let delete = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text(format!("Remove {label} from everyone"))
                .valign(gtk::Align::Center)
                .build();
            delete.add_css_class("flat");
            let (w, g, rs) = (Rc::downgrade(ui), group.clone(), rows.clone());
            delete.connect_clicked(move |_| {
                if let Some(ui) = w.upgrade() {
                    ui.edit(true, |e| e.delete_field(id));
                    fill(&ui, &g, &rs);
                }
            });
            row.add_suffix(&delete);
            group.add(&row);
            rows.borrow_mut().push(row.upcast());
        }
        let add = adw::EntryRow::builder()
            .title("Add a field (press Enter)")
            .show_apply_button(true)
            .build();
        let (w, g, rs) = (Rc::downgrade(ui), group.clone(), rows.clone());
        add.connect_apply(move |r| {
            let label = r.text().trim().to_owned();
            if let (Some(ui), false) = (w.upgrade(), label.is_empty()) {
                ui.edit(true, |e| e.add_field(label));
                fill(&ui, &g, &rs);
            }
        });
        group.add(&add);
        rows.borrow_mut().push(add.upcast());
    }
    fill(ui, &group, &rows);

    let page = adw::PreferencesPage::new();
    page.add(&group);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title("Custom Fields")
        .content_width(420)
        .content_height(480)
        .child(&toolbar)
        .build();
    dialog.present(Some(&ui.window));
}
