//! The main window: holds the open document, wires actions, and keeps the canvas and sidebar
//! in step with the tree. All tree changes go through the core `Editor`.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use bloodline_core::edit::{EditError, Editor, IdSource, Relative};
use bloodline_core::layout::{self, LayoutOptions};
use bloodline_core::model::{Gender, Id, Person, Settings, Timestamp, Tree};
use bloodline_core::{file, svg};
use gtk::{gio, glib};

use crate::canvas::Canvas;
use crate::sidebar;

#[derive(Debug, Clone, Copy)]
enum Export {
    Pdf,
    Png,
    Svg,
    Gedcom7,
    Gedcom551,
    Gedzip,
}

pub struct Doc {
    pub editor: Editor,
    /// Where the document is saved; `None` for a new or imported tree.
    pub path: Option<PathBuf>,
}

#[derive(Default)]
struct AppState {
    doc: Option<Doc>,
    focus: Option<Id>,
    show_labels: bool,
    show_photos: bool,
}

pub struct Ui {
    pub window: adw::ApplicationWindow,
    state: RefCell<AppState>,
    canvas: Canvas,
    sidebar_slot: adw::Bin,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    toasts: adw::ToastOverlay,
    split: adw::OverlaySplitView,
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    search_results: gtk::ListBox,
    generations: [adw::SpinRow; 3],
    labels_row: adw::SwitchRow,
    photos_row: adw::SwitchRow,
    /// Set while the sidebar is being rebuilt, so stray focus-out commits are deferred.
    pub building: Cell<bool>,
    /// The person form, built once and reused.
    sidebar: RefCell<Option<Rc<sidebar::Sidebar>>>,
    /// Allows closing the window once unsaved changes were dealt with.
    close_confirmed: Cell<bool>,
}

fn config_file() -> PathBuf {
    glib::user_config_dir().join("bloodline").join("last-file")
}

impl Ui {
    pub fn new(app: &adw::Application) -> Rc<Self> {
        let canvas = Canvas::new();
        let title = adw::WindowTitle::new("Bloodline", "");

        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&title));
        let open = gtk::Button::builder()
            .icon_name("document-open-symbolic")
            .tooltip_text("Open (Ctrl+O)")
            .action_name("win.open")
            .build();
        header.pack_start(&open);
        let undo = gtk::Button::builder()
            .icon_name("edit-undo-symbolic")
            .tooltip_text("Undo (Ctrl+Z)")
            .action_name("win.undo")
            .build();
        let redo = gtk::Button::builder()
            .icon_name("edit-redo-symbolic")
            .tooltip_text("Redo (Ctrl+Shift+Z)")
            .action_name("win.redo")
            .build();
        header.pack_start(&undo);
        header.pack_start(&redo);

        let menu = gio::Menu::new();
        let file_section = gio::Menu::new();
        file_section.append(Some("New Tree"), Some("win.new"));
        file_section.append(Some("Open…"), Some("win.open"));
        file_section.append(Some("Import…"), Some("win.import"));
        menu.append_section(None, &file_section);
        let save_section = gio::Menu::new();
        save_section.append(Some("Save As…"), Some("win.save-as"));
        save_section.append(Some("Print…"), Some("win.print"));
        let export_menu = gio::Menu::new();
        let pictures = gio::Menu::new();
        pictures.append(Some("PDF…"), Some("win.export-pdf"));
        pictures.append(Some("PNG Image…"), Some("win.export-png"));
        pictures.append(Some("SVG Image…"), Some("win.export-svg"));
        export_menu.append_section(Some("This View"), &pictures);
        let data = gio::Menu::new();
        data.append(Some("GEDCOM…"), Some("win.export-gedcom"));
        data.append(Some("GEDZIP with Photos…"), Some("win.export-gedzip"));
        data.append(
            Some("GEDCOM 5.5.1 (Older Programs)…"),
            Some("win.export-gedcom551"),
        );
        export_menu.append_section(Some("Whole Tree"), &data);
        save_section.append_submenu(Some("Export"), &export_menu);
        menu.append_section(None, &save_section);
        let view_section = gio::Menu::new();
        view_section.append(Some("Show Sidebar"), Some("win.toggle-sidebar"));
        view_section.append(Some("About Bloodline"), Some("app.about"));
        menu.append_section(None, &view_section);
        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu)
            .tooltip_text("Main Menu")
            .primary(true)
            .build();
        header.pack_end(&menu_button);
        let save = gtk::Button::builder()
            .label("Save")
            .action_name("win.save")
            .tooltip_text("Save (Ctrl+S)")
            .build();
        save.add_css_class("suggested-action");
        header.pack_end(&save);
        let search_toggle = gtk::ToggleButton::builder()
            .icon_name("system-search-symbolic")
            .tooltip_text("Find a Person (Ctrl+F)")
            .build();
        header.pack_end(&search_toggle);

        // Search: an entry with a short list of matches.
        let search_entry = gtk::SearchEntry::builder()
            .placeholder_text("Find a person")
            .hexpand(true)
            .build();
        let search_results = gtk::ListBox::new();
        search_results.add_css_class("boxed-list");
        search_results.set_visible(false);
        let search_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        search_box.set_width_request(360);
        search_box.append(&search_entry);
        search_box.append(&search_results);
        let search_bar = gtk::SearchBar::builder().child(&search_box).build();
        search_bar.connect_entry(&search_entry);
        search_toggle
            .bind_property("active", &search_bar, "search-mode-enabled")
            .bidirectional()
            .build();

        // Canvas overlay: zoom and generation controls.
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        controls.add_css_class("toolbar");
        controls.add_css_class("card");
        controls.set_halign(gtk::Align::Start);
        controls.set_valign(gtk::Align::End);
        controls.set_margin_start(12);
        controls.set_margin_bottom(12);
        for (icon, action, tip) in [
            ("zoom-out-symbolic", "win.zoom-out", "Zoom Out (Ctrl+−)"),
            ("zoom-in-symbolic", "win.zoom-in", "Zoom In (Ctrl++)"),
            ("go-home-symbolic", "win.home", "Back to Start (Alt+Home)"),
        ] {
            let b = gtk::Button::builder()
                .icon_name(icon)
                .action_name(action)
                .tooltip_text(tip)
                .build();
            b.add_css_class("flat");
            controls.append(&b);
        }
        let options_list = gtk::ListBox::new();
        options_list.add_css_class("boxed-list");
        options_list.set_selection_mode(gtk::SelectionMode::None);
        let spin = |title: &str| {
            let row = adw::SpinRow::with_range(0.0, 12.0, 1.0);
            row.set_title(title);
            options_list.append(&row);
            row
        };
        let generations = [
            spin("Parent generations"),
            spin("Child generations"),
            spin("Other relatives"),
        ];
        let labels_row = adw::SwitchRow::builder()
            .title("Show relationships")
            .build();
        options_list.append(&labels_row);
        let photos_row = adw::SwitchRow::builder().title("Show photos").build();
        options_list.append(&photos_row);
        let options = gtk::MenuButton::builder()
            .icon_name("view-more-horizontal-symbolic")
            .tooltip_text("Tree Options")
            .popover(&gtk::Popover::builder().child(&options_list).build())
            .direction(gtk::ArrowType::Up)
            .build();
        options.add_css_class("flat");
        controls.append(&options);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&canvas.area));
        overlay.add_overlay(&controls);

        let sidebar_slot = adw::Bin::new();
        let sidebar_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&sidebar_slot)
            .build();
        let split = adw::OverlaySplitView::builder()
            .sidebar(&sidebar_scroll)
            .content(&overlay)
            .min_sidebar_width(300.0)
            .max_sidebar_width(400.0)
            .sidebar_width_fraction(0.3)
            .build();

        // Empty state, shown until a tree is open.
        let empty_buttons = gtk::Box::new(gtk::Orientation::Vertical, 12);
        empty_buttons.set_halign(gtk::Align::Center);
        for (label, action, suggested) in [
            ("New Tree", "win.new", true),
            ("Open…", "win.open", false),
            ("Import from Family Echo or GEDCOM…", "win.import", false),
        ] {
            let b = gtk::Button::builder()
                .label(label)
                .action_name(action)
                .width_request(240)
                .build();
            b.add_css_class("pill");
            if suggested {
                b.add_css_class("suggested-action");
            }
            empty_buttons.append(&b);
        }
        let empty = adw::StatusPage::builder()
            .icon_name("system-users-symbolic")
            .title("Bloodline")
            .description("Your family tree, kept in a file you own")
            .child(&empty_buttons)
            .build();

        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some("empty"));
        let tree_view = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tree_view.append(&search_bar);
        tree_view.append(&split);
        stack.add_named(&tree_view, Some("tree"));

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&stack));
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&toolbar));

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Bloodline")
            .default_width(1280)
            .default_height(820)
            .content(&toasts)
            .build();
        window.set_size_request(360, 400);
        let narrow = adw::Breakpoint::new(
            adw::BreakpointCondition::parse("max-width: 760sp").expect("valid condition"),
        );
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(narrow);

        let ui = Rc::new(Self {
            window,
            state: RefCell::new(AppState {
                show_labels: true,
                ..AppState::default()
            }),
            canvas,
            sidebar_slot,
            title,
            stack,
            toasts,
            split,
            search_bar,
            search_entry,
            search_results,
            generations,
            labels_row,
            photos_row,
            building: Cell::new(false),
            sidebar: RefCell::new(None),
            close_confirmed: Cell::new(false),
        });
        ui.connect(app);
        ui.refresh(None, true);
        ui
    }

    fn connect(self: &Rc<Self>, app: &adw::Application) {
        let ui = Rc::downgrade(self);
        self.canvas.on_select(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.set_focus(id, true);
            }
        });

        type Handler = Box<dyn Fn(&Rc<Ui>)>;
        let action = |name: &str, f: Handler| {
            let a = gio::SimpleAction::new(name, None);
            let ui = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(ui) = ui.upgrade() {
                    f(&ui);
                }
            });
            self.window.add_action(&a);
        };
        action("new", Box::new(|ui| ui.confirm_discard(|ui| ui.new_tree())));
        action(
            "open",
            Box::new(|ui| ui.confirm_discard(|ui| ui.choose_open(false))),
        );
        action(
            "import",
            Box::new(|ui| ui.confirm_discard(|ui| ui.choose_open(true))),
        );
        action("save", Box::new(|ui| ui.save(None::<fn(&Rc<Ui>)>)));
        action("save-as", Box::new(|ui| ui.save_as(None::<fn(&Rc<Ui>)>)));
        action("print", Box::new(|ui| ui.print()));
        for (name, kind) in [
            ("export-pdf", Export::Pdf),
            ("export-png", Export::Png),
            ("export-svg", Export::Svg),
            ("export-gedcom", Export::Gedcom7),
            ("export-gedcom551", Export::Gedcom551),
            ("export-gedzip", Export::Gedzip),
        ] {
            action(name, Box::new(move |ui| ui.export(kind)));
        }
        action("undo", Box::new(|ui| ui.undo_redo(true)));
        action("redo", Box::new(|ui| ui.undo_redo(false)));
        action("zoom-in", Box::new(|ui| ui.canvas.zoom(1.2)));
        action("zoom-out", Box::new(|ui| ui.canvas.zoom(1.0 / 1.2)));
        action("zoom-reset", Box::new(|ui| ui.canvas.reset_zoom()));
        action("home", Box::new(|ui| ui.go_home()));
        action(
            "find",
            Box::new(|ui| {
                ui.search_bar.set_search_mode(true);
                ui.search_entry.grab_focus();
            }),
        );
        action(
            "toggle-sidebar",
            Box::new(|ui| ui.split.set_show_sidebar(!ui.split.shows_sidebar())),
        );

        for (name, accels) in [
            ("win.new", &["<Control>n"][..]),
            ("win.open", &["<Control>o"]),
            ("win.save", &["<Control>s"]),
            ("win.save-as", &["<Control><Shift>s"]),
            ("win.print", &["<Control>p"]),
            ("win.undo", &["<Control>z"]),
            ("win.redo", &["<Control><Shift>z", "<Control>y"]),
            ("win.zoom-in", &["<Control>plus", "<Control>equal"]),
            ("win.zoom-out", &["<Control>minus"]),
            ("win.zoom-reset", &["<Control>0"]),
            ("win.home", &["<Alt>Home"]),
            ("win.find", &["<Control>f"]),
            ("win.toggle-sidebar", &["F9"]),
        ] {
            app.set_accels_for_action(name, accels);
        }

        // Search results.
        let ui = Rc::downgrade(self);
        self.search_entry.connect_search_changed(move |e| {
            if let Some(ui) = ui.upgrade() {
                ui.update_search(&e.text());
            }
        });
        let ui = Rc::downgrade(self);
        self.search_entry.connect_activate(move |_| {
            if let Some(ui) = ui.upgrade()
                && let Some(row) = ui.search_results.row_at_index(0)
            {
                row.activate();
            }
        });
        let ui = Rc::downgrade(self);
        self.search_results.connect_row_activated(move |_, row| {
            if let Some(ui) = ui.upgrade()
                && let Ok(id) = row.widget_name().parse::<Id>()
            {
                ui.search_bar.set_search_mode(false);
                ui.set_focus(id, false);
            }
        });

        // Tree options.
        for (i, row) in self.generations.iter().enumerate() {
            let ui = Rc::downgrade(self);
            row.connect_value_notify(move |r| {
                let Some(ui) = ui.upgrade() else { return };
                if ui.building.get() {
                    return;
                }
                let value = r.value() as u8;
                ui.edit_settings(|s| match i {
                    0 => s.generations.parents = value,
                    1 => s.generations.children = value,
                    _ => s.generations.others = value,
                });
            });
        }
        let ui = Rc::downgrade(self);
        self.labels_row.connect_active_notify(move |r| {
            if let Some(ui) = ui.upgrade()
                && !ui.building.get()
            {
                ui.state.borrow_mut().show_labels = r.is_active();
                ui.refresh(None, false);
            }
        });

        let ui = Rc::downgrade(self);
        self.photos_row.connect_active_notify(move |r| {
            if let Some(ui) = ui.upgrade()
                && !ui.building.get()
            {
                ui.state.borrow_mut().show_photos = r.is_active();
                ui.refresh(None, false);
            }
        });

        let ui = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            let Some(ui) = ui.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if ui.close_confirmed.get() || !ui.is_dirty() {
                return glib::Propagation::Proceed;
            }
            ui.confirm_discard(|ui| {
                ui.close_confirmed.set(true);
                ui.window.close();
            });
            glib::Propagation::Stop
        });
    }

    // ---- State helpers ------------------------------------------------------------------

    fn is_dirty(&self) -> bool {
        self.state
            .borrow()
            .doc
            .as_ref()
            .is_some_and(|d| d.editor.is_dirty() || d.path.is_none())
    }

    /// Reads the tree. Returns `None` when no document is open.
    pub fn with_tree<R>(&self, f: impl FnOnce(&Tree) -> R) -> Option<R> {
        self.state.borrow().doc.as_ref().map(|d| f(d.editor.tree()))
    }

    /// Reads the whole document (tree and media files).
    pub fn with_document<R>(&self, f: impl FnOnce(&bloodline_core::Document) -> R) -> Option<R> {
        self.state
            .borrow()
            .doc
            .as_ref()
            .map(|d| f(d.editor.document()))
    }

    /// Asks for a picture and makes it `person`'s profile photo.
    pub fn choose_photo(self: &Rc<Self>, person: Id) {
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        let f = gtk::FileFilter::new();
        f.set_name(Some("Pictures"));
        f.add_mime_type("image/jpeg");
        f.add_mime_type("image/png");
        f.add_mime_type("image/webp");
        f.add_mime_type("image/gif");
        filters.append(&f);
        let dialog = gtk::FileDialog::builder()
            .title("Choose a Photo")
            .filters(&filters)
            .modal(true)
            .build();
        let ui = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |res| {
            let (Some(ui), Ok(file)) = (ui.upgrade(), res) else {
                return;
            };
            let Some(path) = file.path() else { return };
            glib::MainContext::default().spawn_local(async move {
                // Decoding and resizing a big photo takes a moment: keep the window responsive.
                let prepared = gio::spawn_blocking(move || {
                    std::fs::read(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|b| bloodline_core::photo::prepare(&b).map_err(|e| e.to_string()))
                })
                .await;
                match prepared {
                    Ok(Ok(photo)) => {
                        ui.state.borrow_mut().show_photos = true;
                        ui.edit(true, |e| e.set_photo(person, photo));
                    }
                    Ok(Err(e)) => ui.toast(&capitalise(&e)),
                    Err(_) => ui.toast("Couldn't read the photo"),
                }
            });
        });
    }

    pub fn focus(&self) -> Option<Id> {
        self.state.borrow().focus
    }

    pub fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    /// Runs an edit. On success the view refreshes; on failure the reason is shown.
    pub fn edit<R>(
        self: &Rc<Self>,
        rebuild_sidebar: bool,
        f: impl FnOnce(&mut Editor) -> Result<R, EditError>,
    ) -> Option<R> {
        let result = {
            let mut st = self.state.borrow_mut();
            let doc = st.doc.as_mut()?;
            f(&mut doc.editor)
        };
        match result {
            Ok(r) => {
                self.refresh(None, rebuild_sidebar);
                Some(r)
            }
            Err(e) => {
                self.toast(&capitalise(&e.to_string()));
                None
            }
        }
    }

    /// Changes one person: `f` edits a copy, which is then saved through the editor.
    pub fn update_person(
        self: &Rc<Self>,
        id: Id,
        rebuild_sidebar: bool,
        f: impl FnOnce(&mut Person),
    ) {
        if self.building.get() {
            return;
        }
        let Some(Some(mut person)) = self.with_tree(|t| t.person(id).cloned()) else {
            return;
        };
        f(&mut person);
        self.edit(rebuild_sidebar, |e| e.update_person(id, person));
    }

    fn edit_settings(self: &Rc<Self>, f: impl FnOnce(&mut Settings)) {
        let Some(mut settings) = self.with_tree(|t| t.settings.clone()) else {
            return;
        };
        f(&mut settings);
        self.edit(false, |e| e.update_settings(settings));
    }

    pub fn set_focus(self: &Rc<Self>, id: Id, keep_on_screen: bool) {
        if self.focus() == Some(id) {
            return;
        }
        self.state.borrow_mut().focus = Some(id);
        self.refresh(keep_on_screen.then_some(id), true);
        if !keep_on_screen {
            self.canvas.centre_on(id);
        }
    }

    fn go_home(self: &Rc<Self>) {
        let target = self.with_tree(|t| {
            t.settings
                .default_focus
                .or(t.settings.me)
                .filter(|id| t.person(*id).is_some())
        });
        if let Some(Some(id)) = target {
            self.set_focus(id, false);
            self.canvas.centre_on(id);
        }
    }

    pub fn add_relative(self: &Rc<Self>, relative: Relative, gender: Option<Gender>) {
        let Some(focus) = self.focus() else { return };
        // A new child is the child of the person and their current partner, if there is one.
        let relative = match relative {
            Relative::Child { with: None } => Relative::Child {
                with: self
                    .with_tree(|t| {
                        let current: Vec<Id> = t
                            .partnerships_of(focus)
                            .into_iter()
                            .filter(|(_, p)| p.current)
                            .filter_map(|(_, p)| p.other(focus))
                            .collect();
                        (current.len() == 1).then(|| current[0])
                    })
                    .flatten(),
            },
            r => r,
        };
        let surname = self
            .with_tree(|t| {
                let p = t.person(focus)?;
                let birth = if p.name.birth_surname.is_empty() {
                    &p.name.surname
                } else {
                    &p.name.birth_surname
                };
                match relative {
                    Relative::Child { .. } => Some(p.name.surname.clone()),
                    Relative::Sibling => Some(birth.clone()),
                    Relative::Parent if gender == Some(Gender::Male) => Some(birth.clone()),
                    _ => None,
                }
            })
            .flatten()
            .unwrap_or_default();
        let new = self.edit(false, |e| {
            let id = e.add_relative(focus, relative, gender)?;
            if !surname.is_empty() {
                let mut p = e.tree().people[&id].clone();
                p.name.surname = surname;
                e.update_person(id, p)?;
            }
            Ok(id)
        });
        if let Some(id) = new {
            self.set_focus(id, false);
            sidebar::focus_first_field(&self.sidebar_slot);
        }
    }

    fn undo_redo(self: &Rc<Self>, undo: bool) {
        let label = {
            let mut st = self.state.borrow_mut();
            let Some(doc) = st.doc.as_mut() else { return };
            if undo {
                doc.editor.undo()
            } else {
                doc.editor.redo()
            }
        };
        if let Some(label) = label {
            self.toast(&format!(
                "{} {}",
                if undo { "Undid" } else { "Redid" },
                label.to_lowercase()
            ));
            self.refresh(None, true);
        }
    }

    /// Brings every view up to date with the document.
    pub fn refresh(self: &Rc<Self>, keep: Option<Id>, rebuild_sidebar: bool) {
        let (has_doc, can_undo, can_redo) = {
            let mut st = self.state.borrow_mut();
            let focus = st.focus;
            match st.doc.as_ref() {
                None => (false, false, false),
                Some(doc) => {
                    let tree = doc.editor.tree();
                    // The focus may have been deleted (or undone away).
                    let valid = focus.filter(|id| tree.person(*id).is_some()).or_else(|| {
                        tree.settings
                            .default_focus
                            .filter(|id| tree.person(*id).is_some())
                            .or_else(|| tree.living_people().next().map(|(id, _)| *id))
                    });
                    let (u, r) = (
                        doc.editor.undo_label().is_some(),
                        doc.editor.redo_label().is_some(),
                    );
                    st.focus = valid;
                    (true, u, r)
                }
            }
        };
        for (name, enabled) in [
            ("undo", can_undo),
            ("redo", can_redo),
            ("save", has_doc),
            ("save-as", has_doc),
            ("export-svg", has_doc),
            ("export-pdf", has_doc),
            ("export-png", has_doc),
            ("export-gedcom", has_doc),
            ("export-gedcom551", has_doc),
            ("export-gedzip", has_doc),
            ("print", has_doc),
            ("home", has_doc),
            ("find", has_doc),
        ] {
            if let Some(a) = self
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                a.set_enabled(enabled);
            }
        }
        self.stack
            .set_visible_child_name(if has_doc { "tree" } else { "empty" });
        self.update_title();
        if !has_doc {
            return;
        }

        let st = self.state.borrow();
        let doc = st.doc.as_ref().expect("checked");
        let tree = doc.editor.tree();
        let Some(focus) = st.focus else {
            return;
        };
        let g = tree.settings.generations;
        let opts = LayoutOptions {
            parents: g.parents,
            children: g.children,
            others: g.others,
            show_labels: st.show_labels,
            show_photos: st.show_photos,
        };
        self.canvas.sync_photos(doc.editor.document());
        let l = crate::timed("layout", || layout::layout(tree, focus, &opts));
        self.canvas.set_layout(l, focus, keep);

        self.building.set(true);
        for (row, v) in self
            .generations
            .iter()
            .zip([g.parents, g.children, g.others])
        {
            row.set_value(f64::from(v));
        }
        self.labels_row.set_active(st.show_labels);
        self.photos_row.set_active(st.show_photos);
        self.building.set(false);

        if rebuild_sidebar {
            drop(st);
            self.rebuild_sidebar();
        } else {
            sidebar::update_header(&self.sidebar_slot, tree, focus);
        }
    }

    fn rebuild_sidebar(self: &Rc<Self>) {
        self.building.set(true);
        {
            let st = self.state.borrow();
            match (st.doc.as_ref(), st.focus) {
                (Some(doc), Some(focus)) => {
                    let sidebar = self
                        .sidebar
                        .borrow_mut()
                        .get_or_insert_with(|| sidebar::Sidebar::new(self))
                        .clone();
                    if self.sidebar_slot.child().as_ref() != Some(sidebar.root.upcast_ref()) {
                        self.sidebar_slot.set_child(Some(&sidebar.root));
                    }
                    crate::timed("show sidebar", || {
                        sidebar.show(self, doc.editor.tree(), focus)
                    });
                }
                _ => self.sidebar_slot.set_child(None::<&gtk::Widget>),
            }
        }
        self.building.set(false);
    }

    fn update_title(&self) {
        let st = self.state.borrow();
        match st.doc.as_ref() {
            None => {
                self.title.set_title("Bloodline");
                self.title.set_subtitle("");
            }
            Some(doc) => {
                let name = doc.editor.tree().name.clone();
                self.title.set_title(if name.is_empty() {
                    "Family Tree"
                } else {
                    &name
                });
                let file = doc
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or("Not saved yet".to_owned(), |f| {
                        f.to_string_lossy().into_owned()
                    });
                let dirty = if doc.editor.is_dirty() { " •" } else { "" };
                self.title.set_subtitle(&format!("{file}{dirty}"));
            }
        }
    }

    fn update_search(self: &Rc<Self>, query: &str) {
        while let Some(row) = self.search_results.row_at_index(0) {
            self.search_results.remove(&row);
        }
        let q = query.trim().to_lowercase();
        let matches: Vec<(Id, String, String)> = if q.is_empty() {
            Vec::new()
        } else {
            self.with_tree(|t| {
                let mut m: Vec<(Id, String, String)> = t
                    .living_people()
                    .filter(|(_, p)| {
                        let n = &p.name;
                        [
                            &n.given,
                            &n.surname,
                            &n.birth_given,
                            &n.birth_surname,
                            &n.nickname,
                        ]
                        .iter()
                        .map(|s| s.to_lowercase())
                        .collect::<Vec<_>>()
                        .join(" ")
                        .contains(&q)
                            || p.display_name().to_lowercase().contains(&q)
                    })
                    .map(|(id, p)| (*id, p.display_name(), layout::years(p)))
                    .collect();
                m.sort_by(|a, b| a.1.cmp(&b.1));
                m.truncate(8);
                m
            })
            .unwrap_or_default()
        };
        for (id, name, years) in &matches {
            let row = adw::ActionRow::builder()
                .title(name.as_str())
                .use_markup(false)
                .subtitle(years.as_str())
                .activatable(true)
                .build();
            row.set_widget_name(&id.to_string());
            self.search_results.append(&row);
        }
        self.search_results.set_visible(!matches.is_empty());
    }

    // ---- Documents ----------------------------------------------------------------------

    fn load(self: &Rc<Self>, editor: Editor, path: Option<PathBuf>) {
        let focus = {
            let t = editor.tree();
            t.settings
                .default_focus
                .filter(|id| t.person(*id).is_some())
                .or_else(|| t.living_people().next().map(|(id, _)| *id))
        };
        if let Some(p) = &path {
            remember(p);
        }
        {
            let mut st = self.state.borrow_mut();
            st.show_photos = editor
                .tree()
                .living_people()
                .any(|(_, p)| p.photo.is_some());
            st.doc = Some(Doc { editor, path });
            st.focus = focus;
        }
        self.close_confirmed.set(false);
        self.refresh(None, true);
        // The canvas may not have its size yet on first show; centre once it does.
        let ui = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(ui) = ui.upgrade()
                && let Some(f) = ui.focus()
            {
                ui.canvas.centre_on(f);
            }
        });
    }

    fn new_tree(self: &Rc<Self>) {
        let (editor, me) = Editor::new_tree(
            "My Family",
            IdSource::Random,
            bloodline_core::edit::Clock::System,
        );
        self.load(editor, None);
        self.set_focus(me, false);
        sidebar::focus_first_field(&self.sidebar_slot);
    }

    pub fn open_path(self: &Rc<Self>, path: &Path) {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if bloodline_core::import::EXTENSIONS.contains(&ext.as_str()) {
            return self.import(path);
        }
        match file::open(path) {
            Ok(opened) => {
                let read_only = opened.read_only;
                let issues = opened.issues.len();
                self.load(
                    Editor::new(opened.document, read_only),
                    Some(path.to_owned()),
                );
                if read_only {
                    self.toast(
                        "This file is from a newer version of Bloodline, so it is read-only",
                    );
                } else if issues > 0 {
                    self.toast(&format!("Opened with {issues} problems in the file"));
                }
            }
            Err(e) => self.toast(&format!("Couldn't open {}: {e}", display_name(path))),
        }
    }

    /// Imports a Family Echo, GEDCOM or GEDZIP file as a new, unsaved tree.
    fn import(self: &Rc<Self>, path: &Path) {
        match bloodline_core::import::from_path(path, &mut IdSource::Random, Timestamp::now()) {
            Ok(imported) => {
                let people = imported.document.tree.people.len();
                let warnings = imported.warnings.len();
                self.load(Editor::new(imported.document, false), None);
                let mut msg = format!("Imported {people} people");
                if imported.media > 0 {
                    msg.push_str(&format!(" and {} photos", imported.media));
                }
                if warnings > 0 {
                    msg.push_str(&format!(
                        " ({warnings} things couldn't be imported exactly)"
                    ));
                }
                msg.push_str(". Save to keep it as a Bloodline file.");
                self.toast(&msg);
            }
            Err(e) => self.toast(&format!("Couldn't import {}: {e}", display_name(path))),
        }
    }

    fn choose_open(self: &Rc<Self>, import: bool) {
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        let f = gtk::FileFilter::new();
        if import {
            f.set_name(Some("Family Echo or GEDCOM (.txt, .ged, .gdz)"));
            for ext in bloodline_core::import::EXTENSIONS {
                f.add_suffix(ext);
            }
        } else {
            f.set_name(Some("Bloodline trees"));
            f.add_suffix("bloodline");
        }
        filters.append(&f);
        let dialog = gtk::FileDialog::builder()
            .title(if import {
                "Import a Family Tree"
            } else {
                "Open Family Tree"
            })
            .filters(&filters)
            .modal(true)
            .build();
        let ui = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |res| {
            if let (Some(ui), Ok(file)) = (ui.upgrade(), res)
                && let Some(path) = file.path()
            {
                ui.open_path(&path);
            }
        });
    }

    /// Saves, asking where if the tree has no file yet. `then` runs after a successful save.
    fn save(self: &Rc<Self>, then: Option<impl FnOnce(&Rc<Ui>) + 'static>) {
        let path = self
            .state
            .borrow()
            .doc
            .as_ref()
            .and_then(|d| d.path.clone());
        match path {
            Some(p) => {
                if self.write_to(&p)
                    && let Some(then) = then
                {
                    then(self);
                }
            }
            None => self.save_as(then),
        }
    }

    fn save_as(self: &Rc<Self>, then: Option<impl FnOnce(&Rc<Ui>) + 'static>) {
        let name = self
            .with_tree(|t| {
                if t.name.is_empty() {
                    "Family".to_owned()
                } else {
                    t.name.clone()
                }
            })
            .unwrap_or_default();
        let dialog = gtk::FileDialog::builder()
            .title("Save Family Tree")
            .initial_name(format!("{name}.bloodline"))
            .modal(true)
            .build();
        let ui = Rc::downgrade(self);
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |res| {
            if let (Some(ui), Ok(file)) = (ui.upgrade(), res)
                && let Some(mut path) = file.path()
            {
                if path.extension().is_none() {
                    path.set_extension("bloodline");
                }
                if ui.write_to(&path)
                    && let Some(then) = then
                {
                    then(&ui);
                }
            }
        });
    }

    fn write_to(self: &Rc<Self>, path: &Path) -> bool {
        let result = {
            let mut st = self.state.borrow_mut();
            let Some(doc) = st.doc.as_mut() else {
                return false;
            };
            if doc.editor.is_read_only() {
                Err("this file is read-only".to_owned())
            } else {
                match file::save(doc.editor.document(), path) {
                    Ok(()) => {
                        doc.editor.mark_saved();
                        doc.path = Some(path.to_owned());
                        Ok(())
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
        };
        match result {
            Ok(()) => {
                remember(path);
                self.update_title();
                true
            }
            Err(e) => {
                self.toast(&format!("Couldn't save: {e}"));
                false
            }
        }
    }

    /// The current view's layout, as drawn on screen.
    fn current_layout(&self) -> Option<layout::Layout> {
        let st = self.state.borrow();
        let (doc, focus) = (st.doc.as_ref()?, st.focus?);
        let t = doc.editor.tree();
        let g = t.settings.generations;
        let opts = LayoutOptions {
            parents: g.parents,
            children: g.children,
            others: g.others,
            show_labels: st.show_labels,
            show_photos: st.show_photos,
        };
        Some(layout::layout(t, focus, &opts))
    }

    fn print(self: &Rc<Self>) {
        let Some(l) = self.current_layout() else {
            return;
        };
        let result = self
            .with_document(|d| crate::render::print(&self.window, l, d))
            .unwrap_or(Ok(()));
        if let Err(e) = result {
            self.toast(&format!("Couldn't print: {e}"));
        }
    }

    /// Exports the current view (PDF, PNG, SVG) or the whole tree (GEDCOM, GEDZIP).
    fn export(self: &Rc<Self>, kind: Export) {
        let name = self
            .with_tree(|t| {
                if t.name.is_empty() {
                    "Family tree".to_owned()
                } else {
                    t.name.clone()
                }
            })
            .unwrap_or_default();
        let (title, ext) = match kind {
            Export::Pdf => ("Export as PDF", "pdf"),
            Export::Png => ("Export as PNG", "png"),
            Export::Svg => ("Export as SVG", "svg"),
            Export::Gedcom7 => ("Export as GEDCOM", "ged"),
            Export::Gedcom551 => ("Export as GEDCOM 5.5.1", "ged"),
            Export::Gedzip => ("Export as GEDZIP with Photos", "gdz"),
        };
        let dialog = gtk::FileDialog::builder()
            .title(title)
            .initial_name(format!("{name}.{ext}"))
            .modal(true)
            .build();
        let ui = Rc::downgrade(self);
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |res| {
            let (Some(ui), Ok(file)) = (ui.upgrade(), res) else {
                return;
            };
            let Some(path) = file.path() else { return };
            let layout = ui.current_layout();
            let result = ui
                .with_document(|doc| -> Result<(), String> {
                    use bloodline_core::gedcom::{Version, export};
                    let write =
                        |bytes: Vec<u8>| std::fs::write(&path, bytes).map_err(|e| e.to_string());
                    match (kind, layout) {
                        (Export::Pdf, Some(l)) => {
                            crate::render::export_pdf(&l, doc, &path).map_err(|e| e.to_string())
                        }
                        (Export::Png, Some(l)) => crate::render::export_png(&l, doc, &path),
                        (Export::Svg, Some(l)) => write(svg::render(&l, Some(doc)).into_bytes()),
                        (Export::Gedcom7, _) => {
                            write(export::export(doc, Version::V7).into_bytes())
                        }
                        (Export::Gedcom551, _) => {
                            write(export::export(doc, Version::V551).into_bytes())
                        }
                        (Export::Gedzip, _) => {
                            write(export::export_gedzip(doc).map_err(|e| e.to_string())?)
                        }
                        _ => Ok(()),
                    }
                })
                .unwrap_or(Ok(()));
            match result {
                Ok(()) => ui.toast(&format!("Exported {}", display_name(&path))),
                Err(e) => ui.toast(&format!("Couldn't export: {e}")),
            }
        });
    }

    /// Runs `then` once unsaved changes are saved or discarded; does nothing on cancel.
    fn confirm_discard(self: &Rc<Self>, then: impl Fn(&Rc<Ui>) + 'static) {
        if !self.is_dirty() {
            return then(self);
        }
        let dialog = adw::AlertDialog::new(
            Some("Save Changes?"),
            Some("The family tree has unsaved changes. Changes that aren't saved will be lost."),
        );
        dialog.add_responses(&[
            ("cancel", "_Cancel"),
            ("discard", "_Discard"),
            ("save", "_Save"),
        ]);
        dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        let ui = Rc::downgrade(self);
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            move |response| {
                let Some(ui) = ui.upgrade() else { return };
                match response.as_str() {
                    "discard" => then(&ui),
                    "save" => ui.save(Some(move |ui: &Rc<Ui>| then(ui))),
                    _ => {}
                }
            },
        );
    }

    /// Opens the most recently used file, if it still exists.
    pub fn open_last(self: &Rc<Self>) {
        if let Ok(p) = std::fs::read_to_string(config_file()) {
            let path = PathBuf::from(p.trim());
            if path.exists() {
                self.open_path(&path);
            }
        }
    }

    /// For automated checks: saves a PNG of the window, then quits.
    pub fn screenshot_and_quit(self: &Rc<Self>, path: PathBuf) {
        let window = self.window.clone();
        let delay = std::env::var("BLOODLINE_SCREENSHOT_DELAY")
            .ok()
            .and_then(|d| d.parse().ok())
            .unwrap_or(1200);
        glib::timeout_add_local_once(std::time::Duration::from_millis(delay), move || {
            let paintable = gtk::WidgetPaintable::new(Some(&window));
            let (w, h) = (window.width(), window.height());
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
            if let (Some(node), Some(native)) = (snapshot.to_node(), window.native()) {
                let texture = native
                    .renderer()
                    .expect("realized")
                    .render_texture(&node, None);
                let _ = texture.save_to_png(&path);
            }
            window.application().expect("app").quit();
        });
    }
}

fn remember(path: &Path) {
    let file = config_file();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, path.to_string_lossy().as_bytes());
}

fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |f| f.to_string_lossy().into_owned(),
    )
}

pub fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

impl Ui {
    /// Developer hook for automated checks: runs `;`-separated steps such as
    /// `new`, `focus=Nicki`, `add=daughter`, `name=Ada`, `undo`, `redo`, `light`, `dark`.
    pub fn run_script(self: &Rc<Self>, script: &str) {
        for step in script.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let (cmd, arg) = step.split_once('=').unwrap_or((step, ""));
            match cmd {
                "new" => self.new_tree(),
                "saveas" => {
                    self.write_to(Path::new(arg));
                }
                "scroll" => {
                    if let Some(sw) = self
                        .sidebar_slot
                        .ancestor(gtk::ScrolledWindow::static_type())
                        .and_downcast::<gtk::ScrolledWindow>()
                    {
                        let px: f64 = arg.parse().unwrap_or(0.0);
                        let sw2 = sw.clone();
                        glib::timeout_add_local_once(
                            std::time::Duration::from_millis(600),
                            move || {
                                sw2.vadjustment().set_value(px);
                            },
                        );
                    }
                }
                "photo" => {
                    if let (Some(id), Ok(bytes)) = (self.focus(), std::fs::read(arg))
                        && let Ok(p) = bloodline_core::photo::prepare(&bytes)
                    {
                        self.state.borrow_mut().show_photos = true;
                        self.edit(true, |e| e.set_photo(id, p));
                    }
                }
                "pdf" | "png" => {
                    if let Some(l) = self.current_layout() {
                        let path = Path::new(arg);
                        let r = self.with_document(|d| {
                            if cmd == "pdf" {
                                crate::render::export_pdf(&l, d, path).map_err(|e| e.to_string())
                            } else {
                                crate::render::export_png(&l, d, path)
                            }
                        });
                        if let Some(Err(e)) = r {
                            eprintln!("export failed: {e}");
                        }
                    }
                }
                "pan" => self.canvas.demo_pan(arg.parse().unwrap_or(1000)),
                "frames" => self.canvas.record_frames(arg.parse().unwrap_or(1000)),
                "undo" => self.undo_redo(true),
                "redo" => self.undo_redo(false),
                "light" => {
                    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceLight)
                }
                "dark" => {
                    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark)
                }
                "focus" => {
                    let q = arg.to_lowercase();
                    let found = self
                        .with_tree(|t| {
                            t.living_people()
                                .find(|(_, p)| p.display_name().to_lowercase().contains(&q))
                                .map(|(id, _)| *id)
                        })
                        .flatten();
                    if let Some(id) = found {
                        self.set_focus(id, true);
                    }
                }
                "add" => {
                    let (rel, g) = match arg {
                        "mother" => (Relative::Parent, Some(Gender::Female)),
                        "father" => (Relative::Parent, Some(Gender::Male)),
                        "partner" => (Relative::Partner { current: true }, None),
                        "daughter" => (Relative::Child { with: None }, Some(Gender::Female)),
                        "son" => (Relative::Child { with: None }, Some(Gender::Male)),
                        "sister" => (Relative::Sibling, Some(Gender::Female)),
                        _ => (Relative::Sibling, Some(Gender::Male)),
                    };
                    self.add_relative(rel, g);
                }
                "name" => {
                    if let Some(id) = self.focus() {
                        let name = arg.to_owned();
                        self.update_person(id, true, move |p| p.name.given = name);
                    }
                }
                other => eprintln!("unknown script step {other:?}"),
            }
        }
    }
}
