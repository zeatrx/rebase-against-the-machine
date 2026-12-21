use crate::{Workbench, editor::Document, ui::*, workspace};
use sourceview5::{gtk, prelude::*};
use std::rc::Rc;

impl Workbench {
    pub fn is_pinned(&self, doc: &Document) -> bool {
        self.pinned
            .borrow()
            .as_ref()
            .is_some_and(|d| d.path == doc.path)
    }

    // Reparent the whole document so the two panes keep independent cursors,
    // undo stacks, language tools and merge controls.
    pub fn toggle_split(self: &Rc<Self>) {
        let Some(doc) = self.active() else { return };
        if self.pinned.borrow().is_some() {
            self.join_editors();
            self.activate(doc);
            return;
        }
        let other = self
            .docs
            .borrow()
            .iter()
            .rev()
            .find(|d| d.path != doc.path)
            .cloned();
        let side = column(0);
        let heading = row(8);
        heading.add_css_class("bar");
        heading.append(&file_icon(&doc.path));
        heading.append(&flexible(&name(&doc.path), "strong"));
        heading.append(&action("close", "Join editors", "win.split"));
        side.append(&heading);
        self.stack.remove(&doc.page);
        side.append(&doc.page);
        self.pinned.replace(Some(doc.clone()));
        doc.tab.add_css_class("pinned");
        self.editors.set_end_child(Some(&side));
        self.editors.set_position(self.editors.width() / 2);
        if let Some(other) = other {
            self.activate(other);
        } else {
            self.stack.set_visible_child_name("empty");
            doc.view.grab_focus();
            self.status
                .set_text("Open another file to edit on the left");
        }
    }

    pub fn join_editors(&self) {
        let Some(doc) = self.pinned.take() else {
            return;
        };
        let side = self
            .editors
            .end_child()
            .unwrap()
            .downcast::<gtk::Box>()
            .unwrap();
        side.remove(&doc.page);
        self.editors.set_end_child(gtk::Widget::NONE);
        doc.tab.remove_css_class("pinned");
        self.stack.add_child(&doc.page);
    }

    pub fn reload_clean_documents(self: &Rc<Self>) {
        let active = self.active();
        let docs = self.docs.borrow().clone();
        for doc in docs {
            if doc.dirty() {
                continue;
            }
            let path = &doc.path;
            let disk = path
                .canonicalize()
                .ok()
                .filter(|p| p == path)
                .and_then(|_| workspace::read_text(path).ok());
            if disk.as_ref().is_some_and(|s| doc.saved_text_matches(s))
                && doc.merge.borrow().is_none()
            {
                continue;
            }
            let line = doc
                .buffer
                .iter_at_offset(doc.buffer.cursor_position())
                .line();
            self.remove(&doc);
            if disk.is_some() {
                self.open_file(path);
                if let Some(updated) = self.active().filter(|d| d.path == *path) {
                    updated.jump(line.min(updated.buffer.line_count() - 1));
                }
            }
        }
        if let Some(doc) = active.filter(|d| d.path.is_file()) {
            self.open_file(&doc.path);
        }
        self.show_project();
    }
}
