use crate::{Workbench, editor::Document, ui::*, workspace};
use sourceview5::{glib, gtk, prelude::*};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    rc::Rc,
};

fn versions(dir: &Path) -> io::Result<Vec<(i64, PathBuf)>> {
    let mut entries = Vec::new();
    if !dir.exists() {
        return Ok(entries);
    }
    for item in fs::read_dir(dir)? {
        let item = item?;
        if item.file_type()?.is_file()
            && let Some(time) = item
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<i64>().ok())
        {
            entries.push((time, item.path()));
        }
    }
    entries.sort_unstable_by_key(|(time, _)| std::cmp::Reverse(*time));
    Ok(entries)
}

fn store(dir: &Path, text: &str) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.persist_noclobber(dir.join(glib::real_time().to_string()))?;
    let mut size = 0;
    for (i, (_, path)) in versions(dir)?.into_iter().enumerate() {
        size += path.metadata()?.len();
        if i >= 20 || size > 16 * 1024 * 1024 {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

impl Workbench {
    fn history_for(&self, doc: &Document) -> PathBuf {
        let id = blake3::hash(doc.path.as_os_str().as_encoded_bytes());
        self.appearance.history_dir().join(id.to_hex().as_str())
    }

    pub fn remember(&self, doc: &Document, text: &str) {
        if let Err(e) = store(&self.history_for(doc), text) {
            self.status
                .set_text(&format!("Saved, but local history is unavailable: {e}"));
        }
    }

    pub fn local_history(self: &Rc<Self>) {
        let Some(doc) = self.active() else { return };
        let entries = match versions(&self.history_for(&doc)) {
            Ok(entries) if !entries.is_empty() => entries,
            Ok(_) => {
                return self.message(
                    "No earlier versions",
                    "Each time you save a change, the previous version is kept here.",
                );
            }
            Err(e) => return self.message("Cannot load local history", &e.to_string()),
        };
        let dialog = gtk::Window::builder()
            .title(format!("Local History — {}", name(&doc.path)))
            .modal(true)
            .destroy_with_parent(true)
            .transient_for(&self.window.upgrade().unwrap())
            .default_width(860)
            .default_height(530)
            .build();
        dialog.set_widget_name("history");
        dialog.add_css_class("workbench");
        let body = column(8);
        body.add_css_class("palette");
        let times = gtk::ListBox::new();
        for (time, _) in &entries {
            let date = glib::DateTime::from_unix_local(time / 1_000_000)
                .and_then(|d| d.format("%b %d, %Y  ·  %H:%M:%S"))
                .unwrap_or_default();
            times.append(&label(&date, "timestamp"));
        }
        let preview = sourceview5::Buffer::new(None);
        preview.set_language(doc.buffer.language().as_ref());
        preview.set_enable_undo(false);
        let view = sourceview5::View::with_buffer(&preview);
        view.set_editable(false);
        view.set_monospace(true);
        self.appearance.style_view(&view);
        let content = row(10);
        let rail = scroll(&times);
        rail.set_hexpand(false);
        rail.set_propagate_natural_width(true);
        content.append(&rail);
        content.append(&scroll(&view));
        body.append(&content);
        let bar = row(8);
        bar.append(&flexible(
            "Restore into the editor, then review and save. Ctrl+Z undoes a restore.",
            "muted",
        ));
        let restore = gtk::Button::with_label("Restore in editor");
        restore.set_widget_name("restore-version");
        restore.add_css_class("stage");
        bar.append(&restore);
        body.append(&bar);
        dialog.set_child(Some(&body));
        times.connect_row_selected(glib::clone!(
            #[strong]
            preview,
            #[strong]
            restore,
            move |_, selected| {
                let Some(selected) = selected else { return };
                let result = workspace::read_text(&entries[selected.index() as usize].1);
                restore.set_sensitive(result.is_ok());
                match result {
                    Ok(text) => preview.set_text(&text.replace("\r\n", "\n")),
                    Err(e) => preview.set_text(&e.to_string()),
                }
                preview.place_cursor(&preview.start_iter());
            }
        ));
        times.select_row(times.row_at_index(0).as_ref());
        restore.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            dialog,
            move |_| {
                if !doc.view.is_editable() {
                    return;
                }
                let text = preview.text(&preview.start_iter(), &preview.end_iter(), true);
                let buf = &doc.buffer;
                buf.begin_user_action();
                buf.delete(&mut buf.start_iter(), &mut buf.end_iter());
                buf.insert(&mut buf.start_iter(), &text);
                buf.end_user_action();
                dialog.close();
                doc.jump(0);
                ide.status_feedback(true);
            }
        ));
        dialog.present();
    }
}

#[test]
fn history_retains_recent_versions() {
    let dir = tempfile::tempdir().unwrap();
    for n in 1..=20 {
        fs::write(dir.path().join(n.to_string()), "previous").unwrap();
    }
    store(dir.path(), "current").unwrap();
    let saved = versions(dir.path()).unwrap();
    assert_eq!(saved.len(), 20);
    assert_eq!(fs::read_to_string(&saved[0].1).unwrap(), "current");
    assert_eq!(saved.last().unwrap().0, 2);
}
