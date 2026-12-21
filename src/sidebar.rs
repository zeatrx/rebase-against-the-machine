use crate::{Workbench, ui::*, workspace};
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
};

pub struct Sidebar {
    pub panel: gtk::Box,
    pub project: gtk::Button,
    pub search: gtk::Button,
    pub outline: gtk::Button,
    pub conflicts: gtk::Button,
    heading: gtk::Label,
    pub contents: gtk::Box,
    expanded: RefCell<HashSet<PathBuf>>,
    files: RefCell<Vec<(PathBuf, gtk::Button)>>,
    generation: Cell<u64>,
}

impl Sidebar {
    pub fn new() -> Self {
        let panel = column(0);
        panel.add_css_class("sidebar");
        let bar = row(3);
        bar.add_css_class("bar");
        let heading = flexible("Project", "strong");
        bar.append(&heading);
        bar.append(&action("add", "New file  ·  Ctrl+N", "win.new"));
        bar.append(&action(
            "refresh",
            "Refresh files or conflicts",
            "win.refresh",
        ));
        panel.append(&bar);
        let contents = column(1);
        contents.add_css_class("tree");
        let pane = scroll(&contents);
        pane.set_hscrollbar_policy(gtk::PolicyType::Never);
        panel.append(&pane);
        Self {
            panel,
            heading,
            contents,
            project: action("project", "Project  ·  Alt+1", "win.project"),
            search: action("search", "Search project  ·  Ctrl+Shift+F", "win.search"),
            outline: action("outline", "File structure  ·  Alt+7", "win.outline"),
            conflicts: action("merge", "Git conflicts  ·  Alt+9", "win.conflicts"),
            expanded: RefCell::default(),
            files: RefCell::default(),
            generation: Cell::new(0),
        }
    }

    pub fn hide(&self) {
        self.panel.set_visible(false);
        for btn in [&self.project, &self.search, &self.outline, &self.conflicts] {
            btn.remove_css_class("selected");
        }
    }

    pub fn is_conflicts(&self) -> bool {
        self.heading.text() == "Conflicts"
    }

    pub fn reset(&self, title: &str) {
        self.panel.set_visible(true);
        self.heading.set_text(title);
        self.generation.set(self.generation.get() + 1);
        self.files.borrow_mut().clear();
        clear(&self.contents);
        for (btn, tab) in [
            (&self.project, "Project"),
            (&self.search, "Search"),
            (&self.outline, "Structure"),
            (&self.conflicts, "Conflicts"),
        ] {
            if title == tab {
                btn.add_css_class("selected");
            } else {
                btn.remove_css_class("selected");
            }
        }
    }
}

impl Workbench {
    pub fn toggle_side(self: &Rc<Self>, title: &str) {
        if self.sidebar.panel.is_visible() && self.sidebar.heading.text() == title {
            self.sidebar.hide();
        } else {
            match title {
                "Project" => self.show_project(),
                "Search" => self.project_search(),
                "Conflicts" => self.show_conflicts(),
                _ => self.structure(),
            }
        }
    }

    pub fn show_project(self: &Rc<Self>) {
        self.sidebar.reset("Project");
        self.sidebar.expanded.borrow_mut().insert(self.root.clone());
        self.tree_entry(&self.root, 0);
        self.sync_side();
    }

    pub fn sync_side(self: &Rc<Self>) {
        if self.sidebar.heading.text() == "Structure" && self.sidebar.panel.is_visible() {
            self.structure();
        }
        let active = self.active();
        for (path, button) in self.sidebar.files.borrow().iter() {
            if active.as_ref().is_some_and(|doc| &doc.path == path) {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
        }
    }

    fn tree_entry(self: &Rc<Self>, path: &Path, depth: i32) {
        let entry = row(7);
        let button = gtk::Button::builder()
            .child(&entry)
            .tooltip_text(path.to_string_lossy())
            .build();
        button.add_css_class("item");
        self.sidebar.contents.append(&button);
        let path = path.to_owned();
        if path.is_dir() {
            let expanded = self.sidebar.expanded.borrow().contains(&path);
            entry.set_margin_start(16 * depth);
            entry.append(&icon(if expanded { "down" } else { "right" }, 14));
            entry.append(&icon("folder", 17));
            entry.append(&flexible(
                &name(&path),
                if depth == 0 { "strong" } else { "filename" },
            ));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = ide)]
                self,
                #[strong]
                path,
                move |_| {
                    if !ide.sidebar.expanded.borrow_mut().remove(&path) {
                        ide.sidebar.expanded.borrow_mut().insert(path.clone());
                    }
                    ide.sidebar.reset("Project");
                    ide.tree_entry(&ide.root, 0);
                    ide.sync_side();
                }
            ));
            if expanded {
                match workspace::entries(&path) {
                    Ok(items) => {
                        for child in items {
                            self.tree_entry(&child, depth + 1);
                        }
                    }
                    Err(error) => self
                        .sidebar
                        .contents
                        .append(&flexible(&error.to_string(), "muted")),
                }
            }
        } else {
            entry.set_margin_start(16 * depth + 21);
            entry.append(&file_icon(&path));
            entry.append(&flexible(&name(&path), "filename"));
            self.sidebar
                .files
                .borrow_mut()
                .push((path.clone(), button.clone()));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = ide)]
                self,
                move |_| ide.open_file(&path)
            ));
        }
    }

    fn structure(self: &Rc<Self>) {
        self.sidebar.reset("Structure");
        let mut count = 0;
        if let Some(doc) = self.active() {
            for (line, text) in doc.text().lines().enumerate() {
                let trimmed = text.trim_start();
                if ["class ", "def ", "async def "]
                    .iter()
                    .any(|key| trimmed.starts_with(key))
                {
                    let button = gtk::Button::new();
                    button.add_css_class("item");
                    button.set_child(Some(&flexible(trimmed.trim_end_matches(':'), "filename")));
                    button.connect_clicked(glib::clone!(
                        #[weak]
                        doc,
                        move |_| doc.jump(line as i32)
                    ));
                    self.sidebar.contents.append(&button);
                    count += 1;
                }
            }
        }
        if count == 0 {
            self.sidebar
                .contents
                .append(&label("No classes or functions", "muted"));
        }
    }

    fn project_search(self: &Rc<Self>) {
        self.sidebar.reset("Search");
        let entry = gtk::SearchEntry::builder()
            .placeholder_text("Search files and code")
            .build();
        self.sidebar.contents.append(&entry);
        let results = column(2);
        self.sidebar.contents.append(&results);
        entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            move |entry| {
                let id = ide.sidebar.generation.get() + 1;
                ide.sidebar.generation.set(id);
                clear(&results);
                let query = entry.text().to_lowercase();
                if query.is_empty() {
                    return;
                }
                let root = ide.root.clone();
                let results = results.clone();
                glib::spawn_future_local(async move {
                    let Ok(matches) =
                        gio::spawn_blocking(move || workspace::search(root, &query)).await
                    else {
                        return;
                    };
                    if id != ide.sidebar.generation.get() {
                        return;
                    }
                    results.append(&label(
                        &format!("{} results  ·  first 100", matches.len()),
                        "muted",
                    ));
                    for (path, line, snippet) in matches {
                        let button = gtk::Button::new();
                        button.add_css_class("item");
                        let hit = column(2);
                        let file = path.strip_prefix(&ide.root).unwrap().to_string_lossy();
                        hit.append(&flexible(&format!("{file}:{}", line + 1), "strong"));
                        hit.append(&flexible(&snippet, "muted"));
                        button.set_child(Some(&hit));
                        button.connect_clicked(glib::clone!(
                            #[weak]
                            ide,
                            move |_| {
                                ide.open_file(&path);
                                if let Some(doc) = ide.active().filter(|d| d.path == path) {
                                    doc.jump(line as i32);
                                }
                            }
                        ));
                        results.append(&button);
                    }
                });
            }
        ));
        entry.grab_focus();
    }

    pub fn choose_project(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title("Open Python project")
            .initial_folder(&gio::File::for_path(&self.root))
            .build();
        dialog.select_folder(
            self.window.upgrade().as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ide)]
                self,
                move |result| {
                    let Ok(folder) = result else { return };
                    if let Some(path) = folder.path().and_then(|path| path.canonicalize().ok()) {
                        let app = ide.window.upgrade().unwrap().application().unwrap();
                        Self::open(&app, &path, ide.appearance.clone());
                    } else {
                        ide.message("Cannot open folder", "Choose a local directory.");
                    }
                }
            ),
        );
    }

    pub fn new_file(self: &Rc<Self>) {
        let dialog = gtk::Window::builder()
            .title("New file")
            .modal(true)
            .transient_for(&self.window.upgrade().unwrap())
            .default_width(420)
            .build();
        let body = column(12);
        body.add_css_class("dialog");
        body.append(&label("New file in project", "strong"));
        let entry = gtk::Entry::builder()
            .placeholder_text("e.g. src/app.py")
            .activates_default(true)
            .build();
        body.append(&entry);
        let error = label("", "muted");
        error.set_wrap(true);
        body.append(&error);
        let create = gtk::Button::with_label("Create file");
        body.append(&create);
        create.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            dialog,
            move |_| {
                match workspace::create(&ide.root, Path::new(entry.text().trim())) {
                    Ok(path) => {
                        dialog.close();
                        let mut expanded = ide.sidebar.expanded.borrow_mut();
                        expanded.extend(
                            path.ancestors()
                                .skip(1)
                                .take_while(|p| p.starts_with(&ide.root))
                                .map(Path::to_owned),
                        );
                        drop(expanded);
                        ide.show_project();
                        ide.open_file(&path);
                    }
                    Err(e) => error.set_text(&e.to_string()),
                }
            }
        ));
        dialog.set_child(Some(&body));
        dialog.set_default_widget(Some(&create));
        dialog.present();
    }
}
