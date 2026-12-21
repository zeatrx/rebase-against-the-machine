mod jedi;

use crate::{Document, Workbench, ui::*, workspace};
use anyhow::{Context, Result, ensure};
use jedi::{Action, Answer, Change, Position, Query, Span, python};
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{path::Path, rc::Rc};

fn cursor(doc: &Document) -> gtk::TextIter {
    doc.buffer.iter_at_offset(doc.buffer.cursor_position())
}

fn position(iter: gtk::TextIter) -> Position {
    Position {
        line: iter.line(),
        character: iter.line_offset(),
    }
}

fn word_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn word_start(mut iter: gtk::TextIter) -> gtk::TextIter {
    let mut previous = iter;
    while previous.backward_char() && word_char(previous.char()) {
        iter = previous;
    }
    iter
}

fn symbol(doc: &Document) -> String {
    let mut end = cursor(doc);
    let start = word_start(end);
    while word_char(end.char()) && end.forward_char() {}
    doc.buffer.text(&start, &end, true).to_string()
}

fn valid_name(name: &str) -> bool {
    const KEYWORDS: &str = "False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield __debug__";
    name.chars()
        .next()
        .is_some_and(|c| c == '_' || c.is_alphabetic())
        && name.chars().all(word_char)
        && !KEYWORDS.split_whitespace().any(|kw| kw == name)
}

fn replace(doc: &Document, mut start: gtk::TextIter, mut end: gtk::TextIter, text: &str) {
    doc.buffer.delete(&mut start, &mut end);
    doc.buffer.insert(&mut start, text);
}

impl Workbench {
    pub fn attach_intelligence(self: &Rc<Self>, doc: &Rc<Document>) {
        if !python(&doc.path) {
            return;
        }
        let click = gtk::GestureClick::builder()
            .button(1)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |gesture, _, x, y| {
                if gesture
                    .current_event_state()
                    .contains(gtk::gdk::ModifierType::CONTROL_MASK)
                {
                    let (x, y) = doc.view.window_to_buffer_coords(
                        gtk::TextWindowType::Widget,
                        x as i32,
                        y as i32,
                    );
                    if let Some(iter) = doc.view.iter_at_location(x, y) {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                        doc.buffer.place_cursor(&iter);
                        doc.view.grab_focus();
                        ide.definition();
                    }
                }
            }
        ));
        doc.view.add_controller(click);
        // GtkSourceView otherwise consumes Ctrl+Space for word completion.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| {
                if key == gtk::gdk::Key::space
                    && mods.contains(gtk::gdk::ModifierType::CONTROL_MASK)
                {
                    ide.complete_python();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        doc.view.add_controller(keys);
    }

    pub fn definition(self: &Rc<Self>) {
        self.query_python(Action::Definition);
    }

    pub fn usages(self: &Rc<Self>) {
        self.query_python(Action::References);
    }

    pub fn complete_python(self: &Rc<Self>) {
        self.query_python(Action::Complete);
    }

    fn query_python(self: &Rc<Self>, action: Action) {
        let Some(doc) = self.active() else { return };
        let completing = matches!(action, Action::Complete);
        let definition = matches!(action, Action::Definition);
        if !python(&doc.path) {
            if completing {
                doc.view.completion().show();
            } else {
                self.status.set_text("Open a Python file first");
            }
            return;
        }
        if matches!(action, Action::Rename { .. }) && !self.python_clean() {
            return;
        }
        let query = std::sync::Arc::new(Query {
            root: self.root.clone(),
            path: doc.path.clone(),
            cursor: position(cursor(&doc)),
            buffers: self
                .docs
                .borrow()
                .iter()
                .filter(|d| python(&d.path))
                .map(|d| (d.path.clone(), d.text()))
                .collect(),
            action,
        });
        doc.view.completion().hide();
        self.status.set_text("Analyzing Python…");
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let worker = query.clone();
            let result = gio::spawn_blocking(move || worker.run()).await;
            let Some(ide) = weak.upgrade() else { return };
            if !ide.active().is_some_and(|d| Rc::ptr_eq(&d, &doc)) {
                return;
            }
            if position(cursor(&doc)) != query.cursor
                || ide
                    .docs
                    .borrow()
                    .iter()
                    .filter(|d| python(&d.path))
                    .any(|d| query.buffers.get(&d.path) != Some(&d.text()))
            {
                ide.status.set_text("Python result expired · try again");
                return;
            }
            ide.status.set_text("Ready");
            match result.unwrap_or_else(|_| Err(anyhow::anyhow!("Python analysis failed"))) {
                Ok(Answer::Locations(hits)) if hits.is_empty() => {
                    ide.status.set_text("No matching symbol in this project");
                }
                Ok(Answer::Locations(hits)) if definition && hits.len() == 1 => {
                    ide.visit_python(&hits[0].0, hits[0].1);
                }
                Ok(Answer::Locations(hits)) => {
                    ide.sidebar
                        .reset(if definition { "Definitions" } else { "Usages" });
                    ide.status
                        .set_text(&format!("{} project locations", hits.len()));
                    for (path, span) in hits {
                        let relative = path.strip_prefix(&ide.root).unwrap().display();
                        let name = format!(
                            "{relative}:{}:{}",
                            span.start.line + 1,
                            span.start.character + 1
                        );
                        let button = gtk::Button::new();
                        button.add_css_class("item");
                        button.set_child(Some(&flexible(&name, "filename")));
                        button.set_tooltip_text(Some(&name));
                        button.connect_clicked(glib::clone!(
                            #[weak]
                            ide,
                            move |_| ide.visit_python(&path, span)
                        ));
                        ide.sidebar.contents.append(&button);
                    }
                }
                Ok(Answer::Completions(words)) if words.is_empty() => doc.view.completion().show(),
                Ok(Answer::Completions(words)) => complete(&doc, words),
                Ok(Answer::Rename(changes)) => {
                    if let Action::Rename { old, new } = &query.action {
                        ide.preview_python(old, new.clone(), changes);
                    }
                }
                Err(error) if completing => {
                    ide.status.set_text(&format!("Word completion · {error}"));
                    doc.view.completion().show();
                }
                Err(error) => ide.message("Python analysis", &error.to_string()),
            }
        });
    }

    fn visit_python(self: &Rc<Self>, path: &Path, span: Span) {
        self.open_file(path);
        if let Some(doc) = self.active().filter(|d| d.path == path)
            && let Some(mut iter) = doc
                .buffer
                .iter_at_line_offset(span.start.line, span.start.character)
        {
            doc.buffer.place_cursor(&iter);
            doc.view.scroll_to_iter(&mut iter, 0.1, true, 0., 0.35);
        }
    }

    fn python_clean(&self) -> bool {
        if self
            .docs
            .borrow()
            .iter()
            .any(|d| python(&d.path) && (d.dirty() || d.merge.borrow().is_some()))
        {
            self.message(
                "Rename symbol",
                "Save Python edits and resolve open conflicts before renaming.",
            );
            return false;
        }
        true
    }

    pub fn rename_symbol(self: &Rc<Self>) {
        let Some(doc) = self.active().filter(|d| python(&d.path)) else {
            return;
        };
        if !self.python_clean() {
            return;
        }
        let old = symbol(&doc);
        if !valid_name(&old) {
            return self.message("Rename symbol", "Place the cursor on a Python identifier.");
        }
        let (window, body) = self.python_dialog("Rename symbol");
        window.set_widget_name("rename-symbol");
        let entry = gtk::Entry::builder()
            .text(&old)
            .activates_default(true)
            .max_length(256)
            .build();
        body.append(&label("New Python identifier", "strong"));
        body.append(&entry);
        let preview = gtk::Button::with_label("Preview changes");
        preview.set_widget_name("preview-rename");
        entry.set_widget_name("new-name");
        preview.set_sensitive(false);
        entry.connect_changed(glib::clone!(
            #[weak]
            preview,
            #[strong]
            old,
            move |entry| preview.set_sensitive(valid_name(&entry.text()) && entry.text() != old)
        ));
        body.append(&preview);
        window.set_default_widget(Some(&preview));
        preview.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            entry,
            #[weak]
            window,
            move |_| {
                window.close();
                if ide
                    .active()
                    .is_some_and(|d| Rc::ptr_eq(&d, &doc) && symbol(&d) == old)
                {
                    ide.query_python(Action::Rename {
                        old: old.clone(),
                        new: entry.text().to_string(),
                    });
                }
            }
        ));
        window.present();
        entry.grab_focus();
        entry.select_region(0, -1);
    }

    fn python_dialog(&self, title: &str) -> (gtk::Window, gtk::Box) {
        let window = gtk::Window::builder()
            .title(title)
            .modal(true)
            .transient_for(&self.window.upgrade().unwrap())
            .destroy_with_parent(true)
            .default_width(480)
            .build();
        let body = column(12);
        body.add_css_class("dialog");
        window.set_child(Some(&body));
        (window, body)
    }

    fn preview_python(self: &Rc<Self>, old: &str, new: String, changes: Vec<Change>) {
        let (window, body) = self.python_dialog("Preview rename");
        window.set_widget_name("rename-preview");
        let count = changes.iter().map(|c| c.spans.len()).sum::<usize>();
        body.append(&label(
            &format!(
                "{old} → {new}   ·   {count} references in {} files",
                changes.len()
            ),
            "strong",
        ));
        let mut preview = String::new();
        for change in &changes {
            let path = change.path.strip_prefix(&self.root).unwrap();
            preview.push_str(&format!("{}\n", path.display()));
            let lines: Vec<_> = change.before.lines().collect();
            for spans in change.spans.chunk_by(|a, b| a.start.line == b.start.line) {
                let p = spans[0].start;
                let line = lines[p.line as usize];
                let mut after = line.to_owned();
                for span in spans.iter().rev() {
                    let start = line
                        .char_indices()
                        .nth(span.start.character as usize)
                        .unwrap()
                        .0;
                    after.replace_range(start..start + old.len(), &new);
                }
                preview.push_str(&format!(
                    "  {}:{}   {}\n      →  {}\n",
                    p.line + 1,
                    p.character + 1,
                    line.trim(),
                    after.trim()
                ));
            }
            preview.push('\n');
        }
        let text = gtk::TextView::builder()
            .monospace(true)
            .editable(false)
            .cursor_visible(false)
            .build();
        text.buffer().set_text(&preview);
        let pane = scroll(&text);
        pane.set_min_content_height(240);
        body.append(&pane);
        body.append(&label(
            "Edits stay unsaved. Undo separately in each file.",
            "muted",
        ));
        let buttons = row(8);
        let cancel = gtk::Button::with_label("Cancel");
        cancel.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| window.close()
        ));
        buttons.append(&cancel);
        let apply = gtk::Button::with_label("Apply rename");
        apply.set_widget_name("apply-rename");
        let old = old.to_owned();
        apply.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            window,
            move |_| {
                window.close();
                if ide.python_clean() {
                    let result = ide.apply_python(&changes, &old, &new);
                    ide.status_feedback(result.is_ok());
                    if let Err(error) = result {
                        ide.message("Rename cancelled", &error.to_string());
                    }
                }
            }
        ));
        buttons.append(&apply);
        body.append(&buttons);
        window.present();
    }

    fn apply_python(self: &Rc<Self>, changes: &[Change], old: &str, new: &str) -> Result<()> {
        // Open and validate *all* targets before mutating any buffer.
        let original = self.active();
        let mut targets = Vec::new();
        for change in changes {
            let path = &change.path;
            ensure!(
                path.canonicalize()? == *path && workspace::read_text(path)? == change.before,
                "File changed on disk: {}",
                path.display()
            );
            self.open_file(path);
            let Some(doc) = self.active().filter(|d| d.path == *path) else {
                anyhow::bail!("Cannot open {}", path.display());
            };
            ensure!(
                !doc.dirty()
                    && doc.merge.borrow().is_none()
                    && doc.view.is_editable()
                    && doc.saved_text_matches(&change.before)
                    && doc.text() == change.before,
                "File is stale or not editable: {}",
                path.display()
            );
            let mut offsets = Vec::new();
            for span in &change.spans {
                let at = |p: Position| {
                    doc.buffer
                        .iter_at_line_offset(p.line, p.character)
                        .context("Invalid editor position")
                };
                let (start, end) = (at(span.start)?, at(span.end)?);
                ensure!(
                    doc.buffer.text(&start, &end, true) == old,
                    "Stale editor range"
                );
                offsets.push((start.offset(), end.offset()));
            }
            targets.push((doc, offsets));
        }
        for (doc, offsets) in targets {
            doc.buffer.begin_user_action();
            for (start, end) in offsets.into_iter().rev() {
                replace(
                    &doc,
                    doc.buffer.iter_at_offset(start),
                    doc.buffer.iter_at_offset(end),
                    new,
                );
            }
            doc.buffer.end_user_action();
        }
        if let Some(doc) = original {
            self.activate(doc);
        }
        self.status.set_text(&format!(
            "Renamed in {} files · review and save",
            changes.len()
        ));
        Ok(())
    }
}

fn complete(doc: &Rc<Document>, words: Vec<String>) {
    let iter = cursor(doc);
    let mut rect = doc.view.iter_location(&iter);
    let (x, y) = doc
        .view
        .buffer_to_window_coords(gtk::TextWindowType::Widget, rect.x(), rect.y());
    rect.set_x(x);
    rect.set_y(y);
    let popup = gtk::Popover::builder()
        .has_arrow(false)
        .position(gtk::PositionType::Bottom)
        .build();
    popup.set_parent(&doc.view);
    popup.set_pointing_to(Some(&rect));
    let list = gtk::ListBox::new();
    list.set_widget_name("completions");
    for word in words.iter().take(250) {
        list.append(&label(word, "filename"));
    }
    let pane = scroll(&list);
    pane.set_min_content_width(260);
    pane.set_min_content_height(220.min(words.len() as i32 * 32));
    popup.set_child(Some(&pane));
    let before = doc.text();
    let offset = iter.offset();
    list.connect_row_activated(glib::clone!(
        #[weak]
        doc,
        #[weak]
        popup,
        move |_, row| {
            let word = &words[row.index() as usize];
            popup.popdown();
            if doc.view.is_editable()
                && doc.buffer.cursor_position() == offset
                && doc.text() == before
            {
                let end = cursor(&doc);
                doc.buffer.begin_user_action();
                replace(&doc, word_start(end), end, word);
                doc.buffer.end_user_action();
                doc.view.grab_focus();
            }
        }
    ));
    popup.connect_closed(|popup| popup.unparent());
    popup.popup();
    if let Some(first) = list.row_at_index(0) {
        list.select_row(Some(&first));
        first.grab_focus();
    }
}
