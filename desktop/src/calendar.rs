//! The calendar page of the sidebar: upcoming birthdays and anniversaries, by month.

use std::rc::Rc;

use adw::prelude::*;
use bloodline_core::Tree;
use bloodline_core::calendar::{self, CalendarOptions, EventKind, MONTH_NAMES};
use gtk::glib;

use crate::window::Ui;

pub struct CalendarPage {
    pub root: gtk::ScrolledWindow,
    content: gtk::Box,
    pub include_deceased: adw::SwitchRow,
}

/// Today's date in the local time zone.
fn today() -> (i32, u8, u8) {
    glib::DateTime::now_local()
        .map(|d| (d.year(), d.month() as u8, d.day_of_month() as u8))
        .unwrap_or((2026, 1, 1))
}

impl CalendarPage {
    pub fn new() -> Rc<Self> {
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 18);
        outer.set_margin_top(18);
        outer.set_margin_bottom(24);
        outer.set_margin_start(12);
        outer.set_margin_end(12);
        let options = adw::PreferencesGroup::new();
        let include_deceased = adw::SwitchRow::builder()
            .title("Include people who have died")
            .build();
        options.add(&include_deceased);
        outer.append(&options);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
        outer.append(&content);
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&outer)
            .vexpand(true)
            .build();
        Rc::new(Self {
            root,
            content,
            include_deceased,
        })
    }

    /// Lists the coming year's events. Clicking one shows that person in the tree.
    pub fn show(&self, ui: &Rc<Ui>, tree: &Tree) {
        while let Some(child) = self.content.first_child() {
            self.content.remove(&child);
        }
        let now = today();
        let opts = CalendarOptions {
            include_deceased: self.include_deceased.is_active(),
        };
        let events = calendar::upcoming(tree, now, opts);
        if events.is_empty() {
            let empty = adw::StatusPage::builder()
                .icon_name("x-office-calendar-symbolic")
                .title("No Birthdays Yet")
                .description(
                    "Add birth dates and wedding dates to see upcoming birthdays and \
                     anniversaries here",
                )
                .build();
            empty.add_css_class("compact");
            self.content.append(&empty);
            return;
        }
        let mut group: Option<(adw::PreferencesGroup, (i32, u8))> = None;
        for e in events {
            let month = (e.date.0, e.date.1);
            if group.as_ref().map(|(_, m)| *m) != Some(month) {
                let name = MONTH_NAMES[usize::from(month.1) - 1];
                let title = if month.0 == now.0 {
                    name.to_owned()
                } else {
                    format!("{name} {}", month.0)
                };
                let g = adw::PreferencesGroup::builder().title(title).build();
                self.content.append(&g);
                group = Some((g, month));
            }
            let when = match e.days_away {
                0 => Some("Today"),
                1 => Some("Tomorrow"),
                _ => None,
            };
            let subtitle = match when {
                Some(w) => format!("{w} · {}", e.detail),
                None => e.detail.clone(),
            };
            let row = adw::ActionRow::builder()
                .title(e.title.as_str())
                .subtitle(subtitle)
                .use_markup(false)
                .activatable(true)
                .build();
            let day = gtk::Label::builder()
                .label(e.date.2.to_string())
                .width_chars(2)
                .xalign(1.0)
                .build();
            day.add_css_class("title-3");
            if e.days_away == 0 {
                day.add_css_class("accent");
            }
            row.add_prefix(&day);
            if matches!(e.kind, EventKind::Anniversary | EventKind::Together) {
                row.add_suffix(&gtk::Image::from_icon_name("emblem-favorite-symbolic"));
            }
            let person = e.people.first().copied();
            let w = Rc::downgrade(ui);
            row.connect_activated(move |_| {
                if let (Some(ui), Some(id)) = (w.upgrade(), person) {
                    ui.set_focus(id, false);
                }
            });
            if let Some((g, _)) = &group {
                g.add(&row);
            }
        }
    }
}
