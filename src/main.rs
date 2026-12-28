mod appearance;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;
mod conflicts;
mod console;
mod database;
mod debugger;
mod editor;
mod feedback;
#[cfg(test)]
mod gui_test;
mod history;
mod intelligence;
mod mascot;
mod palette;
mod pixel;
mod pokemon;
mod preferences;
mod python_tools;
mod sidebar;
mod split;
mod ssh;
mod terminal;
mod ui;
mod vcs;
mod vim;

use appearance::{Appearance, Preferences};
use console::Console;
use editor::Document;
use rebase_against_the_machine as workspace;
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{
    cell::{Cell, RefCell},
    env,
    path::{Path, PathBuf},
    rc::Rc,
};
use ui::*;

const APP_NAME: &str = "Rebase Against the Machine";
const APP_ID: &str = "io.rebaseagainstthemachine.Editor";

fn application() -> gtk::Application {
    gio::resources_register_include!("icons.gresource").expect("Cannot load application icon");
    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    if cfg!(test) {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    gtk::Application::builder()
        .application_id(APP_ID)
        .flags(flags)
        .build()
}

// Window-level callbacks follow the active project. Project-specific callbacks
// keep their original workbench so late results cannot target a different root.
#[derive(Default)]
struct ProjectWindow {
    current: RefCell<Option<Rc<Workbench>>>,
}

struct Workbench {
    window: glib::WeakRef<gtk::ApplicationWindow>,
    logo: gtk::Image,
    empty_logo: gtk::Image,
    overlay: gtk::Overlay,
    badge_position: Cell<usize>,
    avatar_click: Cell<usize>,
    status_icon: gtk::Image,
    root: PathBuf,
    sidebar: sidebar::Sidebar,
    stack: gtk::Stack,
    editors: gtk::Paned,
    pinned: RefCell<Option<Rc<Document>>>,
    tabs: gtk::Box,
    docs: RefCell<Vec<Rc<Document>>>,
    current: RefCell<Option<Rc<Document>>>,
    appearance: Rc<Appearance>,
    split: gtk::Paned,
    footer: gtk::Box,
    breadcrumb: gtk::Label,
    find: gtk::SearchEntry,
    position: gtk::Label,
    status: gtk::Label,
    target: gtk::Label,
    console: Rc<Console>,
    terminal: Rc<terminal::Terminal>,
    ssh_target: RefCell<Option<(String, String)>>,
    debugger: Rc<debugger::Debugger>,
    interpreter: gtk::Label,
    branding: gtk::Box,
    config: gtk::Box,
    tools: gtk::Box,
    manage: gtk::Button,
    compact: Cell<bool>,
}

fn main() -> glib::ExitCode {
    let explicit = env::args_os().nth(1);
    let path = explicit.as_ref().map(PathBuf::from).unwrap_or_else(|| {
        let cwd = env::current_dir().expect("Cannot access the current directory");
        let demo = cwd.join("examples/stargazer");
        if cwd == Path::new(env!("CARGO_MANIFEST_DIR")) && demo.join("main.py").is_file() {
            demo
        } else {
            cwd
        }
    });
    let path = match path.canonicalize() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            return glib::ExitCode::FAILURE;
        }
    };
    glib::set_application_name(APP_NAME);
    let app = application();
    let projects = ProjectWindow::attach(&app);
    let mut args = vec![env::args_os().next().unwrap()];
    if explicit.is_some() {
        args.push(path.clone().into_os_string());
    }
    app.connect_activate(move |app| {
        let current = projects.current.borrow().clone();
        if let Some(ide) = current {
            if let Some(window) = ide.window.upgrade() {
                window.present();
            }
        } else {
            app.open(&[gio::File::for_path(&path)], "");
        }
    });
    app.run_with_args_os(&args)
}

impl ProjectWindow {
    fn attach(app: &gtk::Application) -> Rc<Self> {
        let projects = Rc::new(Self::default());
        app.connect_open(glib::clone!(
            #[strong]
            projects,
            move |app, files, _| {
                let Some(path) = files
                    .first()
                    .and_then(gio::File::path)
                    .and_then(|path| path.canonicalize().ok())
                else {
                    return;
                };
                let current = projects.current.borrow().clone();
                if let Some(ide) = current {
                    projects.switch(&ide, path);
                } else {
                    let config = glib::user_config_dir()
                        .join(env!("CARGO_PKG_NAME"))
                        .join("appearance.json");
                    projects.start(
                        app,
                        &path,
                        Appearance::new(config, appearance::gnome_settings(None)),
                    );
                }
            }
        ));
        projects
    }

    fn start(
        self: &Rc<Self>,
        app: &gtk::Application,
        path: &Path,
        appearance: Rc<Appearance>,
    ) -> Rc<Workbench> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .default_width(1280)
            .default_height(840)
            .titlebar(&gtk::WindowHandle::new())
            .build();
        window.add_css_class("workbench");
        Workbench::actions(self, app, &window);
        self.bind_search_shortcut(&window);
        window.connect_realize(glib::clone!(
            #[weak(rename_to = projects)]
            self,
            move |window| {
                if let Some(ide) = projects.current.borrow().as_ref() {
                    ide.apply_layout(&ide.appearance.prefs.borrow());
                }
                if let Some(surface) = window.surface() {
                    surface.connect_layout(glib::clone!(
                        #[weak]
                        projects,
                        move |_, width, _| {
                            if let Some(ide) = projects.current.borrow().as_ref() {
                                ide.resize(width);
                            }
                        }
                    ));
                }
            }
        ));
        window.connect_close_request(glib::clone!(
            #[strong(rename_to = projects)]
            self,
            move |_| {
                let ide = projects.current.borrow().clone().unwrap();
                ide.request_close(None)
            }
        ));
        window.connect_focus_widget_notify(glib::clone!(
            #[strong(rename_to = projects)]
            self,
            move |window| {
                let Some(ide) = projects.current.borrow().clone() else {
                    return;
                };
                if ide.pinned.borrow().is_none() {
                    return;
                }
                let Some(focus) = gtk::prelude::GtkWindowExt::focus(window) else {
                    return;
                };
                let focused = ide
                    .docs
                    .borrow()
                    .iter()
                    .find(|doc| doc.view == focus)
                    .cloned();
                if let Some(doc) = focused
                    && !ide.active().is_some_and(|d| Rc::ptr_eq(&d, &doc))
                {
                    ide.activate(doc);
                }
            }
        ));
        let ide = Workbench::load(&window, path, appearance);
        self.current.replace(Some(ide.clone()));
        window.present();
        ide
    }

    fn switch(self: &Rc<Self>, ide: &Rc<Workbench>, path: PathBuf) {
        let Some(window) = ide.window.upgrade() else {
            return;
        };
        window.present();
        let children: Vec<_> = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .filter(|w| w.is_visible() && w.transient_for().as_ref() == Some(window.upcast_ref()))
            .collect();
        if let Some(dialog) = children.iter().find(|w| w.is_modal()) {
            dialog.present();
            return;
        }
        if path == ide.root {
            return;
        }
        if path.is_file() && path.starts_with(&ide.root) {
            ide.open_file(&path);
            return;
        }
        if ide.docs.borrow().iter().any(|d| !d.view.is_editable()) {
            return ide.message(
                "Cannot switch projects",
                "Wait for staging to finish, then try again.",
            );
        }
        let projects = self.clone();
        ide.confirm_changes(
            None,
            "Save changes before switching projects?",
            move |ide| {
                let check = if path.is_dir() {
                    std::fs::read_dir(&path).map(drop)
                } else {
                    workspace::read_text(&path).map(drop)
                };
                if let Err(error) = check {
                    return ide.message("Cannot open project", &error.to_string());
                }
                ide.stop_processes();
                for child in children {
                    child.close();
                }
                ide.window.set(None);
                let next = Workbench::load(&window, &path, ide.appearance.clone());
                next.resize(window.width());
                projects.current.replace(Some(next));
                window.present();
            },
        );
    }
}

impl Workbench {
    fn load(window: &gtk::ApplicationWindow, path: &Path, appearance: Rc<Appearance>) -> Rc<Self> {
        let (root, first) = if path.is_dir() {
            let main = path.join("main.py");
            (path.to_owned(), main.is_file().then_some(main))
        } else {
            (path.parent().unwrap().to_owned(), Some(path.to_owned()))
        };
        window.set_title(Some(&format!("{} — {APP_NAME}", name(&root))));
        let ide = Rc::new(Self {
            window: window.downgrade(),
            logo: gtk::Image::builder().pixel_size(32).build(),
            empty_logo: gtk::Image::builder().pixel_size(64).build(),
            overlay: gtk::Overlay::new(),
            badge_position: Cell::default(),
            avatar_click: Cell::default(),
            status_icon: icon("check", 14),
            root,
            sidebar: sidebar::Sidebar::new(),
            tabs: row(0),
            stack: gtk::Stack::new(),
            editors: gtk::Paned::new(gtk::Orientation::Horizontal),
            pinned: RefCell::default(),
            docs: RefCell::default(),
            current: RefCell::default(),
            appearance,
            split: gtk::Paned::new(gtk::Orientation::Horizontal),
            footer: row(16),
            breadcrumb: flexible("", "crumb"),
            find: gtk::SearchEntry::builder()
                .placeholder_text("Find in file  ·  Enter for next")
                .visible(false)
                .build(),
            status: flexible("Ready", "muted"),
            position: label("", "muted"),
            target: label("Current file", "target"),
            console: Console::new(),
            terminal: terminal::Terminal::new(),
            ssh_target: RefCell::default(),
            debugger: debugger::Debugger::new(),
            interpreter: label("", "muted"),
            branding: row(6),
            config: row(6),
            tools: row(6),
            manage: gtk::Button::builder()
                .tooltip_text("Python environment and packages")
                .action_name("win.environment")
                .build(),
            compact: Cell::new(false),
        });
        ide.layout(window);
        ide.appearance.register(&ide);
        ide.show_project();
        if let Some(first) = first {
            ide.open_file(&first);
        }
        ide.refresh_actions();
        ide
    }

    fn apply_layout(self: &Rc<Self>, prefs: &Preferences) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        self.reset_avatar();
        if !prefs.event_animations {
            feedback::clear(&self.status_icon);
        }
        if prefs.pixel_art {
            let sprite = |size| pixel::mascot(prefs.mascot.icon_name(), prefs.active_icon(), size);
            self.logo
                .set_paintable(Some(&sprite(self.logo.pixel_size())));
            self.empty_logo
                .set_paintable(Some(&sprite(self.empty_logo.pixel_size())));
            window.set_icon_name(None);
            Self::set_surface_icon(&window, &sprite(128));
        } else if let Some(texture) = prefs.active_icon() {
            self.logo.set_paintable(Some(texture));
            self.empty_logo.set_paintable(Some(texture));
            window.set_icon_name(None);
            Self::set_surface_icon(&window, texture);
        } else {
            let icon = Some(prefs.mascot.icon_name());
            window.set_icon_name(icon);
            self.logo.set_icon_name(icon);
            self.empty_logo.set_icon_name(icon);
        }
        if prefs.compact {
            window.add_css_class("compact");
        } else {
            window.remove_css_class("compact");
        }
        self.breadcrumb.set_visible(prefs.breadcrumbs);
        self.footer.set_visible(prefs.status_bar);
        for doc in self.docs.borrow().iter() {
            self.configure_vim(doc, prefs.vim);
            doc.queue_merge_update();
        }
        if let Some(doc) = self.active() {
            self.position.set_text(&doc.position());
        }
        self.split.set_direction(if prefs.sidebar_right {
            gtk::TextDirection::Rtl
        } else {
            gtk::TextDirection::Ltr
        });
    }

    fn set_surface_icon(window: &gtk::ApplicationWindow, texture: &gtk::gdk::Texture) {
        if let Some(surface) = window.surface().and_downcast::<gtk::gdk::Toplevel>() {
            surface.set_icon_list(std::slice::from_ref(texture));
        }
    }

    fn layout(self: &Rc<Self>, window: &gtk::ApplicationWindow) {
        let header = row(6);
        header.add_css_class("header");
        header.append(&palette::tools_menu());
        header.append(&self.avatar_button(&self.logo));
        self.branding.append(&label(APP_NAME, "brand"));
        self.branding
            .append(&gtk::Separator::new(gtk::Orientation::Vertical));
        header.append(&self.branding);
        let project = action("project", "Open project  ·  Ctrl+O", "win.open");
        let project_name = row(8);
        project_name.append(&icon("folder", 17));
        let title = label(&name(&self.root), "strong");
        title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        title.set_max_width_chars(23);
        project_name.append(&title);
        project_name.append(&icon("down", 14));
        project.set_child(Some(&project_name));
        header.append(&project);
        header.append(&action("save", "Save  ·  Ctrl+S", "win.save"));
        header.append(&flexible("", "spacer"));
        self.target.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        self.target.set_max_width_chars(20);
        self.config.append(&icon("python", 18));
        self.config.append(&self.target);
        header.append(&self.config);
        let run = action("play", "Run current Python file  ·  Shift+F10", "win.run");
        let run_label = row(6);
        run_label.append(&icon("play", 15));
        run_label.append(&label("Run", "strong"));
        run.set_child(Some(&run_label));
        run.add_css_class("run");
        header.append(&run);
        header.append(&action("debug", "Debug file  ·  Shift+F9", "win.debug"));
        header.append(&action("stop", "Stop  ·  Ctrl+F2", "win.stop"));
        header.append(&action(
            "test",
            "Run unit tests  ·  Ctrl+Shift+F10",
            "win.tests",
        ));
        self.tools
            .append(&gtk::Separator::new(gtk::Orientation::Vertical));
        self.tools.append(&action(
            "search",
            "Search Everywhere  ·  Double Shift",
            "win.everywhere",
        ));
        header.append(&self.tools);
        header.append(&gtk::WindowControls::new(gtk::PackType::End));
        let handle = window
            .titlebar()
            .and_downcast::<gtk::WindowHandle>()
            .unwrap();
        handle.set_child(Some(&header));

        let body = column(0);
        let middle = row(0);
        let rail = column(6);
        rail.add_css_class("rail");
        rail.append(&self.sidebar.project);
        rail.append(&self.sidebar.search);
        rail.append(&self.sidebar.outline);
        rail.append(&action(
            "git",
            "Git changes & history  ·  Ctrl+K",
            "win.git",
        ));
        rail.append(&self.sidebar.conflicts);
        let spacer = column(0);
        spacer.set_vexpand(true);
        rail.append(&spacer);
        rail.append(&action("output", "Run console  ·  Alt+4", "win.console"));
        rail.append(&action("console", "Terminal  ·  Alt+F12", "win.terminal"));
        rail.append(&action(
            "settings",
            "Appearance & layout  ·  Ctrl+,",
            "win.preferences",
        ));
        rail.append(&action("help", "Keyboard shortcuts  ·  F1", "win.help"));
        middle.append(&rail);
        let split = self.split.clone();
        split.set_start_child(Some(&self.sidebar.panel));
        split.set_resize_start_child(false);
        split.set_position(255);
        split.set_hexpand(true);
        middle.append(&split);
        let right = gtk::Paned::new(gtk::Orientation::Vertical);
        split.set_end_child(Some(&right));
        let editor = column(0);
        let tabbar = scroll(&self.tabs);
        tabbar.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        tabbar.set_vexpand(false);
        tabbar.add_css_class("tabbar");
        let tabstrip = row(0);
        tabstrip.add_css_class("tabbar");
        tabstrip.append(&tabbar);
        tabstrip.append(&action(
            "split",
            "Split or join editors  ·  Ctrl+Alt+S",
            "win.split",
        ));
        editor.append(&tabstrip);
        editor.append(&self.breadcrumb);
        editor.append(&self.find);
        self.find.connect_search_changed(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            move |_| ide.find_match(false)
        ));
        self.find.connect_activate(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            move |_| ide.find_match(true)
        ));
        self.find.connect_stop_search(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            move |_| ide.hide_find()
        ));
        self.stack.set_vexpand(true);
        let empty = column(16);
        empty.set_halign(gtk::Align::Center);
        empty.set_valign(gtk::Align::Center);
        empty.append(&self.avatar_button(&self.empty_logo));
        empty.append(&label("Open a file from the project", "brand"));
        for (text, action) in [
            ("New file     Ctrl+N", "win.new"),
            ("Open project     Ctrl+O", "win.open"),
        ] {
            let button = gtk::Button::with_label(text);
            button.set_action_name(Some(action));
            empty.append(&button);
        }
        self.stack.add_named(&empty, Some("empty"));
        self.editors.set_start_child(Some(&self.stack));
        self.editors.set_wide_handle(true);
        self.editors.add_css_class("editor-split");
        editor.append(&self.editors);
        right.set_start_child(Some(&editor));
        let dock = column(0);
        dock.set_visible(false);
        dock.set_size_request(-1, 195);
        for (panel, other) in [
            (&self.console.panel, &self.terminal.panel),
            (&self.terminal.panel, &self.console.panel),
        ] {
            panel.set_visible(false);
            dock.append(panel);
            panel.connect_visible_notify(glib::clone!(
                #[weak]
                dock,
                #[weak]
                other,
                move |panel| {
                    if panel.get_visible() {
                        other.set_visible(false);
                    }
                    dock.set_visible(panel.get_visible() || other.get_visible());
                }
            ));
        }
        right.set_end_child(Some(&dock));
        right.set_resize_end_child(false);
        right.set_shrink_end_child(false);
        body.append(&middle);
        let bottom = self.footer.clone();
        bottom.add_css_class("footer");
        bottom.append(&self.status_icon);
        bottom.append(&self.status);
        bottom.append(&self.position);
        let environment = row(8);
        environment.append(&icon("python", 15));
        let interpreter = if workspace::python(&self.root).is_absolute() {
            "Python  (.venv)"
        } else {
            "Python 3"
        };
        self.interpreter.set_text(interpreter);
        environment.append(&self.interpreter);
        self.manage.set_child(Some(&environment));
        bottom.append(&self.manage);
        body.append(&bottom);
        self.overlay.set_child(Some(&body));
        window.set_child(Some(&self.overlay));
    }

    fn resize(self: &Rc<Self>, width: i32) {
        self.manage.set_visible(width >= 550);
        self.branding.set_visible(width >= 1090);
        let narrow = width < 800;
        if self.compact.replace(narrow) == narrow {
            return;
        }
        self.config.set_visible(!narrow);
        self.tools.set_visible(!narrow);
        for doc in self.docs.borrow().iter() {
            self.appearance.wrap_view(&doc.view, narrow);
        }
        self.split.set_position(if narrow { 190 } else { 255 });
        if narrow && self.sidebar.panel.is_visible() && self.active().is_some() {
            self.sidebar.hide();
        } else if !narrow {
            self.show_project();
        }
    }

    fn actions(
        projects: &Rc<ProjectWindow>,
        app: &gtk::Application,
        window: &gtk::ApplicationWindow,
    ) {
        let add = |name: &str, keys: &[&str], handler: fn(&Rc<Self>)| {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(
                #[weak]
                projects,
                move |_, _| {
                    let current = projects.current.borrow().clone();
                    if let Some(ide) = current {
                        handler(&ide);
                    }
                }
            ));
            window.add_action(&action);
            app.set_accels_for_action(&format!("win.{name}"), keys);
        };
        add("open", &["<Ctrl>o"], Self::choose_project);
        add("preferences", &["<Ctrl>comma"], Self::preferences);
        add(
            "zoom-in",
            &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"],
            |ide| ide.zoom(1),
        );
        add("zoom-out", &["<Ctrl>minus", "<Ctrl>KP_Subtract"], |ide| {
            ide.zoom(-1)
        });
        add("zoom-reset", &["<Ctrl>0"], |ide| ide.zoom(0));
        add("new", &["<Ctrl>n"], Self::new_file);
        add("save", &["<Ctrl>s"], |ide| {
            if let Some(doc) = ide.active() {
                ide.save_explicit(&doc);
            }
        });
        add("save-all", &["<Ctrl><Shift>s"], |ide| {
            if ide.docs.borrow().iter().any(|doc| doc.dirty()) {
                ide.status_feedback(ide.save_all());
            }
        });
        add("close", &["<Ctrl>w"], |ide| {
            if let Some(doc) = ide.active() {
                ide.request_close(Some(doc));
            }
        });
        add("quit", &["<Ctrl>q"], |ide| {
            ide.window.upgrade().unwrap().close()
        });
        add("run", &["<Shift>F10", "F5"], |ide| ide.run(false));
        add("tests", &["<Ctrl><Shift>F10"], |ide| ide.run(true));
        add("stop", &["<Ctrl>F2"], |ide| {
            if ide.debugger.running() {
                ide.debugger.stop();
            } else {
                ide.console.stop();
            }
            ide.refresh_actions();
        });
        add("terminal", &["<Alt>F12"], |ide| {
            if ide.terminal.panel.get_visible() {
                ide.terminal.panel.set_visible(false);
                if let Some(doc) = ide.active() {
                    doc.view.grab_focus();
                }
            } else {
                ide.terminal.panel.set_visible(true);
                ide.terminal.show(&ide.root);
            }
        });
        add("everywhere", &["<Ctrl><Shift>p"], |ide| {
            ide.search_everywhere(false)
        });
        add("split", &["<Ctrl><Alt>s"], Self::toggle_split);
        add("history", &["<Ctrl><Alt>h"], Self::local_history);
        add("git", &["<Ctrl>k"], Self::show_git);
        add("definition", &["<Ctrl>b", "F12"], Self::definition);
        add("usages", &["<Alt>F7"], Self::usages);
        add("rename", &["<Shift>F6"], Self::rename_symbol);
        add("complete", &["<Ctrl>space"], Self::complete_python);
        add("debug", &["<Shift>F9"], Self::debug_file);
        add("breakpoint", &["<Ctrl>F8"], Self::toggle_breakpoint);
        add("format", &["<Ctrl><Alt>l"], Self::format_python);
        add("lint", &["<Ctrl><Alt>i"], Self::lint_python);
        add("pytest", &[], Self::pytest_all);
        add("pytest-here", &["<Alt><Shift>F10"], Self::pytest_here);
        add("environment", &[], Self::python_environment);
        add("database", &[], Self::database);
        add("ssh", &[], Self::ssh);
        add("docker", &[], Self::docker);
        add("console", &["<Alt>4"], |ide| {
            ide.console
                .panel
                .set_visible(!ide.console.panel.is_visible())
        });
        add("project", &["<Alt>1"], |ide| ide.toggle_side("Project"));
        add("refresh", &[], |ide| {
            if ide.sidebar.is_conflicts() {
                ide.show_conflicts();
            } else {
                ide.show_project();
            }
        });
        add("conflicts", &["<Alt>9"], |ide| ide.toggle_side("Conflicts"));
        add("search", &["<Ctrl><Shift>f"], |ide| {
            ide.toggle_side("Search")
        });
        add("outline", &["<Alt>7"], |ide| ide.toggle_side("Structure"));
        add("find", &["<Ctrl>f"], |ide| {
            ide.find.set_visible(true);
            ide.find.grab_focus();
            ide.find.select_region(0, -1);
        });
        add("help", &["F1", "<Ctrl>question"], |ide| {
            ide.search_everywhere(true)
        });
    }

    fn active(&self) -> Option<Rc<Document>> {
        self.current.borrow().clone()
    }

    fn refresh_actions(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let active = self.active();
        let python = active
            .as_ref()
            .is_some_and(|doc| doc.path.extension().is_some_and(|ext| ext == "py"));
        let running = self.console.running();
        let debugging = self.debugger.running();
        let source = python
            || active
                .as_ref()
                .is_some_and(|doc| doc.path.extension().is_some_and(|ext| ext == "pyi"));
        for (name, enabled) in [
            ("run", python && !running && !debugging),
            ("debug", python && !running),
            ("docker", python && !running && !debugging),
            ("breakpoint", python),
            ("pytest", !running && !debugging),
            ("pytest-here", python && !running && !debugging),
            ("lint", source && !running && !debugging),
            ("format", source && !running && !debugging),
            ("environment", !running && !debugging),
            ("history", active.is_some()),
            ("split", active.is_some()),
            ("definition", source),
            ("usages", source),
            ("rename", source),
            ("complete", active.is_some()),
            ("tests", !running && !debugging),
            ("stop", running || debugging),
            ("save", active.is_some()),
            ("save-all", active.is_some()),
            ("find", active.is_some()),
        ] {
            window
                .lookup_action(name)
                .unwrap()
                .downcast::<gio::SimpleAction>()
                .unwrap()
                .set_enabled(enabled);
        }
    }

    fn message(&self, title: &str, detail: &str) {
        gtk::AlertDialog::builder()
            .message(title)
            .detail(detail)
            .build()
            .show(self.window.upgrade().as_ref());
    }

    fn open_file(self: &Rc<Self>, path: &Path) {
        self.open_document(path, None);
    }

    fn open_document(self: &Rc<Self>, path: &Path, snapshot: Option<workspace::merge::Conflict>) {
        let path = match path.canonicalize() {
            Ok(path) if path.starts_with(&self.root) => path,
            _ => return self.message("Cannot open file", "Choose a file inside this project."),
        };
        let existing = self
            .docs
            .borrow()
            .iter()
            .find(|doc| doc.path == path)
            .cloned();
        if let Some(doc) = existing {
            self.activate(doc.clone());
            if let Some(snapshot) = snapshot {
                self.show_merge(&doc, snapshot);
            }
            return;
        }
        let text = match workspace::read_text(&path) {
            Ok(text) => text,
            Err(error) => return self.message("Cannot open file", &error.to_string()),
        };
        // Only probe Git for marker-bearing files. Example markers in ordinary
        // documents must not open the resolver without an unmerged index entry.
        let snapshot = snapshot.or_else(|| {
            if !text.contains("<<<<<<<") {
                return None;
            }
            let relative = path.strip_prefix(&self.root).ok()?.to_str()?;
            workspace::merge::inspect(&self.root, relative)
                .ok()
                .filter(|s| !s.blocks.is_empty())
        });
        let doc = Document::new(path, text);
        self.appearance.style_view(&doc.view);
        self.appearance.wrap_view(&doc.view, self.compact.get());
        self.attach_intelligence(&doc);
        self.attach_debugger(&doc);
        self.configure_vim(&doc, self.appearance.prefs.borrow().vim);
        doc.view.connect_editable_notify(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |_| ide.configure_vim(&doc, ide.appearance.prefs.borrow().vim)
        ));
        doc.view.set_extra_menu(Some(&palette::editor_menu()));
        doc.select.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |_| ide.activate(doc)
        ));
        doc.close.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |_| {
                ide.request_close(Some(doc));
            }
        ));
        doc.buffer.connect_cursor_position_notify(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |_| {
                if ide.active().is_some_and(|active| Rc::ptr_eq(&active, &doc)) {
                    ide.position.set_text(&doc.position());
                }
            }
        ));
        self.tabs.append(&doc.tab);
        self.stack.add_child(&doc.page);
        self.docs.borrow_mut().push(doc.clone());
        self.activate(doc.clone());
        if let Some(snapshot) = snapshot {
            self.show_merge(&doc, snapshot);
        }
    }

    fn activate(self: &Rc<Self>, doc: Rc<Document>) {
        if self.find.get_visible() {
            self.hide_find();
        }
        if let Some(previous) = self.current.replace(Some(doc.clone())) {
            previous.tab.remove_css_class("selected");
        }
        doc.tab.add_css_class("selected");
        if !self.is_pinned(&doc) {
            self.stack.set_visible_child(&doc.page);
        }
        self.target.set_text(&name(&doc.path));
        self.position.set_text(&doc.position());
        let relative = doc.path.strip_prefix(&self.root).unwrap();
        self.breadcrumb.set_text(&format!(
            "{}   ›   {}",
            name(&self.root),
            relative.to_string_lossy().replace('/', "   ›   ")
        ));
        self.status.set_text("Ready");
        self.refresh_actions();
        self.sync_side();
        if self.compact.get() && self.sidebar.panel.is_visible() {
            self.sidebar.hide();
        }
        doc.view.grab_focus();
    }

    fn hide_find(&self) {
        self.find.set_visible(false);
        self.find.set_text("");
        if let Some(doc) = self.active() {
            doc.search.settings().set_search_text(None);
            doc.view.grab_focus();
        }
    }

    fn find_match(&self, next: bool) {
        if let Some(doc) = self.active() {
            let found = doc.find(&self.find.text(), next);
            self.status
                .set_text(if found || self.find.text().is_empty() {
                    "Ready"
                } else {
                    "No matches"
                });
        }
    }

    fn save_all(&self) -> bool {
        self.docs
            .borrow()
            .iter()
            .filter(|d| d.dirty())
            .all(|d| self.save(d))
    }

    fn save_explicit(&self, doc: &Document) -> bool {
        let dirty = doc.dirty();
        let ok = self.save(doc);
        if dirty || !ok {
            self.status_feedback(ok);
        }
        ok
    }

    fn save(&self, doc: &Document) -> bool {
        let previous = doc.dirty().then(|| doc.saved_text());
        match doc.save() {
            Ok(_) => {
                self.status.set_text(&format!("Saved {}", name(&doc.path)));
                if let Some(text) = previous {
                    self.remember(doc, &text);
                }
                true
            }
            Err(error) => {
                self.message("Cannot save file", &error.to_string());
                false
            }
        }
    }

    fn request_close(self: &Rc<Self>, doc: Option<Rc<Document>>) -> glib::Propagation {
        if doc.is_none() && !self.docs.borrow().iter().any(|d| d.dirty()) {
            self.stop_processes();
            return glib::Propagation::Proceed;
        }
        self.confirm_changes(doc.clone(), "Save changes before closing?", move |ide| {
            if let Some(doc) = doc {
                ide.remove(&doc);
            } else {
                ide.stop_processes();
                if let Some(window) = ide.window.upgrade() {
                    window.destroy();
                }
            }
        });
        glib::Propagation::Stop
    }

    fn confirm_changes(
        self: &Rc<Self>,
        doc: Option<Rc<Document>>,
        message: &str,
        proceed: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        let files = match doc {
            Some(doc) => vec![doc],
            None => self.docs.borrow().clone(),
        };
        let dirty: Vec<_> = files.into_iter().filter(|d| d.dirty()).collect();
        if dirty.is_empty() {
            return proceed(self);
        }
        let names = dirty
            .iter()
            .map(|d| name(&d.path))
            .collect::<Vec<_>>()
            .join(", ");
        let dialog = gtk::AlertDialog::builder()
            .message(message)
            .detail(names)
            .buttons(["Cancel", "Discard", "Save"])
            .cancel_button(0)
            .default_button(2)
            .build();
        dialog.choose(
            self.window.upgrade().as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ide)]
                self,
                move |answer| {
                    match answer {
                        Ok(1) => (),
                        Ok(2) if dirty.iter().all(|d| ide.save(d)) => (),
                        _ => return,
                    }
                    proceed(&ide);
                }
            ),
        );
    }

    fn remove(self: &Rc<Self>, doc: &Document) {
        if self.is_pinned(doc) {
            self.join_editors();
        }
        self.tabs.remove(&doc.tab);
        self.stack.remove(&doc.page);
        self.docs
            .borrow_mut()
            .retain(|other| other.path != doc.path);
        if self.docs.borrow().len() == 1 && self.pinned.borrow().is_some() {
            self.join_editors();
            if let Some(last) = self.docs.borrow().first() {
                self.stack.set_visible_child(&last.page);
            }
        }
        if self.active().is_some_and(|d| d.path == doc.path) {
            self.current.take();
            let docs = self.docs.borrow();
            let next = docs.iter().rev().find(|d| !self.is_pinned(d)).cloned();
            drop(docs);
            if let Some(next) = next {
                self.activate(next);
            } else {
                self.hide_find();
                self.stack.set_visible_child_name("empty");
                self.position.set_text("");
                self.target.set_text("Current file");
                self.breadcrumb.set_text("");
                self.sync_side();
                self.refresh_actions();
            }
        }
    }

    fn stop_processes(&self) {
        self.console.stop();
        self.terminal.stop();
        self.debugger.stop();
    }

    fn run(self: &Rc<Self>, tests: bool) {
        if self.console.running() || !self.save_all() {
            return;
        }
        let file = if tests {
            None
        } else {
            let Some(doc) = self.active() else { return };
            Some(doc.path.clone())
        };
        self.console.start(
            self,
            file.as_deref(),
            glib::clone!(
                #[weak(rename_to = ide)]
                self,
                move || ide.refresh_actions()
            ),
        );
        self.refresh_actions();
    }
}
