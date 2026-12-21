mod repository;
#[cfg(test)]
mod tests;

use crate::{Workbench, ui::*};
use repository::{Action, Selection, Snapshot};
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

struct GitPanel {
    ide: Rc<Workbench>,
    body: gtk::Box,
    branch: gtk::Label,
    controls: gtk::Box,
    list: gtk::Box,
    title: gtk::Label,
    stage: gtk::Button,
    diff: gtk::TextView,
    message: gtk::Entry,
    commit: gtk::Button,
    status: gtk::Label,
    spinner: gtk::Spinner,
    state: RefCell<Arc<Snapshot>>,
    selected: RefCell<Option<Selection>>,
    highlighted: RefCell<Option<gtk::Button>>,
    generation: Cell<u64>,
    writing: Cell<bool>,
}

impl Workbench {
    pub fn show_git(self: &Rc<Self>) {
        let dialog = gtk::Window::builder()
            .title(format!("Git — {}", name(&self.root)))
            .transient_for(&self.window.upgrade().unwrap())
            .modal(true)
            .destroy_with_parent(true)
            .default_width(980)
            .default_height(660)
            .build();
        dialog.set_widget_name("git-panel");
        dialog.add_css_class("workbench");
        let panel = Rc::new(GitPanel {
            ide: self.clone(),
            body: column(0),
            branch: flexible("", "brand"),
            controls: row(6),
            list: column(3),
            title: flexible("Select a change or commit", "strong"),
            stage: gtk::Button::new(),
            diff: gtk::TextView::builder()
                .editable(false)
                .cursor_visible(false)
                .monospace(true)
                .left_margin(14)
                .right_margin(14)
                .top_margin(12)
                .bottom_margin(12)
                .build(),
            message: gtk::Entry::builder()
                .hexpand(true)
                .placeholder_text("Commit message")
                .build(),
            commit: gtk::Button::with_label("Commit staged"),
            status: flexible("", "muted"),
            spinner: gtk::Spinner::new(),
            state: RefCell::default(),
            selected: RefCell::default(),
            highlighted: RefCell::default(),
            generation: Cell::new(0),
            writing: Cell::new(false),
        });
        let layer = gtk::Overlay::new();
        layer.set_child(Some(&panel.layout()));
        dialog.set_child(Some(&layer));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            dialog,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape {
                    dialog.close();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        dialog.add_controller(keys);
        panel.run(Action::Refresh);
        // Keep the modal guard over the editor until a tree mutation and reload finish.
        dialog.connect_close_request(move |_| panel.writing.get().into());
        dialog.present();
    }
}

impl GitPanel {
    fn layout(self: &Rc<Self>) -> gtk::Box {
        let content = column(0);
        content.append(&self.body);
        let header = row(8);
        header.add_css_class("header");
        header.append(&icon("merge", 20));
        header.append(&self.branch);
        let refresh = button("refresh", "Refresh Git status");
        refresh.set_widget_name("git-refresh");
        refresh.connect_clicked(glib::clone!(
            #[weak(rename_to = panel)]
            self,
            move |_| panel.run(Action::Refresh)
        ));
        header.append(&refresh);
        self.body.append(&header);
        self.controls.add_css_class("bar");
        let toolbar = scroll(&self.controls);
        toolbar.set_vexpand(false);
        toolbar.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        self.body.append(&toolbar);

        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.set_position(310);
        split.set_resize_start_child(false);
        self.list.add_css_class("tree");
        self.list.add_css_class("sidebar");
        let files = scroll(&self.list);
        files.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        split.set_start_child(Some(&files));
        let detail = column(0);
        let bar = row(8);
        bar.add_css_class("bar");
        self.title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        bar.append(&self.title);
        self.stage.add_css_class("stage");
        self.stage.set_widget_name("git-stage");
        self.stage.set_visible(false);
        self.stage.connect_clicked(glib::clone!(
            #[weak(rename_to = panel)]
            self,
            move |_| {
                let selected = panel.selected.borrow().clone();
                if let Some(Selection::File(file)) = selected {
                    panel.run(Action::Toggle(file));
                }
            }
        ));
        bar.append(&self.stage);
        detail.append(&bar);
        self.diff.set_widget_name("git-diff");
        self.diff.buffer().set_enable_undo(false);
        for (name, color) in [
            ("added", "rgba(36,185,125,0.18)"),
            ("removed", "rgba(242,89,108,0.17)"),
            ("hunk", "rgba(82,146,255,0.18)"),
        ] {
            self.diff.buffer().tag_table().add(
                &gtk::TextTag::builder()
                    .name(name)
                    .paragraph_background_rgba(&gtk::gdk::RGBA::parse(color).unwrap())
                    .build(),
            );
        }
        detail.append(&scroll(&self.diff));
        split.set_end_child(Some(&detail));
        self.body.append(&split);

        let commit = row(8);
        commit.add_css_class("header");
        self.message.set_widget_name("git-message");
        self.commit.set_widget_name("git-commit");
        self.commit.add_css_class("run");
        self.commit.connect_clicked(glib::clone!(
            #[weak(rename_to = panel)]
            self,
            move |_| {
                let message = panel.message.text().into();
                let action = if panel.state.borrow().can_finish_merge() {
                    Action::CommitMerge(message)
                } else {
                    Action::Commit(message)
                };
                panel.run(action);
            }
        ));
        commit.append(&self.message);
        commit.append(&self.commit);
        self.body.append(&commit);
        let footer = row(8);
        footer.add_css_class("footer");
        footer.append(&self.spinner);
        self.status.set_selectable(true);
        footer.append(&self.status);
        content.append(&footer);
        content
    }

    fn notify(&self, message: &str, error: bool) {
        let message = message.replace('\0', "�");
        self.status.set_tooltip_text(Some(&message));
        self.status
            .set_text(&message.lines().collect::<Vec<_>>().join("  "));
        if error {
            self.status.add_css_class("problem")
        } else {
            self.status.remove_css_class("problem")
        }
    }

    fn dirty(&self) -> bool {
        self.ide.docs.borrow().iter().any(|doc| doc.dirty())
    }

    fn run(self: &Rc<Self>, action: Action) {
        if !self.body.is_sensitive() {
            return;
        }
        if !matches!(action, Action::Refresh | Action::Push) && self.dirty() {
            self.notify(
                "Save or close unsaved tabs first. Git shows files on disk.",
                true,
            );
            return;
        }
        self.writing.set(!matches!(action, Action::Refresh));
        self.body.set_sensitive(false);
        self.spinner.start();
        self.notify(
            match action {
                Action::Refresh => "Reading repository…",
                Action::Pull => "Pulling from upstream…",
                Action::Push => "Pushing to upstream…",
                _ => "Updating repository…",
            },
            false,
        );
        let root = self.ide.root.clone();
        let previous = self.state.borrow().clone();
        let panel = self.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || {
                let result = repository::apply(&root, &previous, &action);
                (action, result, repository::inspect(&root))
            })
            .await;
            panel.spinner.stop();
            panel.body.set_sensitive(true);
            panel.writing.set(false);
            let Ok((action, result, snapshot)) = result else {
                crate::feedback::show(&panel.ide, &panel.spinner, None, false);
                return panel.notify("Git worker failed. Refresh to try again.", true);
            };
            if !matches!(action, Action::Refresh) {
                crate::feedback::show(
                    &panel.ide,
                    &panel.spinner,
                    None,
                    result.is_ok() && snapshot.is_ok(),
                );
            }
            // A post-checkout hook can fail after HEAD and the files have moved.
            if action.updates_tree()
                && (result.is_ok()
                    || snapshot
                        .as_ref()
                        .is_ok_and(|new| new.head != panel.state.borrow().head))
            {
                panel.ide.reload_clean_documents();
            }
            if result.is_ok() && matches!(action, Action::Commit(_) | Action::CommitMerge(_)) {
                panel.message.set_text("");
            }
            let snapshot = match snapshot {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    panel.render(Snapshot::default());
                    panel.branch.set_text("Git unavailable");
                    return panel.notify(&format!("{error:#}"), true);
                }
            };
            let summary = match &snapshot.operation {
                Some(_) if snapshot.can_finish_merge() => {
                    "Conflicts resolved  ·  Enter a message to finish the merge".into()
                }
                Some(op) => format!("{op:?} in progress  ·  Close and use Alt+9 for conflicts"),
                None if panel.dirty() => "Unsaved tabs  ·  Showing changes on disk only".into(),
                None if snapshot.changes.is_empty() => "Working tree clean".into(),
                None => "Select a file to review its diff".into(),
            };
            panel.render(snapshot);
            match result {
                Ok("") => panel.notify(&summary, false),
                Ok(message) => panel.notify(&format!("{message}  ·  {summary}"), false),
                Err(error) => panel.notify(&format!("{error:#}"), true),
            }
        });
    }

    fn controls(self: &Rc<Self>, state: &Snapshot, ready: bool) {
        clear(&self.controls);
        let mut title = state
            .branch
            .clone()
            .unwrap_or_else(|| "Detached HEAD".into());
        if let Some(upstream) = &state.tracking {
            title.push_str(&format!("   →   {}/{}", upstream.remote, upstream.branch));
        } else {
            title.push_str("   ·   No upstream");
        }
        self.branch.set_text(&title);
        self.branch.set_tooltip_text(Some(&title));
        let branches = gtk::DropDown::from_strings(
            &state
                .branches
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        branches.set_enable_search(true);
        if let Some(index) = state
            .branches
            .iter()
            .position(|b| Some(b) == state.branch.as_ref())
        {
            branches.set_selected(index as u32);
        }
        self.controls.append(&branches);
        let switch = gtk::Button::with_label("Switch");
        switch.set_sensitive(ready && !state.branches.is_empty());
        switch.connect_clicked(glib::clone!(
            #[weak(rename_to = panel)]
            self,
            #[weak]
            branches,
            move |_| {
                if let Some(name) = branches.selected_item().and_downcast::<gtk::StringObject>() {
                    panel.run(Action::Switch(name.string().into()));
                }
            }
        ));
        self.controls.append(&switch);
        let name = gtk::Entry::builder()
            .placeholder_text("New branch")
            .width_chars(14)
            .build();
        let create = gtk::Button::with_label("Create & switch");
        create.set_sensitive(ready && state.head.is_some());
        create.connect_clicked(glib::clone!(
            #[weak(rename_to = panel)]
            self,
            #[weak]
            name,
            move |_| {
                panel.run(Action::Create(name.text().trim().into()));
            }
        ));
        self.controls.append(&name);
        self.controls.append(&create);
        self.controls.append(&flexible("", "spacer"));
        for (title, pull) in [("Pull · ff-only", true), ("Push", false)] {
            let button = gtk::Button::with_label(title);
            button.set_sensitive(ready && state.tracking.is_some());
            button.set_tooltip_text(Some(if state.tracking.is_none() {
                "Set an upstream branch to sync"
            } else if pull {
                "Pull from upstream only if a fast-forward is possible"
            } else {
                "Push the current branch to its upstream"
            }));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = panel)]
                self,
                move |_| {
                    panel.run(if pull { Action::Pull } else { Action::Push });
                }
            ));
            self.controls.append(&button);
        }
    }

    fn render(self: &Rc<Self>, state: Snapshot) {
        let ready = state.operation.is_none() && !state.conflicts;
        self.controls.set_sensitive(ready);
        self.controls(&state, ready);
        self.generation.set(self.generation.get() + 1);
        self.highlighted.take();
        let previous = self.selected.take();
        self.stage.set_visible(false);
        self.title.set_text("Select a change or commit");
        self.diff.buffer().set_text("");
        clear(&self.list);
        let mut first = None;
        let mut preferred = None;
        let mut add = |item: Selection, title: &str, subtitle: &str| {
            let button = gtk::Button::new();
            button.add_css_class("item");
            let line = row(8);
            let caption = flexible(title, "filename");
            caption.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            if let Selection::File(file) = &item {
                line.append(&file_icon(file.path.as_ref()));
                line.append(&caption);
                line.append(&label(subtitle, "muted"));
                if let Some(Selection::File(old)) = &previous
                    && old.path == file.path
                    && (preferred.is_none() || old.staged == file.staged)
                {
                    preferred = Some(button.clone());
                }
            } else {
                let col = column(2);
                col.append(&caption);
                col.append(&flexible(subtitle, "muted"));
                line.append(&col);
            }
            if previous.as_ref() == Some(&item) {
                preferred = Some(button.clone());
            }
            first.get_or_insert_with(|| button.clone());
            button.set_child(Some(&line));
            button.set_tooltip_text(Some(&format!("{title}\n{subtitle}")));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = panel)]
                self,
                move |button| {
                    panel.select(button, item.clone(), ready);
                }
            ));
            self.list.append(&button);
        };
        for (staged, section) in [(false, "Changes"), (true, "Staged")] {
            let files = state.changes.iter().filter(|c| c.staged == staged);
            let count = files.clone().count();
            self.list
                .append(&label(&format!("{section}  ·  {count}"), "strong"));
            if staged && state.can_finish_merge() {
                self.commit.set_label("Commit merge");
                self.commit.set_sensitive(true);
            } else if staged {
                self.commit.set_label(&format!("Commit staged ({count})"));
                self.commit
                    .set_sensitive(ready && count != 0 && state.branch.is_some());
            }
            if count == 0 {
                self.list.append(&label(
                    if staged {
                        "Nothing staged"
                    } else {
                        "No pending changes"
                    },
                    "muted",
                ));
            }
            for file in files {
                add(Selection::File(file.clone()), &file.path, file.label());
            }
        }
        self.list.append(&label("Recent commits", "strong"));
        if state.history.is_empty() {
            self.list.append(&label("No commits yet", "muted"));
        }
        for (id, title, author) in &state.history {
            add(
                Selection::Commit(*id),
                title,
                &format!("{}  ·  {author}", &id.to_string()[..8]),
            );
        }
        self.state.replace(Arc::new(state));
        if let Some(button) = preferred.or(first) {
            button.emit_clicked();
        }
    }

    fn select(self: &Rc<Self>, button: &gtk::Button, item: Selection, ready: bool) {
        if let Some(old) = self.highlighted.replace(Some(button.clone())) {
            old.remove_css_class("selected");
        }
        button.add_css_class("selected");
        self.stage.set_visible(false);
        match &item {
            Selection::File(file) => {
                let section = if file.staged {
                    "Staged"
                } else {
                    "Working tree"
                };
                self.title.set_text(&format!("{section}  ·  {}", file.path));
                self.stage
                    .set_label(if file.staged { "Unstage" } else { "Stage" });
                self.stage.set_visible(ready);
            }
            Selection::Commit(id) => self
                .title
                .set_text(&format!("Commit  ·  {}", &id.to_string()[..8])),
        }
        self.selected.replace(Some(item.clone()));
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.diff.buffer().set_text("Loading diff…");
        let root = self.ide.root.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || repository::preview(&root, &item)).await;
            let Some(panel) = weak.upgrade().filter(|p| p.generation.get() == generation) else {
                return;
            };
            let text = match result {
                Ok(Ok(text)) => text,
                Ok(Err(error)) => format!("Diff unavailable: {error:#}"),
                Err(_) => "Diff worker failed".into(),
            };
            let buffer = panel.diff.buffer();
            buffer.set_text(&text);
            let mut start = buffer.start_iter();
            for line in text.lines() {
                let mut end = start;
                end.forward_line();
                let tag = match line.as_bytes().first() {
                    Some(b'+') => Some("added"),
                    Some(b'-') => Some("removed"),
                    Some(b'@') => Some("hunk"),
                    _ => None,
                };
                if let Some(tag) = tag {
                    buffer.apply_tag_by_name(tag, &start, &end);
                }
                start = end;
            }
            buffer.place_cursor(&buffer.start_iter());
            panel
                .diff
                .scroll_to_mark(&buffer.get_insert(), 0., true, 0., 0.);
        });
    }
}
