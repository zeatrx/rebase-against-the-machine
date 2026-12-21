use crate::{Workbench, editor::Document, ui::*, workspace};
use serde::Deserialize;
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
    path::{Path, PathBuf},
    rc::Rc,
};

mod docker;

const DRIVER: &str = include_str!("debugger/driver.py");
const BREAKPOINT: &str = "debug-breakpoint";
const CURRENT: &str = "debug-current";

#[cfg(test)]
mod smoke;

// Keep the last line even if the tab (and therefore the buffer) is closed.
// Lines in the debugger protocol are one-based, GtkTextIter lines zero-based.
struct Breakpoint {
    path: PathBuf,
    line: i32,
    mark: sourceview5::Mark,
}

#[derive(Deserialize)]
struct Frame {
    path: PathBuf,
    line: i32,
    function: String,
    variables: String,
}

#[derive(Default)]
pub struct Debugger {
    points: RefCell<Vec<Breakpoint>>,
    session: RefCell<Option<Rc<Session>>>,
}

impl Debugger {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    pub fn running(&self) -> bool {
        self.session.borrow().as_ref().is_some_and(|s| s.live.get())
    }

    pub fn stop(&self) {
        if let Some(session) = self.session.borrow().as_ref() {
            session.stop();
        }
    }

    fn command(&self, action: &str) -> serde_json::Result<String> {
        let points = self.points.borrow();
        let locations: Vec<_> = points.iter().map(|p| (&p.path, p.line)).collect();
        serde_json::to_string(&(action, locations)).map(|line| line + "\n")
    }
}

fn breakpoint_mark(doc: &Document, line: i32) -> Option<sourceview5::Mark> {
    let iter = doc.buffer.iter_at_line(line - 1)?;
    let mark = sourceview5::Mark::builder()
        .category(BREAKPOINT)
        .left_gravity(false)
        .build();
    doc.buffer.add_mark(&mark, &iter);
    Some(mark)
}

impl Workbench {
    pub fn attach_debugger(self: &Rc<Self>, doc: &Rc<Document>) {
        if doc.path.extension().is_none_or(|ext| ext != "py") {
            return;
        }
        // Use the built-in marks renderer in place of the editor's padding.
        // The resolver inserts and removes its own, independent renderer.
        doc.view.set_left_margin(0);
        doc.view.set_show_line_marks(true);
        for (category, shape, color, priority) in [
            (
                BREAKPOINT,
                r##"<circle cx="9" cy="9" r="6" fill="#ee5267"/>"##,
                "rgba(238,82,103,0.12)",
                1,
            ),
            (
                CURRENT,
                r##"<path d="M4 2L16 9L4 16Z" fill="#e9ac28"/>"##,
                "rgba(233,172,40,0.26)",
                2,
            ),
        ] {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18">{shape}</svg>"#
            );
            let pixbuf =
                sourceview5::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(svg)).unwrap();
            let attrs = sourceview5::MarkAttributes::new();
            attrs.set_pixbuf(&pixbuf);
            attrs.set_background(&gtk::gdk::RGBA::parse(color).unwrap());
            doc.view.set_mark_attributes(category, &attrs, priority);
        }
        self.debugger.points.borrow_mut().retain_mut(|point| {
            if point.path != doc.path {
                return true;
            }
            let Some(mark) = breakpoint_mark(doc, point.line) else {
                return false;
            };
            point.mark = mark;
            true
        });
        doc.buffer.connect_changed(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |buffer| {
                for point in ide
                    .debugger
                    .points
                    .borrow_mut()
                    .iter_mut()
                    .filter(|p| p.path == doc.path)
                {
                    point.line = buffer.iter_at_mark(&point.mark).line() + 1;
                }
            }
        ));
        doc.view.connect_line_mark_activated(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |_, iter, button, _, presses| {
                if button == 1 && presses == 1 {
                    ide.toggle_at(&doc, iter.line() + 1);
                }
            }
        ));
    }

    pub fn toggle_breakpoint(self: &Rc<Self>) {
        if let Some(doc) = self.active() {
            let cursor = doc.buffer.iter_at_offset(doc.buffer.cursor_position());
            self.toggle_at(&doc, cursor.line() + 1);
        }
    }

    fn toggle_at(&self, doc: &Document, line: i32) {
        if doc.path.extension().is_none_or(|ext| ext != "py") {
            return;
        }
        let mut points = self.debugger.points.borrow_mut();
        let before = points.len();
        points.retain(|p| {
            if p.path == doc.path && p.line == line {
                doc.buffer.delete_mark(&p.mark);
                return false;
            }
            true
        });
        let change = if points.len() == before {
            let Some(mark) = breakpoint_mark(doc, line) else {
                return;
            };
            points.push(Breakpoint {
                path: doc.path.clone(),
                line,
                mark,
            });
            "added"
        } else {
            "removed"
        };
        let suffix = if self.debugger.running() {
            " · Applies on next resume"
        } else {
            ""
        };
        self.status.set_text(&format!(
            "Breakpoint {change} · {}:{line}{suffix}",
            name(&doc.path)
        ));
    }

    pub fn debug_file(self: &Rc<Self>) {
        if let Some(session) = self
            .debugger
            .session
            .borrow()
            .as_ref()
            .filter(|s| s.live.get())
        {
            session.window.present();
            return;
        }
        let Some(doc) = self
            .active()
            .filter(|doc| doc.path.extension().is_some_and(|ext| ext == "py"))
        else {
            return self.message("Cannot debug", "Open a Python file first.");
        };
        if !self.save_all() {
            return;
        }
        self.start_debug(
            &doc.path,
            &[
                workspace::python(&self.root).as_os_str(),
                "-u".as_ref(),
                "-c".as_ref(),
                DRIVER.as_ref(),
                doc.path.as_os_str(),
            ],
        );
    }

    fn start_debug(self: &Rc<Self>, file: &Path, args: &[&OsStr]) {
        let launcher = gio::SubprocessLauncher::new(
            gio::SubprocessFlags::STDIN_PIPE
                | gio::SubprocessFlags::STDOUT_PIPE
                | gio::SubprocessFlags::STDERR_PIPE,
        );
        launcher.set_cwd(&self.root);
        let child = match launcher.spawn(args) {
            Ok(child) => child,
            Err(error) => return self.message("Cannot start debugger", &error.to_string()),
        };
        if let Some(previous) = self.debugger.session.take() {
            previous.window.destroy();
        }
        let session = Session::new(self, file, child);
        self.debugger.session.replace(Some(session.clone()));
        session.window.present();
        session.watch(self);
        self.refresh_actions();
    }
}

struct Session {
    child: gio::Subprocess,
    live: Cell<bool>,
    window: gtk::Window,
    controls: gtk::Box,
    stop: gtk::Button,
    location: gtk::Button,
    status: gtk::Label,
    marker: gtk::Image,
    variables: gtk::TextView,
    output: gtk::TextView,
    frame: RefCell<Option<Frame>>,
    current: RefCell<Option<sourceview5::Mark>>,
}

fn text_view(name: &str) -> gtk::TextView {
    let view = gtk::TextView::builder()
        .editable(false)
        .monospace(true)
        .cursor_visible(false)
        .left_margin(14)
        .right_margin(14)
        .top_margin(10)
        .bottom_margin(10)
        .pixels_below_lines(3)
        .wrap_mode(gtk::WrapMode::Char)
        .build();
    view.set_widget_name(name);
    view
}

impl Session {
    fn new(ide: &Rc<Workbench>, file: &Path, child: gio::Subprocess) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title(format!("Debug · {}", name(file)))
            .transient_for(&ide.window.upgrade().unwrap())
            .destroy_with_parent(true)
            .default_width(540)
            .default_height(420)
            .build();
        window.add_css_class("workbench");
        window.set_widget_name("debugger");
        let panel = column(0);
        panel.add_css_class("console");
        let layer = gtk::Overlay::new();
        layer.set_child(Some(&panel));
        window.set_child(Some(&layer));
        let bar = row(4);
        bar.add_css_class("bar");
        let controls = row(3);
        controls.set_sensitive(false);
        bar.append(&controls);
        bar.append(&flexible("", "spacer"));
        let stop = gtk::Button::with_label("Stop");
        stop.set_widget_name("debug-stop");
        stop.add_css_class("problem");
        bar.append(&stop);
        panel.append(&bar);
        let info = row(8);
        info.add_css_class("bar");
        let marker = icon("debug", 18);
        info.append(&marker);
        let status = flexible("Running…", "strong");
        status.set_widget_name("debug-status");
        info.append(&status);
        let location = gtk::Button::with_label("Show line");
        location.set_widget_name("debug-location");
        location.set_sensitive(false);
        info.append(&location);
        panel.append(&info);
        let variables = text_view("debug-variables");
        let output = text_view("debug-output");
        let split = gtk::Paned::new(gtk::Orientation::Vertical);
        split.set_position(155);
        split.set_wide_handle(true);
        for (title, view) in [("Local variables", &variables), ("Output", &output)] {
            let pane = column(0);
            let heading = label(title, "muted");
            heading.add_css_class("crumb");
            pane.append(&heading);
            pane.append(&scroll(view));
            if view == &variables {
                split.set_start_child(Some(&pane));
            } else {
                split.set_end_child(Some(&pane));
            }
        }
        panel.append(&split);
        let session = Rc::new(Self {
            child,
            live: Cell::new(true),
            window,
            controls,
            stop,
            location,
            status,
            marker,
            variables,
            output,
            frame: RefCell::default(),
            current: RefCell::default(),
        });
        for (title, action) in [
            ("Continue", "continue"),
            ("Step into", "into"),
            ("Step over", "over"),
            ("Step out", "out"),
        ] {
            let button = gtk::Button::with_label(title);
            button.set_widget_name(&format!("debug-{action}"));
            if action == "continue" {
                button.add_css_class("stage");
            }
            button.connect_clicked(glib::clone!(
                #[weak]
                session,
                #[weak]
                ide,
                move |_| session.resume(&ide, action)
            ));
            session.controls.append(&button);
        }
        session.location.connect_clicked(glib::clone!(
            #[weak]
            session,
            #[weak]
            ide,
            move |_| session.jump(&ide)
        ));
        session.stop.connect_clicked(glib::clone!(
            #[weak]
            session,
            move |_| session.stop()
        ));
        session.window.connect_close_request(glib::clone!(
            #[weak]
            session,
            #[weak]
            ide,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                session.stop();
                ide.debugger.session.take();
                glib::Propagation::Proceed
            }
        ));
        session
    }

    fn jump(&self, ide: &Rc<Workbench>) {
        let frame = self.frame.borrow();
        let Some(frame) = frame.as_ref() else { return };
        if ide.active().is_none_or(|doc| doc.path != frame.path) {
            ide.open_file(&frame.path);
        }
        if let Some(doc) = ide.active().filter(|doc| doc.path == frame.path)
            && let Some(iter) = doc.buffer.iter_at_line(frame.line - 1)
        {
            self.clear_mark();
            self.current
                .replace(Some(doc.buffer.create_source_mark(None, CURRENT, &iter)));
            doc.jump(frame.line - 1);
        }
    }

    fn clear_mark(&self) {
        if let Some(mark) = self.current.take()
            && let Some(buffer) = mark.buffer()
        {
            buffer.delete_mark(&mark);
        }
    }

    fn pause(&self, ide: &Rc<Workbench>, frame: Frame) {
        let file = frame.path.strip_prefix(&ide.root).unwrap_or(&frame.path);
        let text = format!(
            "Paused · {}:{} · {}",
            file.display(),
            frame.line,
            frame.function
        );
        self.status.set_text(&text);
        self.status.set_tooltip_text(Some(&text));
        if frame.variables.is_empty() {
            self.variables.buffer().set_text("No local variables");
        } else {
            self.variables
                .buffer()
                .set_text(&frame.variables.replace('\0', "�"));
        }
        self.frame.replace(Some(frame));
        self.jump(ide);
        self.controls.set_sensitive(true);
        self.location.set_sensitive(true);
    }

    fn clear_frame(&self, status: &str) {
        self.clear_mark();
        self.frame.take();
        self.status.set_text(status);
        self.status.set_tooltip_text(None);
        self.controls.set_sensitive(false);
        self.location.set_sensitive(false);
        self.variables.buffer().set_text("");
    }

    fn resume(self: &Rc<Self>, ide: &Workbench, action: &str) {
        if self.frame.borrow().is_none() {
            return;
        }
        let request = match ide.debugger.command(action) {
            Ok(request) => request,
            Err(error) => return ide.message("Cannot send breakpoints", &error.to_string()),
        };
        self.clear_frame("Running…");
        let pipe = self.child.stdin_pipe().unwrap();
        let session = self.clone();
        glib::spawn_future_local(async move {
            if let Err((_, error)) = pipe
                .write_all_future(request, glib::Priority::DEFAULT)
                .await
            {
                session.append(&error.to_string());
                session.stop();
            }
        });
    }

    fn stop(&self) {
        if self.live.replace(false) {
            self.child.force_exit();
            self.clear_frame("Stopped");
            self.stop.set_sensitive(false);
        }
    }

    fn append(&self, text: &str) {
        let buf = self.output.buffer();
        buf.insert(&mut buf.end_iter(), &text.replace('\0', "�"));
        if buf.char_count() > 250_000 {
            buf.delete(&mut buf.start_iter(), &mut buf.iter_at_offset(50_000));
        }
        self.output
            .scroll_to_iter(&mut buf.end_iter(), 0., false, 0., 0.);
    }

    fn watch(self: &Rc<Self>, ide: &Rc<Workbench>) {
        let stream = self.child.stderr_pipe().unwrap();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut pending = Vec::new();
            while let Ok(bytes) = stream
                .read_bytes_future(8192, glib::Priority::DEFAULT_IDLE)
                .await
            {
                let Some(session) = weak.upgrade() else {
                    return;
                };
                pending.extend_from_slice(&bytes);
                let end = match std::str::from_utf8(&pending) {
                    Err(e) if e.error_len().is_none() && !bytes.is_empty() => e.valid_up_to(),
                    _ => pending.len(),
                };
                session.append(&String::from_utf8_lossy(&pending[..end]));
                pending.drain(..end);
                if bytes.is_empty() {
                    break;
                }
            }
        });
        let events = gio::DataInputStream::new(&self.child.stdout_pipe().unwrap());
        let session = self.clone();
        let ide = Rc::downgrade(ide);
        glib::spawn_future_local(async move {
            while session.live.get() {
                let event = events.read_line_utf8_future(glib::Priority::DEFAULT).await;
                let Some(ide) = ide.upgrade().filter(|_| session.live.get()) else {
                    session.stop();
                    break;
                };
                let frame = match event {
                    Ok(Some(line)) => {
                        serde_json::from_str::<Frame>(&line).map_err(|e| e.to_string())
                    }
                    Ok(None) => break,
                    Err(error) => Err(error.to_string()),
                };
                match frame {
                    Ok(frame) if frame.line > 0 && frame.path.starts_with(&ide.root) => {
                        session.pause(&ide, frame)
                    }
                    result => {
                        session.append(
                            &result
                                .err()
                                .unwrap_or_else(|| "Invalid debug location".into()),
                        );
                        session.stop();
                    }
                }
            }
            let result = session.child.wait_future().await;
            let success = result.is_ok() && session.child.is_successful();
            let status = match result {
                Err(error) => error.to_string(),
                Ok(()) if session.child.has_exited() => {
                    format!("Finished with exit code {}", session.child.exit_status())
                }
                Ok(()) => "Stopped".into(),
            };
            if session.live.replace(false) {
                if let Some(ide) = ide.upgrade() {
                    crate::feedback::show(&ide, &session.marker, None, success);
                }
                session.clear_frame(&status);
                session.stop.set_sensitive(false);
            }
            if let Some(ide) = ide.upgrade() {
                ide.refresh_actions();
            }
        });
    }
}

impl Drop for Debugger {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::Write,
        process::{Command, Stdio},
    };

    type Request<'a> = (&'a str, Vec<(&'a Path, i32)>);

    fn run(root: &Path, script: &str, commands: &[Request<'_>]) -> (Vec<Frame>, String) {
        let file = root.join("main.py");
        fs::write(&file, script).unwrap();
        let mut child = Command::new(workspace::python(root))
            .current_dir(root)
            .args(["-u", "-c", DRIVER])
            .arg(file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        for request in commands {
            writeln!(input, "{}", serde_json::to_string(request).unwrap()).unwrap();
        }
        drop(input);
        let output = child.wait_with_output().unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{log}");
        let frames = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (frames, log)
    }

    #[test]
    fn step_across_files_and_inspect_locals() {
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("helper.py");
        fs::write(
            &helper,
            "def double(n):\n    value = n * 2\n    return value\n",
        )
        .unwrap();
        let (frames, log) = run(
            dir.path(),
            "from helper import double\nx = double(21)\ny = double(x)\nprint(y)\n",
            &[
                ("over", vec![]),
                ("into", vec![]),
                ("over", vec![]),
                ("out", vec![]),
                ("over", vec![]),
                ("continue", vec![]),
            ],
        );
        assert_eq!(
            frames.iter().map(|f| f.line).collect::<Vec<_>>(),
            [1, 2, 2, 3, 3, 4]
        );
        assert_eq!(frames[2].path, helper);
        assert_eq!(frames[2].function, "double");
        assert!(frames[2].variables.contains("n : int = 21"));
        assert!(frames[3].variables.contains("value : int = 42"));
        assert!(frames[4].variables.contains("x : int = 42"));
        assert_eq!(log, "84\n");
    }

    #[test]
    fn resume_replaces_breakpoints_and_separates_program_io() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.py");
        let (frames, log) = run(
            dir.path(),
            "import os\nos.write(1, b'{}')\nfor i in range(3):\n    print(i)\nprint('✓')\n",
            &[
                ("continue", vec![(&file, 4)]),
                ("continue", vec![(&file, 5)]),
                ("continue", vec![]),
            ],
        );
        assert_eq!(frames.iter().map(|f| f.line).collect::<Vec<_>>(), [1, 4, 5]);
        assert_eq!(log, "{}0\n1\n2\n✓\n");
    }

    #[test]
    fn disconnected_controller_does_not_run_paused_code() {
        let dir = tempfile::tempdir().unwrap();
        let (frames, log) = run(dir.path(), "raise RuntimeError('must not execute')\n", &[]);
        assert_eq!(frames.len(), 1);
        assert!(log.is_empty());
    }
}
