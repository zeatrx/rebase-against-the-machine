use crate::{Document, Workbench, ui::*};
use sourceview5::{VimIMContext, glib, gtk, prelude::*};
use std::rc::Rc;

pub struct Bindings {
    keys: gtk::EventControllerKey,
    bar: gtk::Box,
}

impl Drop for Document {
    fn drop(&mut self) {
        // Vim owns marks in this buffer. Drop the controller before the view
        // and buffer, or Vim will try to remove already-deleted marks.
        if let Some(vim) = self.vim.take() {
            self.view.remove_controller(&vim.keys);
        }
    }
}

impl Workbench {
    pub fn configure_vim(self: &Rc<Self>, doc: &Rc<Document>, enabled: bool) {
        if !enabled || !doc.view.is_editable() {
            if let Some(vim) = doc.vim.take() {
                doc.view.remove_controller(&vim.keys);
                doc.page.remove(&vim.bar);
                doc.view.set_overwrite(false);
            }
            return;
        }
        if doc.vim.borrow().is_some() {
            return;
        }
        let context = VimIMContext::new();
        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(&context));
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        doc.view.add_controller(keys.clone());
        context.set_client_widget(Some(&doc.view));

        // Keep the command line with its editor, including in a split or when
        // the workbench status bar is hidden.
        let bar = row(10);
        bar.add_css_class("vim-bar");
        bar.append(&label("VIM", "strong"));
        let mode = flexible("", "vim-mode");
        mode.set_ellipsize(gtk::pango::EllipsizeMode::Start);
        context
            .bind_property("command-bar-text", &mode, "label")
            .transform_to(|_, value: Option<String>| {
                Some(
                    value
                        .filter(|v| !v.is_empty())
                        .unwrap_or_else(|| "NORMAL".into()),
                )
            })
            .sync_create()
            .build();
        bar.append(&mode);
        let pending = label("", "muted");
        pending.set_ellipsize(gtk::pango::EllipsizeMode::End);
        pending.set_max_width_chars(16);
        context
            .bind_property("command-text", &pending, "label")
            .sync_create()
            .build();
        bar.append(&pending);
        doc.page.append(&bar);
        context.connect_execute_command(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            #[upgrade_or]
            false,
            move |_, command| {
                match command.trim() {
                    ":w" | ":write" => {
                        ide.save_explicit(&doc);
                    }
                    ":wa" | ":wall" => ide.status_feedback(ide.save_all()),
                    ":q" | ":quit" | ":wq" | ":x" => {
                        if matches!(command.trim(), ":wq" | ":x") && !ide.save_explicit(&doc) {
                            return true;
                        }
                        // Finish dispatching the key before unparenting its view.
                        glib::idle_add_local_once(move || {
                            ide.request_close(Some(doc));
                        });
                    }
                    _ => return false,
                }
                true
            }
        ));
        context.connect_edit(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            move |_, _, path| {
                let path = path.map(|p| ide.root.join(p));
                glib::idle_add_local_once(move || {
                    if let Some(path) = path {
                        ide.open_file(&path);
                    } else {
                        ide.reload_clean_documents();
                    }
                });
            }
        ));
        doc.vim.replace(Some(Bindings { keys, bar }));
    }
}
