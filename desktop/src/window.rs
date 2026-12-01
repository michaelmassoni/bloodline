//! The main window: holds the open document, wires actions, and keeps the canvas and sidebar
//! in step with the tree. All tree changes go through the core `Editor`.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use bloodline_core::edit::{EditError, Editor, IdSource, Relative};
use bloodline_core::layout::{self, LayoutOptions};
use bloodline_core::merge::{self, Conflict, Pick};
use bloodline_core::model::{ColourBy, Gender, Id, NameShow, Person, Settings, Timestamp, Tree};
use bloodline_core::{file, svg, sync};
use gtk::{gio, glib};

use crate::canvas::Canvas;
use crate::sidebar;

/// The tree's name and colour settings, in the order the options popover lists them.
const NAME_SHOWS: [(&str, NameShow); 4] = [
    ("Current names", NameShow::Now),
    ("Birth names", NameShow::Birth),
    ("Current, then birth", NameShow::NowAndBirth),
    ("Birth, then current", NameShow::BirthAndNow),
];
const COLOUR_BYS: [(&str, ColourBy); 4] = [
    ("Gender", ColourBy::Gender),
    ("Living or deceased", ColourBy::Living),
    ("Colour label", ColourBy::Colour),
    ("None", ColourBy::None),
];

/// Tree options for how boxes show names and colours.
struct DisplayRows {
    names: adw::ComboRow,
    surname_first: adw::SwitchRow,
    middle_names: adw::SwitchRow,
    nicknames: adw::SwitchRow,
    colour_by: adw::ComboRow,
}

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
    /// The file's fingerprint when this app last read or wrote it: if the file's current
    /// fingerprint differs, another device (or program) changed it.
    pub fingerprint: Option<String>,
    /// The last version in sync with the file: the base for three-way merges.
    pub base: Option<Tree>,
    /// Watches the file for changes made elsewhere.
    pub monitor: Option<gio::FileMonitor>,
}

/// Where merge bases and backups are kept (`~/.local/share/bloodline`).
fn data_root() -> PathBuf {
    glib::user_data_dir().join("bloodline")
}

/// Where a merge brings changes from.
#[derive(Debug, Clone)]
enum Source {
    /// The open file, changed on disk by something else.
    Disk(PathBuf),
    /// A conflict copy a sync service left beside the file.
    Copy(PathBuf),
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
    /// Holds the calendar panel on the right of the tree.
    calendar_split: adw::OverlaySplitView,
    calendar: Rc<crate::calendar::CalendarPage>,
    /// Offers to merge conflict copies a sync service left beside the file.
    banner: adw::Banner,
    /// Set while the conflict review dialog is open, so file changes wait for it.
    reviewing: Cell<bool>,
    /// A pending (debounced) check of the file after it changed on disk.
    disk_check: RefCell<Option<glib::SourceId>>,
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
    display: DisplayRows,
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
        // Open lives in the main menu and the start screen: it's needed once per session.
        let sidebar_toggle = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text("Person Details (F9)")
            .active(true)
            .build();
        header.pack_start(&sidebar_toggle);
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
        file_section.append(Some("Show Backups"), Some("win.show-backups"));
        file_section.append(Some("Custom Fields…"), Some("win.manage-fields"));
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
        let display_list = gtk::ListBox::new();
        display_list.add_css_class("boxed-list");
        display_list.set_selection_mode(gtk::SelectionMode::None);
        let choice = |title: &str, options: &[&str]| {
            let row = adw::ComboRow::builder()
                .title(title)
                .model(&gtk::StringList::new(options))
                .build();
            display_list.append(&row);
            row
        };
        let switch = |title: &str| {
            let row = adw::SwitchRow::builder().title(title).build();
            display_list.append(&row);
            row
        };
        let display = DisplayRows {
            names: choice("Names", &NAME_SHOWS.map(|(n, _)| n)),
            surname_first: switch("Surname first"),
            middle_names: switch("Middle names"),
            nicknames: switch("Nicknames"),
            colour_by: choice("Colour boxes by", &COLOUR_BYS.map(|(n, _)| n)),
        };
        let options_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
        options_box.append(&options_list);
        options_box.append(&display_list);
        let options = gtk::MenuButton::builder()
            .icon_name("view-more-horizontal-symbolic")
            .tooltip_text("Tree Options")
            .popover(&gtk::Popover::builder().child(&options_box).build())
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
        // The calendar is its own panel on the right of the tree, shown from the header bar.
        let calendar = crate::calendar::CalendarPage::new();
        let calendar_split = adw::OverlaySplitView::builder()
            .sidebar(&calendar.root)
            .content(&overlay)
            .sidebar_position(gtk::PackType::End)
            .show_sidebar(false)
            .min_sidebar_width(280.0)
            .max_sidebar_width(360.0)
            .sidebar_width_fraction(0.28)
            .build();
        let calendar_toggle = gtk::ToggleButton::builder()
            .icon_name("bloodline-birthday-symbolic")
            .tooltip_text("Birthdays and Anniversaries (Ctrl+K)")
            .build();
        header.pack_end(&calendar_toggle);
        calendar_toggle
            .bind_property("active", &calendar_split, "show-sidebar")
            .bidirectional()
            .sync_create()
            .build();
        let split = adw::OverlaySplitView::builder()
            .sidebar(&sidebar_scroll)
            .content(&calendar_split)
            .min_sidebar_width(300.0)
            .max_sidebar_width(400.0)
            .sidebar_width_fraction(0.3)
            .build();
        sidebar_toggle
            .bind_property("active", &split, "show-sidebar")
            .bidirectional()
            .sync_create()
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
        let banner = adw::Banner::new("");
        banner.set_button_label(Some("Merge"));
        toolbar.add_top_bar(&banner);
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
        narrow.add_setter(&calendar_split, "collapsed", Some(&true.to_value()));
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
            display,
            building: Cell::new(false),
            sidebar: RefCell::new(None),
            close_confirmed: Cell::new(false),
            calendar_split,
            calendar,
            banner,
            reviewing: Cell::new(false),
            disk_check: RefCell::new(None),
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
        action("show-backups", Box::new(|ui| ui.show_backups()));
        action("manage-fields", Box::new(crate::dialogs::manage_fields));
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
            ("win.show-calendar", &["<Control>k"]),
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
        self.connect_display();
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
        self.calendar_split.connect_show_sidebar_notify(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.refresh_calendar();
            }
        });
        let ui = Rc::downgrade(self);
        self.calendar
            .include_deceased
            .connect_active_notify(move |_| {
                if let Some(ui) = ui.upgrade() {
                    ui.refresh_calendar();
                }
            });
        action(
            "show-calendar",
            Box::new(|ui| {
                ui.calendar_split
                    .set_show_sidebar(!ui.calendar_split.shows_sidebar());
            }),
        );

        let ui = Rc::downgrade(self);
        self.banner.connect_button_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.merge_conflict_copy();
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

    /// Asks for a file and attaches it to `person`.
    pub fn attach_file(self: &Rc<Self>, person: Id) {
        let dialog = gtk::FileDialog::builder()
            .title("Attach a File")
            .modal(true)
            .build();
        let ui = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |res| {
            let (Some(ui), Ok(file)) = (ui.upgrade(), res) else {
                return;
            };
            let Some(path) = file.path() else { return };
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "File".into());
            glib::MainContext::default().spawn_local(async move {
                let read = gio::spawn_blocking(move || std::fs::read(&path)).await;
                let Ok(Ok(bytes)) = read else {
                    return ui.toast("Couldn't read the file");
                };
                if bytes.len() > 50 * 1024 * 1024 {
                    return ui.toast("That file is over 50 MB, too big to keep in the tree");
                }
                let (content_type, _) =
                    gio::content_type_guess(Some(name.as_str()), Some(bytes.as_slice()));
                let mime = gio::content_type_get_mime_type(&content_type)
                    .map_or_else(|| "application/octet-stream".to_owned(), |m| m.to_string());
                ui.edit(true, |e| e.attach_file(person, name, mime, bytes));
            });
        });
    }

    /// Opens an attached file in the app the system uses for it (from a private copy).
    pub fn open_file(self: &Rc<Self>, media: Id) {
        let found = self
            .with_document(|d| {
                let m = d.tree.media.get(&media)?;
                Some((m.name.clone(), d.media.get(&m.file)?.clone()))
            })
            .flatten();
        let Some((name, bytes)) = found else {
            return self.toast("The file is missing from the tree");
        };
        let dir = glib::user_cache_dir()
            .join("bloodline")
            .join("open")
            .join(media.to_string());
        let safe: String = name
            .chars()
            .map(|c| if c == '/' || c == '\\' { '_' } else { c })
            .collect();
        let path = dir.join(if safe.is_empty() {
            "file".to_owned()
        } else {
            safe
        });
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, bytes)) {
            return self.toast(&format!("Couldn't open the file: {e}"));
        }
        gtk::FileLauncher::new(Some(&gio::File::for_path(&path))).launch(
            Some(&self.window),
            gio::Cancellable::NONE,
            |_| {},
        );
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

    /// Saves the name and colour options into the tree's settings as they change.
    fn connect_display(self: &Rc<Self>) {
        let d = &self.display;
        let on_choice = |row: &adw::ComboRow, set: fn(&mut Settings, usize)| {
            let ui = Rc::downgrade(self);
            row.connect_selected_notify(move |r| {
                if let Some(ui) = ui.upgrade()
                    && !ui.building.get()
                {
                    let i = r.selected() as usize;
                    ui.edit_settings(|s| set(s, i));
                }
            });
        };
        on_choice(&d.names, |s, i| s.names.show = NAME_SHOWS[i].1);
        on_choice(&d.colour_by, |s, i| s.colour_by = COLOUR_BYS[i].1);
        let on_switch = |row: &adw::SwitchRow, set: fn(&mut Settings, bool)| {
            let ui = Rc::downgrade(self);
            row.connect_active_notify(move |r| {
                if let Some(ui) = ui.upgrade()
                    && !ui.building.get()
                {
                    let on = r.is_active();
                    ui.edit_settings(|s| set(s, on));
                }
            });
        };
        on_switch(&d.surname_first, |s, on| s.names.given_first = !on);
        on_switch(&d.middle_names, |s, on| s.names.middle_names = on);
        on_switch(&d.nicknames, |s, on| s.names.nicknames = on);
    }

    fn edit_settings(self: &Rc<Self>, f: impl FnOnce(&mut Settings)) {
        let Some(mut settings) = self.with_tree(|t| t.settings.clone()) else {
            return;
        };
        f(&mut settings);
        // The sidebar shows hints that depend on settings (the colour label row).
        self.edit(true, |e| e.update_settings(settings));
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
        self.refresh_calendar();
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
            ("manage-fields", has_doc),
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
        let names = &tree.settings.names;
        let d = &self.display;
        d.names.set_selected(
            NAME_SHOWS
                .iter()
                .position(|(_, s)| *s == names.show)
                .unwrap_or(0) as u32,
        );
        d.surname_first.set_active(!names.given_first);
        d.middle_names.set_active(names.middle_names);
        d.nicknames.set_active(names.nicknames);
        d.colour_by.set_selected(
            COLOUR_BYS
                .iter()
                .position(|(_, c)| *c == tree.settings.colour_by)
                .unwrap_or(0) as u32,
        );
        self.building.set(false);

        if rebuild_sidebar {
            drop(st);
            self.rebuild_sidebar();
        } else {
            sidebar::update_header(&self.sidebar_slot, tree, focus);
        }
    }

    /// Rebuilds the calendar page if it is showing.
    fn refresh_calendar(self: &Rc<Self>) {
        if !self.calendar_split.shows_sidebar() {
            return;
        }
        let st = self.state.borrow();
        if let Some(doc) = st.doc.as_ref() {
            crate::timed("show calendar", || {
                self.calendar.show(self, doc.editor.tree())
            });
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
            // The version just read is in sync with the file: it is the base for later merges.
            let fingerprint = path.as_deref().and_then(sync::fingerprint_of);
            let base = path.as_ref().map(|_| editor.tree().clone());
            if let Some(b) = &base {
                let _ = sync::store_base(&data_root(), b);
            }
            st.doc = Some(Doc {
                editor,
                path,
                fingerprint,
                base,
                monitor: None,
            });
            st.focus = focus;
        }
        self.close_confirmed.set(false);
        self.refresh(None, true);
        self.start_monitor();
        self.scan_conflict_copies();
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
        // If something else changed the file since we read or wrote it, merge first: saving must
        // never overwrite another device's changes. The merge saves again when it is done.
        let changed_on_disk = {
            let st = self.state.borrow();
            st.doc.as_ref().is_some_and(|d| {
                d.path.as_deref() == Some(path)
                    && sync::fingerprint_of(path).is_some_and(|fp| Some(fp) != d.fingerprint)
            })
        };
        if changed_on_disk {
            self.merge_from(Source::Disk(path.to_owned()), true);
            return false;
        }
        let result = {
            let mut st = self.state.borrow_mut();
            let Some(doc) = st.doc.as_mut() else {
                return false;
            };
            if doc.editor.is_read_only() {
                Err("this file is read-only".to_owned())
            } else {
                // Keep the version being replaced, in case it is ever needed again.
                if let Ok(old) = std::fs::read(path) {
                    let stamp = glib::DateTime::now_local()
                        .and_then(|d| d.format("%Y%m%d-%H%M%S"))
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    let _ = sync::backup(&data_root(), doc.editor.tree().id, &old, &stamp);
                }
                match file::save(doc.editor.document(), path) {
                    Ok(()) => {
                        doc.editor.mark_saved();
                        doc.fingerprint = sync::fingerprint_of(path);
                        doc.base = Some(doc.editor.tree().clone());
                        let _ = sync::store_base(&data_root(), doc.editor.tree());
                        let moved = doc.path.as_deref() != Some(path);
                        doc.path = Some(path.to_owned());
                        Ok(moved)
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
        };
        match result {
            Ok(moved) => {
                remember(path);
                if moved {
                    self.start_monitor();
                }
                self.update_title();
                true
            }
            Err(e) => {
                self.toast(&format!("Couldn't save: {e}"));
                false
            }
        }
    }

    // ---- Sync safety ----------------------------------------------------------------------

    /// Watches the open file, so changes saved by another device are merged in promptly.
    fn start_monitor(self: &Rc<Self>) {
        let mut st = self.state.borrow_mut();
        let Some(doc) = st.doc.as_mut() else { return };
        doc.monitor = None;
        let Some(path) = doc.path.clone() else { return };
        let Ok(monitor) = gio::File::for_path(&path)
            .monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        else {
            return;
        };
        let ui = Rc::downgrade(self);
        monitor.connect_changed(move |_, _, _, _| {
            let Some(ui) = ui.upgrade() else { return };
            // Sync tools write in several steps: wait until they have finished.
            if let Some(id) = ui.disk_check.borrow_mut().take() {
                id.remove();
            }
            let weak = Rc::downgrade(&ui);
            let id =
                glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.disk_check.borrow_mut().take();
                        ui.check_disk();
                    }
                });
            *ui.disk_check.borrow_mut() = Some(id);
        });
        doc.monitor = Some(monitor);
    }

    /// Merges in the file's changes if something else changed it.
    fn check_disk(self: &Rc<Self>) {
        if self.reviewing.get() {
            return;
        }
        let path = {
            let st = self.state.borrow();
            let Some(doc) = st.doc.as_ref() else { return };
            let Some(path) = doc.path.clone() else { return };
            match sync::fingerprint_of(&path) {
                Some(fp) if Some(&fp) != doc.fingerprint.as_ref() => path,
                _ => return,
            }
        };
        self.merge_from(Source::Disk(path), false);
    }

    /// Merges another version of the tree into the open one. Without conflicts this happens at
    /// once; otherwise the user reviews them first. With `then_save`, saves afterwards.
    fn merge_from(self: &Rc<Self>, source: Source, then_save: bool) {
        let path = match &source {
            Source::Disk(p) | Source::Copy(p) => p.clone(),
        };
        let theirs = match file::open(&path) {
            Ok(o) => o.document,
            Err(e) => {
                return self.toast(&format!("Couldn't read {}: {e}", display_name(&path)));
            }
        };
        let base = match &source {
            Source::Disk(_) => self
                .state
                .borrow()
                .doc
                .as_ref()
                .and_then(|d| d.base.clone()),
            Source::Copy(_) => self
                .state
                .borrow()
                .doc
                .as_ref()
                .and_then(|d| sync::base_for_copy(&data_root(), d.editor.tree(), &theirs.tree)),
        };
        let result = {
            let st = self.state.borrow();
            let Some(doc) = st.doc.as_ref() else { return };
            merge::merge(base.as_ref(), doc.editor.tree(), &theirs.tree)
        };
        let merged = match result {
            Ok(m) => m,
            Err(e) => {
                return self.toast(&format!(
                    "Couldn't merge {}: {}",
                    display_name(&path),
                    window_text(&e.to_string())
                ));
            }
        };
        if merged.conflicts.is_empty() {
            self.finish_merge(&source, base.as_ref(), theirs, merged.tree, then_save);
            return;
        }
        self.reviewing.set(true);
        let ui = Rc::downgrade(self);
        self.review_conflicts(&merged.tree, merged.conflicts, move |picks| {
            let Some(ui) = ui.upgrade() else { return };
            ui.reviewing.set(false);
            let Some(picks) = picks else {
                if then_save {
                    ui.toast("Not saved: the file has changes from another device to review first");
                }
                return;
            };
            let result = {
                let st = ui.state.borrow();
                let Some(doc) = st.doc.as_ref() else { return };
                merge::apply_picks(base.as_ref(), doc.editor.tree(), &theirs.tree, &picks)
            };
            match result {
                Ok(m) => ui.finish_merge(&source, base.as_ref(), theirs, m.tree, then_save),
                Err(e) => ui.toast(&format!("Couldn't merge: {e}")),
            }
        });
    }

    /// Applies a finished merge to the open tree.
    fn finish_merge(
        self: &Rc<Self>,
        source: &Source,
        _base: Option<&Tree>,
        theirs: bloodline_core::Document,
        merged: Tree,
        then_save: bool,
    ) {
        let applied = {
            let mut st = self.state.borrow_mut();
            let Some(doc) = st.doc.as_mut() else { return };
            let was_dirty = doc.editor.is_dirty();
            let unchanged = doc.editor.tree() == &merged;
            let media = merge::merge_media(doc.editor.document(), &theirs);
            let result = if unchanged {
                Ok(())
            } else {
                doc.editor.apply_merged(merged.clone(), media)
            };
            if let Source::Disk(path) = source {
                // The file's version is now part of the open tree.
                doc.fingerprint = sync::fingerprint_of(path);
                doc.base = Some(theirs.tree.clone());
                let _ = sync::store_base(&data_root(), &theirs.tree);
                if !was_dirty && doc.editor.tree() == &theirs.tree {
                    doc.editor.mark_saved();
                }
            }
            result.map(|()| !unchanged)
        };
        match applied {
            Err(e) => self.toast(&format!("Couldn't merge: {e}")),
            Ok(changed) => {
                if let Source::Copy(copy) = source {
                    let stashed = sync::stash_conflict_copy(&data_root(), merged.id, copy);
                    if crate::profiling() {
                        eprintln!("[profile] stash {copy:?} -> {stashed:?}");
                    }
                    if let Err(e) = stashed {
                        self.toast(&format!(
                            "Merged, but couldn't move the conflicting copy into backups: {e}"
                        ));
                    }
                    self.scan_conflict_copies();
                }
                if changed {
                    self.toast(match source {
                        Source::Disk(_) => "Updated with changes from another device",
                        Source::Copy(_) => "Merged the conflicting copy. Save to keep the result.",
                    });
                }
                self.refresh(None, true);
                if then_save && let Source::Disk(path) = source {
                    self.write_to(path);
                }
            }
        }
    }

    /// Shows the fields changed differently on both sides and lets the user pick per field.
    /// Calls `done` with the picks, or `None` if the user postpones.
    fn review_conflicts(
        self: &Rc<Self>,
        tree: &Tree,
        conflicts: Vec<Conflict>,
        done: impl FnOnce(Option<Vec<Conflict>>) + 'static,
    ) {
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let mut choices = Vec::new();
        for c in &conflicts {
            let (who, what, ours, theirs) = merge::describe(tree, c);
            let bx = gtk::Box::new(gtk::Orientation::Vertical, 6);
            bx.set_margin_top(10);
            bx.set_margin_bottom(10);
            bx.set_margin_start(12);
            bx.set_margin_end(12);
            let title = gtk::Label::builder()
                .label(format!("{who} · {what}"))
                .xalign(0.0)
                .wrap(true)
                .build();
            title.add_css_class("heading");
            let mine = gtk::CheckButton::with_label(&format!("This device: {ours}"));
            let other = gtk::CheckButton::with_label(&format!("Other device: {theirs}"));
            other.set_group(Some(&mine));
            mine.set_active(c.pick == Pick::Ours);
            other.set_active(c.pick == Pick::Theirs);
            bx.append(&title);
            bx.append(&mine);
            bx.append(&other);
            list.append(&bx);
            choices.push(other);
        }
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .propagate_natural_height(true)
            .max_content_height(380)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let dialog = adw::AlertDialog::new(
            Some("Changed on Two Devices"),
            Some(
                "These details were changed differently here and on another device. Choose which to keep.",
            ),
        );
        dialog.set_extra_child(Some(&scroll));
        dialog.add_responses(&[("later", "_Not Now"), ("merge", "_Merge")]);
        dialog.set_response_appearance("merge", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("merge"));
        dialog.set_close_response("later");
        dialog.choose(Some(&self.window), gio::Cancellable::NONE, move |r| {
            if r != "merge" {
                return done(None);
            }
            let picks = conflicts
                .into_iter()
                .zip(choices)
                .map(|(mut c, other)| {
                    c.pick = if other.is_active() {
                        Pick::Theirs
                    } else {
                        Pick::Ours
                    };
                    c
                })
                .collect();
            done(Some(picks));
        });
    }

    /// Shows a banner when a sync service left conflict copies beside the open file.
    fn scan_conflict_copies(self: &Rc<Self>) {
        let copies = self
            .state
            .borrow()
            .doc
            .as_ref()
            .and_then(|d| d.path.clone())
            .map(|p| sync::conflict_copies(&p))
            .unwrap_or_default();
        self.banner.set_title(&match copies.len() {
            0 => String::new(),
            1 => "Your sync service left a conflicting copy of this tree".to_owned(),
            n => format!("Your sync service left {n} conflicting copies of this tree"),
        });
        self.banner.set_revealed(!copies.is_empty());
    }

    /// Merges the oldest conflict copy into the open tree.
    fn merge_conflict_copy(self: &Rc<Self>) {
        let copy = self
            .state
            .borrow()
            .doc
            .as_ref()
            .and_then(|d| d.path.clone())
            .and_then(|p| sync::conflict_copies(&p).into_iter().next());
        if let Some(copy) = copy {
            self.merge_from(Source::Copy(copy), false);
        }
    }

    /// Opens the folder of automatic backups for the open tree.
    fn show_backups(self: &Rc<Self>) {
        let Some(id) = self.with_tree(|t| t.id) else {
            return;
        };
        let dir = sync::backups_dir(&data_root(), id);
        let _ = std::fs::create_dir_all(&dir);
        gtk::FileLauncher::new(Some(&gio::File::for_path(&dir))).launch(
            Some(&self.window),
            gio::Cancellable::NONE,
            |_| {},
        );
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
        let steps: Vec<&str> = script
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        for (i, step) in steps.iter().enumerate() {
            let (cmd, arg) = step.split_once('=').unwrap_or((step, ""));
            match cmd {
                "wait" => {
                    // Run the remaining steps later.
                    let rest = steps[i + 1..].join(";");
                    let ui = Rc::downgrade(self);
                    let ms = arg.parse().unwrap_or(500);
                    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
                        if let Some(ui) = ui.upgrade() {
                            ui.run_script(&rest);
                        }
                    });
                    return;
                }
                "save" => self.save(None::<fn(&Rc<Ui>)>),
                "dump" => {
                    // Print the focused person's name, for checking merges.
                    let name = self.focus().and_then(|f| {
                        self.with_tree(|t| t.person(f).map(|p| p.display_name()))
                            .flatten()
                    });
                    eprintln!("[dump] focus: {}", name.unwrap_or_default());
                }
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
                "mergecopy" => self.merge_conflict_copy(),
                "calendar" => self.calendar_split.set_show_sidebar(true),
                "picker" => {
                    crate::dialogs::pick_person(self, "Choose a Partner", Vec::new(), |_, _| {})
                }
                "fields" => crate::dialogs::manage_fields(self),
                "addfield" => {
                    let label = arg.to_owned();
                    self.edit(true, |e| e.add_field(label));
                }
                "attach" => {
                    if let (Some(id), Ok(bytes)) = (self.focus(), std::fs::read(arg)) {
                        let name = Path::new(arg)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        self.edit(true, |e| {
                            e.attach_file(id, name, "application/pdf".into(), bytes)
                        });
                    }
                }
                // Tree options, through their rows: `names=2`, `colourby=1`, `surnamefirst`.
                "names" => self.display.names.set_selected(arg.parse().unwrap_or(0)),
                "colourby" => self
                    .display
                    .colour_by
                    .set_selected(arg.parse().unwrap_or(0)),
                "surnamefirst" => self.display.surname_first.set_active(true),
                "nicknames" => self.display.nicknames.set_active(true),
                // Words labels from the focused person's point of view ("This Is Me").
                "me" => {
                    if let Some(id) = self.focus() {
                        self.edit_settings(|s| s.me = Some(id));
                    }
                }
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

/// Lower-cases the first letter of an error so it reads well after a colon.
fn window_text(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_lowercase().chain(c).collect())
        .unwrap_or_default()
}
