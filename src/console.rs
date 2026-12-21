use crate::{Workbench, ui::*, workspace};
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
    path::Path,
    rc::{Rc, Weak},
    time::Instant,
};

pub struct Console {
    pub panel: gtk::Box,
    title: gtk::Label,
    marker: gtk::Image,
    stopped: Cell<bool>,
    output: gtk::TextView,
    input: gtk::Entry,
    process: RefCell<Option<gio::Subprocess>>,
    links: RefCell<Weak<Workbench>>,
}

// Ruff's concise output and pytest tracebacks start with path:line:.
fn location(line: &str) -> Option<(&str, i32)> {
    let (path, rest) = line.trim_start().split_once(':')?;
    let (number, _) = rest.split_once(':')?;
    let number = number.parse::<i32>().ok()?;
    if number <= 0 || !path.ends_with(".py") && !path.ends_with(".pyi") {
        return None;
    }
    Some((path, number - 1))
}

impl Console {
    pub fn text(&self) -> String {
        let buf = self.output.buffer();
        buf.text(&buf.start_iter(), &buf.end_iter(), true).into()
    }

    pub fn new() -> Rc<Self> {
        let panel = column(0);
        panel.add_css_class("console");
        let bar = row(9);
        bar.add_css_class("bar");
        let marker = icon("console", 17);
        bar.append(&marker);
        bar.append(&label("Run", "strong"));
        let title = flexible("", "muted");
        bar.append(&title);
        let clear = button("clear", "Clear console");
        bar.append(&clear);
        bar.append(&action("minus", "Hide console  ·  Alt+4", "win.console"));
        panel.append(&bar);
        let output = gtk::TextView::builder()
            .editable(false)
            .monospace(true)
            .cursor_visible(false)
            .left_margin(16)
            .top_margin(12)
            .bottom_margin(12)
            .pixels_below_lines(3)
            .wrap_mode(gtk::WrapMode::Char)
            .build();
        let buffer = output.buffer();
        buffer.tag_table().add(
            &gtk::TextTag::builder()
                .name("location")
                .underline(gtk::pango::Underline::Single)
                .build(),
        );
        clear.connect_clicked(move |_| buffer.set_text(""));
        let scrolled = scroll(&output);
        // Follow streamed output after layout. An animated scroll per write can
        // leave GTK's adjustment mid-transition when the console is hidden.
        scrolled.vadjustment().connect_upper_notify(|adjustment| {
            glib::idle_add_local_once(glib::clone!(
                #[weak]
                adjustment,
                move || {
                    adjustment.set_value(adjustment.upper() - adjustment.page_size());
                }
            ));
        });
        panel.append(&scrolled);
        let input = gtk::Entry::builder()
            .placeholder_text("Send input to Python  ↵")
            .visible(false)
            .build();
        panel.append(&input);
        panel.set_visible(false);
        let console = Rc::new(Self {
            panel,
            title,
            marker,
            stopped: Cell::new(false),
            output,
            input,
            process: RefCell::default(),
            links: RefCell::default(),
        });
        let click = gtk::GestureClick::new();
        click.set_button(1);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_released(glib::clone!(
            #[weak]
            console,
            move |_, _, x, y| {
                let Some(ide) = console.links.borrow().upgrade() else {
                    return;
                };
                let view = &console.output;
                let (x, y) =
                    view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
                let Some(mut start) = view.iter_at_location(x, y) else {
                    return;
                };
                start.set_line_offset(0);
                let mut end = start;
                if !end.ends_line() {
                    end.forward_to_line_end();
                }
                let text = start.text(&end);
                if let Some((file, line)) = location(&text)
                    && let Ok(path) = ide.root.join(file).canonicalize()
                    && path.starts_with(&ide.root)
                    && path.is_file()
                {
                    ide.open_file(&path);
                    if let Some(doc) = ide.active().filter(|d| d.path == path) {
                        doc.jump(line);
                    }
                }
            }
        ));
        console.output.add_controller(click);
        console.input.connect_activate(glib::clone!(
            #[weak]
            console,
            move |entry| {
                let Some(pipe) = console
                    .process
                    .borrow()
                    .as_ref()
                    .and_then(|p| p.stdin_pipe())
                else {
                    return;
                };
                let line = format!("{}\n", entry.text());
                entry.set_text("");
                console.append(&line);
                glib::spawn_future_local(async move {
                    if let Err((_, error)) =
                        pipe.write_all_future(line, glib::Priority::DEFAULT).await
                    {
                        console.append(&format!("\n{error}\n"));
                    }
                });
            }
        ));
        console
    }

    pub fn link_diagnostics(&self, ide: &Rc<Workbench>) {
        self.links.replace(Rc::downgrade(ide));
        let buffer = self.output.buffer();
        for (index, line) in self.text().lines().enumerate() {
            if location(line).is_some()
                && let Some(start) = buffer.iter_at_line(index as i32)
            {
                let mut end = start;
                end.forward_to_line_end();
                buffer.apply_tag_by_name("location", &start, &end);
            }
        }
    }

    pub fn append(&self, text: &str) {
        let buffer = self.output.buffer();
        buffer.insert(&mut buffer.end_iter(), &text.replace('\0', "�"));
        if buffer.char_count() > 250_000 {
            buffer.delete(&mut buffer.start_iter(), &mut buffer.iter_at_offset(50_000));
        }
    }

    pub fn running(&self) -> bool {
        self.process.borrow().is_some()
    }

    pub fn stop(&self) {
        if let Some(process) = self.process.borrow().as_ref() {
            self.stopped.set(true);
            process.force_exit();
        }
    }

    pub fn start(
        self: &Rc<Self>,
        ide: &Rc<Workbench>,
        file: Option<&Path>,
        finished: impl FnOnce() + 'static,
    ) {
        let exe = workspace::python(&ide.root);
        let args = match file {
            Some(file) => vec![exe.as_os_str(), "-u".as_ref(), file.as_os_str()],
            None => vec![
                exe.as_os_str(),
                "-u".as_ref(),
                "-m".as_ref(),
                "unittest".as_ref(),
                "discover".as_ref(),
                "-v".as_ref(),
                "-s".as_ref(),
                if ide.root.join("tests").is_dir() {
                    "tests"
                } else {
                    "."
                }
                .as_ref(),
            ],
        };
        let title = file.map(name).unwrap_or_else(|| "Unit tests".into());
        self.command(ide, &title, &args, true, move |_| finished());
    }

    pub fn launch(
        &self,
        ide: &Workbench,
        title: &str,
        args: &[&OsStr],
        flags: gio::SubprocessFlags,
    ) -> Option<gio::Subprocess> {
        let launcher = gio::SubprocessLauncher::new(flags);
        crate::feedback::clear(&self.marker);
        ide.reset_avatar();
        self.stopped.set(false);
        launcher.set_cwd(&ide.root);
        self.links.take();
        self.panel.set_visible(true);
        self.output.buffer().set_text("");
        self.title.set_text(title);
        self.append(&format!(
            "$ {}\n\n",
            args.iter()
                .map(|arg| arg.to_string_lossy())
                .map(|arg| if arg.contains('\n') {
                    "<script>".into()
                } else {
                    arg
                })
                .collect::<Vec<_>>()
                .join(" ")
        ));
        let process = match launcher.spawn(args) {
            Ok(child) => child,
            Err(error) => {
                self.append(&error.to_string());
                self.result(ide, false);
                return None;
            }
        };
        self.process.replace(Some(process.clone()));
        Some(process)
    }

    pub fn finish(&self) {
        self.input.set_visible(false);
        self.input.set_text("");
        self.process.take();
    }

    pub fn result(&self, ide: &Workbench, success: bool) {
        if !self.stopped.get() {
            crate::feedback::show(ide, &self.marker, None, success);
        }
    }

    pub fn stopped(&self) -> bool {
        self.stopped.get()
    }

    pub fn command(
        self: &Rc<Self>,
        ide: &Rc<Workbench>,
        title: &str,
        args: &[&OsStr],
        interactive: bool,
        finished: impl FnOnce(bool) + 'static,
    ) {
        if self.running() {
            return;
        }
        let mut flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_MERGE;
        if interactive {
            flags |= gio::SubprocessFlags::STDIN_PIPE;
        }
        let Some(process) = self.launch(ide, title, args, flags) else {
            return finished(false);
        };
        self.input.set_visible(interactive);
        let console = self.clone();
        let ide = Rc::downgrade(ide);
        glib::spawn_future_local(async move {
            let start = Instant::now();
            let output = process.stdout_pipe().unwrap();
            let mut pending = Vec::new();
            loop {
                match output
                    .read_bytes_future(8192, glib::Priority::DEFAULT_IDLE)
                    .await
                {
                    Ok(bytes) if bytes.is_empty() => break,
                    Ok(bytes) => {
                        pending.extend_from_slice(&bytes);
                        // A UTF-8 character may straddle two pipe reads.
                        let end = match std::str::from_utf8(&pending) {
                            Err(e) if e.error_len().is_none() => e.valid_up_to(),
                            _ => pending.len(),
                        };
                        console.append(&String::from_utf8_lossy(&pending[..end]));
                        pending.drain(..end);
                    }
                    Err(error) => {
                        console.append(&error.to_string());
                        process.force_exit();
                        break;
                    }
                }
            }
            console.append(&String::from_utf8_lossy(&pending));
            let result = process.wait_future().await;
            let success = result.is_ok() && process.is_successful();
            let status = match result {
                Err(error) => error.to_string(),
                Ok(()) if process.has_exited() => {
                    format!("Finished with exit code {}", process.exit_status())
                }
                Ok(()) => "Process stopped".to_string(),
            };
            console.append(&format!(
                "\n{status}  ·  {:.2}s\n",
                start.elapsed().as_secs_f32()
            ));
            console.finish();
            if let Some(ide) = ide.upgrade() {
                console.result(&ide, success);
            }
            finished(success);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_locations_are_zero_based() {
        assert_eq!(
            location("dir ü/test.py:12:8: F401 unused"),
            Some(("dir ü/test.py", 11))
        );
        assert_eq!(
            location("  test_a.py:1: AssertionError"),
            Some(("test_a.py", 0))
        );
        assert_eq!(location("test_a.py::test_a PASSED"), None);
        assert_eq!(location("x.py:0: error"), None);
    }
}
