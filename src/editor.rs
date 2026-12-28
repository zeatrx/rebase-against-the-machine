use crate::{conflicts::MergeView, ui::*, workspace};
use sourceview5::{self as source, gio, glib, gtk, prelude::*};
use std::{
    cell::{Cell, RefCell},
    io,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

pub struct Document {
    pub path: PathBuf,
    pub view: source::View,
    pub buffer: source::Buffer,
    pub page: gtk::Box,
    pub merge_left: gtk::Paned,
    pub merge_right: gtk::Paned,
    pub result: gtk::Box,
    pub merge_panel: gtk::Box,
    pub merge: RefCell<Option<MergeView>>,
    pub tab: gtk::Box,
    pub select: gtk::Button,
    pub close: gtk::Button,
    pub search: source::SearchContext,
    pub diagnostic: gtk::Button,
    pub vim: RefCell<Option<crate::vim::Bindings>>,
    revision: Cell<u64>,
    saved: RefCell<String>,
    crlf: bool,
}

impl Document {
    pub fn new(path: PathBuf, text: String) -> Rc<Self> {
        let crlf = text.contains("\r\n") && !text.replace("\r\n", "").contains('\n');
        let buffer = source::Buffer::new(None);
        buffer.set_implicit_trailing_newline(false);
        let langs = source::LanguageManager::default();
        let language = langs.guess_language(Some(&path), None);
        buffer.set_language(language.as_ref());
        buffer.set_enable_undo(false);
        if crlf {
            buffer.set_text(&text.replace("\r\n", "\n"));
        } else {
            buffer.set_text(&text);
        }
        buffer.set_enable_undo(true);
        buffer.set_modified(false);
        buffer.place_cursor(&buffer.start_iter());

        let view = source::View::with_buffer(&buffer);
        view.add_css_class("code");
        view.set_monospace(true);
        view.set_auto_indent(true);
        view.set_smart_backspace(true);
        view.set_enable_snippets(true);
        view.set_left_margin(14);
        view.set_right_margin(16);
        view.set_top_margin(12);
        view.set_bottom_margin(24);
        let words = source::CompletionWords::new(Some("Document"));
        words.register(&buffer);
        view.completion().add_provider(&words);
        let settings = source::SearchSettings::new();
        settings.set_wrap_around(true);
        let search = source::SearchContext::new(&buffer, Some(&settings));
        let page = column(0);
        let merge_panel = column(0);
        page.append(&merge_panel);
        let merge_left = gtk::Paned::new(gtk::Orientation::Horizontal);
        let merge_right = gtk::Paned::new(gtk::Orientation::Horizontal);
        for split in [&merge_left, &merge_right] {
            split.add_css_class("merge-split");
            split.set_wide_handle(true);
            split.set_shrink_start_child(false);
            split.set_shrink_end_child(false);
        }
        let result = column(0);
        result.append(&scroll(&view));
        merge_right.set_start_child(Some(&result));
        merge_left.set_end_child(Some(&merge_right));
        page.append(&merge_left);
        let diagnostic = gtk::Button::new();
        diagnostic.add_css_class("diagnostic");
        diagnostic.set_visible(false);
        page.append(&diagnostic);

        let tab = row(0);
        tab.add_css_class("tab");
        let content = row(8);
        content.append(&file_icon(&path));
        let title = flexible(&name(&path), "filename");
        title.set_hexpand(false);
        title.set_width_chars(name(&path).chars().count().min(20) as i32);
        title.set_max_width_chars(24);
        content.append(&title);
        let select = gtk::Button::builder()
            .child(&content)
            .tooltip_text(path.to_string_lossy())
            .build();
        let close = button("close", "Close file  ·  Ctrl+W");
        close.add_css_class("small");
        tab.append(&select);
        tab.append(&close);
        let doc = Rc::new(Self {
            path,
            view,
            buffer,
            page,
            merge_left,
            merge_right,
            result,
            merge_panel,
            merge: RefCell::default(),
            tab,
            select,
            close,
            search,
            diagnostic,
            vim: RefCell::default(),
            revision: Cell::new(0),
            saved: RefCell::new(text),
            crlf,
        });
        doc.buffer.connect_modified_changed(glib::clone!(
            #[weak]
            doc,
            move |buffer| {
                if buffer.is_modified() {
                    doc.tab.add_css_class("dirty");
                } else {
                    doc.tab.remove_css_class("dirty");
                }
            }
        ));
        if doc.path.extension().is_some_and(|ext| ext == "py") {
            doc.watch_syntax();
        }
        doc.buffer.connect_changed(glib::clone!(
            #[weak]
            doc,
            move |_| doc.queue_merge_update()
        ));
        doc.buffer.connect_cursor_position_notify(glib::clone!(
            #[weak]
            doc,
            move |_| doc.focus_merge_block()
        ));
        doc.view
            .vadjustment()
            .unwrap()
            .connect_value_changed(glib::clone!(
                #[weak]
                doc,
                move |adjustment| doc.sync_merge_scroll(adjustment.value())
            ));
        doc
    }

    fn watch_syntax(self: &Rc<Self>) {
        let tag = gtk::TextTag::builder()
            .name("syntax-error")
            .underline(gtk::pango::Underline::Error)
            .underline_rgba(&gtk::gdk::RGBA::new(1., 0.4, 0.45, 1.))
            .build();
        self.buffer.tag_table().add(&tag);
        let line = Rc::new(Cell::new(0));
        self.diagnostic.connect_clicked(glib::clone!(
            #[weak(rename_to = doc)]
            self,
            #[strong]
            line,
            move |_| doc.jump(line.get())
        ));
        let check = glib::clone!(
            #[weak(rename_to = doc)]
            self,
            move || {
                let revision = doc.revision.get() + 1;
                doc.revision.set(revision);
                let weak = Rc::downgrade(&doc);
                let line = line.clone();
                glib::timeout_add_local_once(Duration::from_millis(450), move || {
                    let Some(doc) = weak.upgrade().filter(|d| d.revision.get() == revision) else {
                        return;
                    };
                    let source = doc.text();
                    if doc.merge.borrow().is_some()
                        && workspace::merge::first_marker_line(&source).is_some()
                    {
                        doc.clear_diagnostic();
                        return;
                    }
                    glib::spawn_future_local(async move {
                        let result = check_syntax(source).await;
                        if doc.revision.get() != revision {
                            return;
                        }
                        let buf = &doc.buffer;
                        buf.remove_tag_by_name("syntax-error", &buf.start_iter(), &buf.end_iter());
                        let (number, message) = match result {
                            Ok(Some(error)) => error,
                            Err(error) => (0, format!("Syntax check unavailable: {error}")),
                            Ok(None) => {
                                doc.diagnostic.set_visible(false);
                                return;
                            }
                        };
                        line.set(number);
                        if let Some(start) = buf.iter_at_line(number) {
                            let mut end = start;
                            if !end.ends_line() {
                                end.forward_to_line_end();
                            }
                            buf.apply_tag_by_name("syntax-error", &start, &end);
                        }
                        doc.diagnostic
                            .set_child(Some(&flexible(&message, "problem")));
                        doc.diagnostic.set_tooltip_text(Some(&message));
                        doc.diagnostic.set_visible(true);
                    });
                });
            }
        );
        check();
        self.buffer.connect_changed(move |_| check());
    }

    pub fn clear_diagnostic(&self) {
        self.diagnostic.set_visible(false);
        if self.buffer.tag_table().lookup("syntax-error").is_some() {
            self.buffer.remove_tag_by_name(
                "syntax-error",
                &self.buffer.start_iter(),
                &self.buffer.end_iter(),
            );
        }
    }

    pub fn text(&self) -> String {
        let text = self
            .buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), true);
        if self.crlf {
            text.replace('\n', "\r\n")
        } else {
            text.into()
        }
    }

    pub fn dirty(&self) -> bool {
        self.buffer.is_modified() && self.text() != *self.saved.borrow()
    }

    pub fn save(&self) -> io::Result<()> {
        if self.buffer.is_modified() {
            let text = self.text();
            workspace::save(&self.path, &self.saved.borrow(), &text)?;
            self.saved.replace(text);
            self.buffer.set_modified(false);
        }
        Ok(())
    }

    pub fn saved_text_matches(&self, disk: &str) -> bool {
        *self.saved.borrow() == disk
    }

    pub fn saved_text(&self) -> String {
        self.saved.borrow().clone()
    }

    pub fn record_save(&self, text: String) {
        self.buffer.set_modified(self.text() != text);
        self.saved.replace(text);
    }

    pub fn position(&self) -> String {
        let iter = self.buffer.iter_at_offset(self.buffer.cursor_position());
        let width = self.view.tab_width();
        let indentation = if self.view.is_insert_spaces_instead_of_tabs() {
            format!("{width} space{}", if width == 1 { "" } else { "s" })
        } else {
            format!("Tabs: {width}")
        };
        format!(
            "Ln {}, Col {}     {}     UTF-8     {indentation}",
            iter.line() + 1,
            self.view.visual_column(&iter) + 1,
            if self.crlf { "CRLF" } else { "LF" }
        )
    }

    pub fn jump(&self, line: i32) {
        if let Some(mut iter) = self.buffer.iter_at_line(line) {
            self.buffer.place_cursor(&iter);
            self.view.scroll_to_iter(&mut iter, 0.1, true, 0., 0.35);
            self.view.grab_focus();
        }
    }

    pub fn find(&self, query: &str, next: bool) -> bool {
        self.search.settings().set_search_text(Some(query));
        let cursor = self.buffer.iter_at_offset(self.buffer.cursor_position());
        let start = if next {
            cursor
        } else {
            self.buffer.selection_bounds().map_or(cursor, |(a, _)| a)
        };
        if let Some((mut a, b, _)) = self.search.forward(&start) {
            self.buffer.select_range(&b, &a);
            self.view.scroll_to_iter(&mut a, 0.1, false, 0., 0.);
            true
        } else {
            false
        }
    }
}

// Use the system interpreter in isolated mode: opening a project must never
// import its packages or execute its virtual environment's startup hooks.
async fn check_syntax(text: String) -> Result<Option<(i32, String)>, glib::Error> {
    const CHECK: &str = r#"
import sys
try:
    compile(sys.stdin.buffer.read().decode("utf-8-sig"), "<editor>", "exec")
except SyntaxError as e:
    print(e.lineno or 1)
    print(e.msg)
"#;
    let checker = gio::Subprocess::newv(
        &[
            "python3".as_ref(),
            "-I".as_ref(),
            "-S".as_ref(),
            "-c".as_ref(),
            CHECK.as_ref(),
        ],
        gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE,
    )?;
    let (stdout, _) = checker
        .communicate_future(Some(&glib::Bytes::from_owned(text)))
        .await?;
    let Some(bytes) = stdout else { return Ok(None) };
    let output = String::from_utf8_lossy(&bytes);
    let Some((line, message)) = output.trim().split_once('\n') else {
        return Ok(None);
    };
    let n = line.parse::<i32>().unwrap_or(1);
    Ok(Some((n - 1, format!("Line {n}   ·   {}", message.trim()))))
}
