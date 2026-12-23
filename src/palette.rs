use crate::{Workbench, ui::*, workspace};
use sourceview5::{
    gio, glib,
    gtk::{self, gdk},
    prelude::*,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

type Commands = &'static [(&'static str, &'static str)];
const CODE: Commands = &[
    ("definition", "Go to Definition"),
    ("usages", "Find Usages"),
    ("complete", "Complete Code"),
    ("rename", "Rename Symbol…"),
    ("format", "Format with Ruff"),
    ("lint", "Check with Ruff"),
    ("breakpoint", "Toggle Breakpoint"),
];
const FILE: Commands = &[
    ("new", "New File…"),
    ("open", "Open Project…"),
    ("save", "Save File"),
    ("save-all", "Save All"),
    ("history", "Local History…"),
    ("split", "Split or Join Editors"),
    ("close", "Close File"),
    ("quit", "Close Project"),
];
const RUN: Commands = &[
    ("run", "Run File"),
    ("debug", "Debug File"),
    ("docker", "Run or Debug in Docker…"),
    ("stop", "Stop Run"),
    ("tests", "Run unittest"),
    ("pytest", "Run All pytest Tests"),
    ("pytest-here", "Run pytest Here"),
    ("environment", "Python Environment…"),
];
const TOOLS: Commands = &[
    ("git", "Git Changes & History…"),
    ("conflicts", "Git Conflicts"),
    ("terminal", "Terminal"),
    ("ssh", "SSH Terminal & Remote Run…"),
    ("console", "Run Console"),
    ("database", "SQLite Explorer…"),
];
const VIEW: Commands = &[
    ("project", "Project Tree"),
    ("outline", "File Structure"),
    ("find", "Find in File"),
    ("search", "Search Project Text"),
    ("zoom-in", "Zoom In"),
    ("zoom-out", "Zoom Out"),
    ("zoom-reset", "Reset Zoom"),
];
const GENERAL: Commands = &[
    ("everywhere", "Search Everywhere"),
    ("preferences", "Appearance & Layout…"),
    ("help", "Keyboard Shortcuts"),
];
const GROUPS: &[(&str, Commands)] = &[
    ("File", FILE),
    ("Code", CODE),
    ("Run", RUN),
    ("Tools", TOOLS),
    ("View", VIEW),
];

fn menu(commands: Commands) -> gio::Menu {
    let menu = gio::Menu::new();
    for (id, name) in commands {
        menu.append(Some(name), Some(&format!("win.{id}")));
    }
    menu
}

pub fn editor_menu() -> gio::Menu {
    let items = menu(CODE);
    items.append_section(
        None,
        &menu(&[
            ("history", "Local History…"),
            ("split", "Split or Join Editors"),
        ]),
    );
    items
}

pub fn tools_menu() -> gtk::MenuButton {
    let items = gio::Menu::new();
    for (category, commands) in GROUPS {
        items.append_submenu(Some(category), &menu(commands));
    }
    items.append_section(None, &menu(GENERAL));
    let button = gtk::MenuButton::new();
    button.set_menu_model(Some(&items));
    button.set_child(Some(&icon("menu", 17)));
    button.set_tooltip_text(Some("Project, code, run and tools"));
    button.set_widget_name("tools-menu");
    button
}

#[derive(Clone)]
enum Target {
    Action(&'static str),
    File(PathBuf, Option<i32>),
}

struct Hit {
    title: String,
    detail: String,
    kind: &'static str,
    target: Target,
}

fn project_index(root: PathBuf, mut open: HashMap<PathBuf, String>) -> Vec<Hit> {
    let mut hits = vec![];
    let mut dirs = vec![root.clone()];
    let mut bytes = 0;
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = workspace::entries(&dir) else {
            continue;
        };
        for path in entries {
            if hits.len() >= 30_000 {
                return hits;
            }
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let relative = path.strip_prefix(&root).unwrap().to_string_lossy();
            hits.push(Hit {
                title: name(&path),
                detail: relative.to_string(),
                kind: "File",
                target: Target::File(path.clone(), None),
            });
            if !matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("py" | "pyi")
            ) || bytes >= 32 * 1024 * 1024
            {
                continue;
            }
            let Some(source) = open
                .remove(&path)
                .or_else(|| workspace::read_text(&path).ok())
            else {
                continue;
            };
            bytes += source.len();
            for (line, text) in source.lines().enumerate() {
                let text = text.trim_start();
                let Some(rest) = ["async def ", "def ", "class "]
                    .iter()
                    .find_map(|s| text.strip_prefix(s))
                else {
                    continue;
                };
                let title: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .take(150)
                    .collect();
                if !title.is_empty() {
                    hits.push(Hit {
                        title,
                        detail: format!("{relative}:{}", line + 1),
                        kind: if text.starts_with("class ") {
                            "Class"
                        } else {
                            "Function"
                        },
                        target: Target::File(path.clone(), Some(line as i32)),
                    });
                    if hits.len() >= 30_000 {
                        return hits;
                    }
                }
            }
        }
    }
    hits
}

fn rank(hit: &Hit, query: &str) -> Option<u8> {
    let name = hit.title.to_lowercase();
    if query.is_empty() || name == query {
        return Some(0);
    }
    if name.starts_with(query) {
        return Some(1);
    }
    if name.contains(query) {
        return Some(2);
    }
    if hit.detail.to_lowercase().contains(query) {
        return Some(3);
    }
    let mut letters = name.chars();
    query
        .chars()
        .all(|c| letters.any(|ch| ch == c))
        .then_some(4)
}

struct Palette {
    list: gtk::ListBox,
    index: RefCell<Vec<Hit>>,
    shown: RefCell<Vec<Target>>,
}

impl Palette {
    fn filter(&self, input: &str) {
        let query = input.trim().to_lowercase();
        let (prefix, query) = match query.as_bytes().first() {
            Some(b'>' | b'@') => query.split_at(1),
            _ => ("", query.as_str()),
        };
        let (query, line) = query
            .trim()
            .rsplit_once(':')
            .and_then(|(file, line)| Some((file, Some(line.parse::<i32>().ok()?.max(1) - 1))))
            .unwrap_or((query.trim(), None));
        let hits = self.index.borrow();
        let mut results = Vec::new();
        for hit in hits.iter() {
            let show = match hit.target {
                Target::Action(_) => prefix != "@" && line.is_none(),
                Target::File(_, Some(_)) => prefix != ">" && line.is_none(),
                Target::File(_, None) => prefix.is_empty(),
            };
            if show && let Some(score) = rank(hit, query) {
                results.push((score, hit));
            }
        }
        results.sort_by_key(|(score, _)| *score);
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        let mut shown = self.shown.borrow_mut();
        shown.clear();
        for (_, hit) in results.into_iter().take(80) {
            let content = row(10);
            let kind = label(hit.kind, "kind");
            kind.set_width_chars(9);
            content.append(&kind);
            content.append(&flexible(&hit.title, "strong"));
            let detail = flexible(&hit.detail, "muted");
            detail.set_xalign(1.);
            detail.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            content.append(&detail);
            content.set_tooltip_text(Some(&format!("{}  {}", hit.title, hit.detail)));
            self.list.append(&content);
            let mut target = hit.target.clone();
            if let Target::File(_, n) = &mut target {
                *n = line.or(*n);
            }
            shown.push(target);
        }
        self.list.select_row(self.list.row_at_index(0).as_ref());
    }
}

impl crate::ProjectWindow {
    pub fn bind_search_shortcut(self: &Rc<Self>, window: &gtk::ApplicationWindow) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let last = std::cell::Cell::new(None::<Instant>);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = projects)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                if matches!(key, gdk::Key::Shift_L | gdk::Key::Shift_R)
                    && (state - gdk::ModifierType::SHIFT_MASK - gdk::ModifierType::LOCK_MASK)
                        .is_empty()
                {
                    if last
                        .replace(Some(Instant::now()))
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(400))
                    {
                        last.set(None);
                        if let Some(ide) = projects.current.borrow().as_ref() {
                            ide.search_everywhere(false);
                        }
                        return glib::Propagation::Stop;
                    }
                } else {
                    last.set(None);
                }
                glib::Propagation::Proceed
            }
        ));
        window.add_controller(keys);
    }
}

impl Workbench {
    pub fn search_everywhere(self: &Rc<Self>, actions_only: bool) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let dialog = gtk::Window::builder()
            .transient_for(&window)
            .modal(true)
            .title(if actions_only {
                "Keyboard Shortcuts"
            } else {
                "Search Everywhere"
            })
            .destroy_with_parent(true)
            .default_width(670)
            .default_height(500)
            .build();
        dialog.set_widget_name("everywhere");
        dialog.add_css_class("workbench");
        let body = column(6);
        body.add_css_class("palette");
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search files, symbols and actions")
            .build();
        search.set_widget_name("palette-query");
        let list = gtk::ListBox::new();
        list.set_widget_name("palette-results");
        list.set_placeholder(Some(&label("No matching items", "muted")));
        let scroller = scroll(&list);
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        body.append(&search);
        body.append(&scroller);
        body.append(&label(
            "↑ ↓  Select     ↵  Open     @  Symbols     >  Actions     file:line     Esc  Close",
            "hint",
        ));
        if actions_only {
            body.append(&label(
                "Ctrl+Z  Undo     Ctrl+Shift+Z  Redo     Double Shift  Search Everywhere",
                "hint",
            ));
        }
        dialog.set_child(Some(&body));
        let app = window.application().unwrap();
        let mut index = vec![];
        for (kind, commands) in GROUPS.iter().copied().chain([("IDE", GENERAL)]) {
            for &(id, title) in commands {
                let detail = app
                    .accels_for_action(&format!("win.{id}"))
                    .iter()
                    .filter_map(gtk::accelerator_parse)
                    .map(|(key, mods)| gtk::accelerator_get_label(key, mods).to_string())
                    .collect::<Vec<_>>()
                    .join(" / ");
                index.push(Hit {
                    title: title.into(),
                    kind,
                    detail,
                    target: Target::Action(id),
                });
            }
        }
        let palette = Rc::new(Palette {
            list: list.clone(),
            index: RefCell::new(index),
            shown: RefCell::default(),
        });
        if actions_only {
            search.set_text("> ");
        }
        palette.filter(&search.text());
        search.connect_changed(glib::clone!(
            #[strong]
            palette,
            #[strong]
            scroller,
            move |entry| {
                palette.filter(&entry.text());
                scroller.vadjustment().set_value(0.);
            }
        ));
        list.connect_row_activated(glib::clone!(
            #[weak]
            dialog,
            #[weak]
            palette,
            #[weak(rename_to = ide)]
            self,
            move |_, row| {
                let Some(target) = palette.shown.borrow().get(row.index() as usize).cloned() else {
                    return;
                };
                dialog.close();
                match target {
                    Target::File(path, line) => {
                        ide.open_file(&path);
                        if let Some(line) = line
                            && let Some(doc) = ide.active().filter(|d| d.path == path)
                        {
                            doc.jump(line.min(doc.buffer.line_count() - 1));
                        }
                    }
                    Target::Action(id) => {
                        if let Some(action) = ide.window.upgrade().and_then(|w| w.lookup_action(id))
                        {
                            if action.is_enabled() {
                                action.activate(None);
                            } else {
                                ide.status.set_text(
                                    "This action is unavailable for the current file or run",
                                );
                            }
                        }
                    }
                }
            }
        ));
        search.connect_activate(glib::clone!(
            #[strong]
            list,
            move |_| {
                if let Some(row) = list.selected_row() {
                    row.emit_activate();
                }
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            dialog,
            #[strong]
            list,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                match key {
                    gdk::Key::Escape => dialog.close(),
                    gdk::Key::Down | gdk::Key::Up => {
                        let index = list.selected_row().map_or(0, |row| row.index());
                        let delta = if key == gdk::Key::Down { 1 } else { -1 };
                        if let Some(row) = list.row_at_index((index + delta).max(0)) {
                            list.select_row(Some(&row));
                            let rect = row.allocation();
                            scroller
                                .vadjustment()
                                .clamp_page(rect.y() as f64, (rect.y() + rect.height()) as f64);
                        }
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        dialog.add_controller(keys);
        dialog.present();
        search.grab_focus();
        search.set_position(-1);
        let root = self.root.clone();
        let open = self
            .docs
            .borrow()
            .iter()
            .filter(|d| d.dirty())
            .map(|d| (d.path.clone(), d.text()))
            .collect();
        glib::spawn_future_local(async move {
            if let Ok(files) = gio::spawn_blocking(move || project_index(root, open)).await
                && dialog.is_visible()
            {
                palette.index.borrow_mut().extend(files);
                palette.filter(&search.text());
            }
        });
    }
}
