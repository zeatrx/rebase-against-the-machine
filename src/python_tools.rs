use crate::{Document, Workbench, appearance::PackageManager, ui::*, workspace};
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{ffi::OsStr, path::Path, rc::Rc};

// Use the project's Python grammar. A decorator belongs to its test, but
// comments, helpers and blank lines between tests should run the whole file.
const PYTEST_HERE: &str = r#"
import ast, sys
import pytest

def target(body, line, prefix=""):
    for node in body:
        if isinstance(node, ast.ClassDef):
            method = target(node.body, line, prefix + "::" + node.name)
            if method:
                return method
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name.startswith("test"):
            start = node.decorator_list[0].lineno if node.decorator_list else node.lineno
            if start <= line <= node.end_lineno:
                return prefix + "::" + node.name
    return ""

path, line = sys.argv[1:]
try:
    with open(path, "rb") as source:
        path += target(ast.parse(source.read()).body, int(line))
except SyntaxError:
    pass  # Let pytest report collection errors.
print("pytest", path)
sys.exit(pytest.main(["--color=no", path]))
"#;

const RUFF_HELP: &str =
    "\nInstall ruff in Python Environment (create .venv first), or put ruff on PATH.\n";

fn packages(input: &str) -> Option<Vec<&str>> {
    let names: Vec<_> = input.split_whitespace().collect();
    (!names.is_empty()
        && names.iter().all(|name| {
            name.as_bytes()[0].is_ascii_alphanumeric()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-[]<>=!~,+*".contains(c))
        }))
    .then_some(names)
}

fn dependency_hint(title: &str, output: &str) -> Option<&'static str> {
    if output.contains("No module named pytest") || output.contains("No module named 'pytest'") {
        Some("Install pytest in Python Environment (create .venv first).")
    } else if output.contains("No module named pip") {
        Some(
            "Install pip for this interpreter. For a project environment, run .venv/bin/python -m ensurepip.",
        )
    } else if output.starts_with("$ uv ") {
        None
    } else if output.contains("Failed to execute child process") {
        Some("Check that Python 3 is on PATH and that the project interpreter exists.")
    } else if title == "Create .venv" && !output.contains("Process stopped") {
        Some("Check that Python 3 has venv and ensurepip support (python3-venv on Debian/Ubuntu).")
    } else {
        None
    }
}

impl Workbench {
    fn python_document(&self) -> Option<Rc<Document>> {
        let doc = self.active().filter(|doc| {
            matches!(
                doc.path.extension().and_then(OsStr::to_str),
                Some("py" | "pyi")
            )
        });
        if doc.is_none() {
            self.status.set_text("Open a Python file first");
        }
        doc
    }

    pub fn format_python(self: &Rc<Self>) {
        self.ruff(true);
    }

    pub fn lint_python(self: &Rc<Self>) {
        self.ruff(false);
    }

    fn ruff(self: &Rc<Self>, format: bool) {
        if self.console.running() {
            self.status
                .set_text("Stop the running process before using Ruff");
            return;
        }
        let Some(doc) = self.python_document() else {
            return;
        };
        let local = self.root.join(".venv/bin/ruff");
        let exe = if local.is_file() {
            local.as_os_str()
        } else {
            OsStr::new("ruff")
        };
        let mut args = vec![exe];
        let title = if format {
            args.push("format".as_ref());
            "Ruff format"
        } else {
            args.extend(["check", "--no-fix", "--output-format=concise"].map(OsStr::new));
            "Ruff check"
        };
        args.extend([
            "--stdin-filename".as_ref(),
            doc.path.as_os_str(),
            "-".as_ref(),
        ]);
        let flags = gio::SubprocessFlags::STDIN_PIPE
            | gio::SubprocessFlags::STDOUT_PIPE
            | gio::SubprocessFlags::STDERR_PIPE;
        let Some(process) = self.console.launch(self, title, &args, flags) else {
            self.console.append(RUFF_HELP);
            return;
        };
        self.refresh_actions();
        let source = glib::Bytes::from_owned(doc.text());
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = process.communicate_future(Some(&source)).await;
            let Some(ide) = weak.upgrade() else { return };
            let console = &ide.console;
            console.finish();
            ide.refresh_actions();
            let (stdout, stderr) = match result {
                Err(error) => {
                    console.result(&ide, false);
                    return console.append(&error.to_string());
                }
                Ok(output) => output,
            };
            if let Some(stderr) = stderr {
                console.append(&String::from_utf8_lossy(&stderr));
            }
            if !process.has_exited() {
                console.result(&ide, false);
                return console.append("Process stopped\n");
            }
            let output = stdout.as_deref().unwrap_or_default();
            let mut success = process.is_successful();
            if !format {
                console.append(&String::from_utf8_lossy(output));
                console.link_diagnostics(&ide);
            } else if process.is_successful() {
                let message = if !ide.active().is_some_and(|active| Rc::ptr_eq(&active, &doc))
                    || doc.text().as_bytes() != source.as_ref()
                {
                    success = false;
                    "Document changed. Run Ruff format again."
                } else if let Ok(text) = std::str::from_utf8(output)
                    && !text.contains('\0')
                    && (!text.is_empty() || source.iter().all(u8::is_ascii_whitespace))
                {
                    replace_buffer(&doc, text)
                } else {
                    success = false;
                    "Ruff returned invalid output. No edits applied."
                };
                ide.status.set_text(message);
                console.append(&format!("{message}\n"));
            }
            console.result(&ide, success);
            console.append(&format!(
                "Finished with exit code {}\n",
                process.exit_status()
            ));
        });
    }

    pub fn pytest_all(self: &Rc<Self>) {
        self.pytest(None);
    }

    pub fn pytest_here(self: &Rc<Self>) {
        let Some(doc) = self.python_document() else {
            return;
        };
        let line = doc
            .buffer
            .iter_at_offset(doc.buffer.cursor_position())
            .line()
            + 1;
        self.pytest(Some((&doc.path, line)));
    }

    fn pytest(self: &Rc<Self>, here: Option<(&Path, i32)>) {
        if self.console.running() || !self.save_all() {
            return;
        }
        if let Some((path, number)) = here {
            let line = number.to_string();
            self.python_command(
                "pytest",
                &[
                    "-u".as_ref(),
                    "-c".as_ref(),
                    PYTEST_HERE.as_ref(),
                    path.as_os_str(),
                    line.as_ref(),
                ],
            );
        } else {
            self.python_command(
                "pytest",
                &["-u", "-m", "pytest", "--color=no"].map(OsStr::new),
            );
        }
    }

    fn python_command(self: &Rc<Self>, title: &'static str, args: &[&OsStr]) {
        let python = workspace::python(&self.root);
        let mut command = vec![python.as_os_str()];
        command.extend_from_slice(args);
        self.tool_command(title, &command);
    }

    fn tool_command(self: &Rc<Self>, title: &'static str, command: &[&OsStr]) {
        self.console.command(
            self,
            title,
            command,
            false,
            glib::clone!(
                #[weak(rename_to = ide)]
                self,
                move |success| {
                    ide.refresh_actions();
                    if title == "Install packages" || title == "Create .venv" {
                        let outcome = if ide.console.stopped() {
                            "stopped"
                        } else if success {
                            "completed"
                        } else {
                            "failed"
                        };
                        ide.status.set_text(&format!("{title} · {outcome}"));
                    }
                    if title == "pytest" {
                        ide.console.link_diagnostics(&ide);
                    }
                    if workspace::python(&ide.root).is_absolute() {
                        ide.interpreter.set_text("Python  (.venv)");
                    }
                    if !success && let Some(hint) = dependency_hint(title, &ide.console.text()) {
                        ide.console.append(&format!("\n{hint}\n"));
                    }
                }
            ),
        );
        self.refresh_actions();
    }

    fn manage_packages(self: &Rc<Self>, install: Option<Vec<&str>>) {
        let python = workspace::python(&self.root);
        let local = python.is_absolute() && self.root.join(".venv/pyvenv.cfg").is_file();
        if install.is_some() && !local {
            return self.message("Cannot install packages", "Create a project .venv first.");
        }
        let action = if install.is_some() { "install" } else { "list" };
        let mut command = match self.appearance.prefs.borrow().package_manager {
            PackageManager::Uv => vec![
                OsStr::new("uv"),
                "pip".as_ref(),
                action.as_ref(),
                "--python".as_ref(),
                python.as_os_str(),
            ],
            PackageManager::Pip => {
                // uv creates seedless environments. A host pip can target one
                // explicitly without installing itself into the project.
                let mut args = if local && !self.root.join(".venv/bin/pip").is_file() {
                    let mut args = ["python3", "-I", "-m", "pip", "--python"]
                        .map(OsStr::new)
                        .to_vec();
                    args.push(python.as_os_str());
                    args
                } else {
                    vec![
                        python.as_os_str(),
                        "-I".as_ref(),
                        "-m".as_ref(),
                        "pip".as_ref(),
                    ]
                };
                if install.is_some() {
                    args.extend(["--require-virtualenv", "--no-input"].map(OsStr::new));
                }
                args.extend(["--disable-pip-version-check", action].map(OsStr::new));
                args
            }
        };
        if let Some(names) = install {
            command.push("--".as_ref());
            command.extend(names.into_iter().map(OsStr::new));
            self.tool_command("Install packages", &command);
        } else {
            self.tool_command("Installed packages", &command);
        }
    }

    pub fn python_environment(self: &Rc<Self>) {
        if self.console.running() {
            return self.message(
                "Python Environment",
                "Stop the running process before managing packages.",
            );
        }
        let dialog = gtk::Window::builder()
            .title("Python Environment")
            .transient_for(&self.window.upgrade().unwrap())
            .modal(true)
            .destroy_with_parent(true)
            .default_width(460)
            .build();
        dialog.add_css_class("preferences");
        let panel = column(12);
        panel.add_css_class("settings-page");
        let python = workspace::python(&self.root);
        let local = python.is_absolute() && self.root.join(".venv/pyvenv.cfg").is_file();
        let path = flexible(&python.to_string_lossy(), "strong");
        path.set_tooltip_text(Some(&python.to_string_lossy()));
        path.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        panel.append(&path);
        let manager_row = row(10);
        manager_row.append(&flexible("Environment manager", "setting"));
        let manager = gtk::DropDown::from_strings(&["pip", "uv"]);
        manager.set_widget_name("environment-manager");
        manager.set_selected(u32::from(
            self.appearance.prefs.borrow().package_manager == PackageManager::Uv,
        ));
        manager_row.append(&manager);
        panel.append(&manager_row);
        let actions = row(10);
        let create = gtk::Button::with_label("Create .venv");
        let can_create = self.root.join(".venv").symlink_metadata().is_err();
        create.set_sensitive(can_create);
        let list = gtk::Button::with_label("List packages");
        actions.append(&create);
        actions.append(&list);
        panel.append(&actions);
        let instructions = if local {
            "Install packages into this project’s .venv"
        } else if can_create {
            "Create .venv before installing packages."
        } else {
            "Existing .venv is incomplete. Check .venv/bin/python and pyvenv.cfg."
        };
        let hint = label(instructions, "muted");
        hint.set_wrap(true);
        panel.append(&hint);
        let install_row = row(8);
        let entry = gtk::Entry::builder()
            .placeholder_text("Package names, e.g. ruff pytest")
            .hexpand(true)
            .sensitive(local)
            .build();
        let install = gtk::Button::with_label("Install");
        install.add_css_class("apply");
        install.set_sensitive(false);
        entry.connect_changed(glib::clone!(
            #[weak]
            install,
            move |entry| install.set_sensitive(local && packages(&entry.text()).is_some())
        ));
        install_row.append(&entry);
        install_row.append(&install);
        panel.append(&install_row);
        let tools = gtk::Button::with_label("Install Jedi Language Server, Ruff and pytest");
        tools.connect_clicked(glib::clone!(
            #[weak]
            entry,
            #[weak]
            install,
            move |_| {
                entry.set_text("jedi-language-server ruff pytest");
                install.emit_clicked();
            }
        ));
        panel.append(&tools);
        let update = glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            actions,
            #[weak]
            tools,
            #[weak]
            install_row,
            #[weak]
            hint,
            move |manager: &gtk::DropDown| {
                let choice = if manager.selected() == 1 {
                    PackageManager::Uv
                } else {
                    PackageManager::Pip
                };
                let available =
                    choice == PackageManager::Pip || glib::find_program_in_path("uv").is_some();
                actions.set_sensitive(available);
                tools.set_sensitive(available && local);
                install_row.set_sensitive(available);
                hint.set_text(if available {
                    instructions
                } else {
                    "uv was not found on PATH. Install uv or select pip."
                });
                if ide.appearance.prefs.borrow().package_manager != choice {
                    ide.appearance.prefs.borrow_mut().package_manager = choice;
                    if let Err(error) = ide.appearance.save() {
                        ide.message("Could not save preferences", &error.to_string());
                    }
                }
            }
        );
        update(&manager);
        manager.connect_selected_notify(update);
        create.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            dialog,
            move |_| {
                dialog.close();
                if ide.root.join(".venv").symlink_metadata().is_ok() {
                    return ide
                        .message("Cannot create .venv", "The project already contains .venv.");
                }
                match ide.appearance.prefs.borrow().package_manager {
                    PackageManager::Uv => {
                        ide.tool_command("Create .venv", &["uv", "venv", ".venv"].map(OsStr::new))
                    }
                    PackageManager::Pip => ide.python_command(
                        "Create .venv",
                        &["-I", "-m", "venv", ".venv"].map(OsStr::new),
                    ),
                }
            }
        ));
        list.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            dialog,
            move |_| {
                dialog.close();
                ide.manage_packages(None);
            }
        ));
        install.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            dialog,
            move |_| {
                let text = entry.text();
                let Some(names) = packages(&text) else { return };
                dialog.close();
                ide.manage_packages(Some(names));
            }
        ));
        dialog.set_child(Some(&panel));
        dialog.present();
    }
}

fn replace_buffer(doc: &Document, text: &str) -> &'static str {
    let buffer = &doc.buffer;
    // Document restores CRLF on save. Keep GTK's text in its native LF form.
    let text = text.replace("\r\n", "\n");
    let mut start = buffer.start_iter();
    let mut end = buffer.end_iter();
    if buffer.text(&start, &end, true).as_str() == text {
        return "Already formatted";
    }
    let cursor = buffer.iter_at_offset(buffer.cursor_position());
    let (line, column) = (cursor.line(), cursor.line_offset());
    buffer.begin_user_action();
    buffer.delete(&mut start, &mut end);
    buffer.insert(&mut start, &text);
    buffer.end_user_action();
    if let Some(mut pos) = buffer.iter_at_line(line.min(buffer.line_count() - 1)) {
        if !pos.ends_line() {
            pos.forward_to_line_end();
        }
        pos.set_line_offset(column.min(pos.line_offset()));
        buffer.place_cursor(&pos);
        doc.view.scroll_to_iter(&mut pos, 0.1, false, 0., 0.);
    }
    "Formatted with Ruff"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires python3 and pytest"]
    fn pytest_selects_decorated_method_or_entire_file() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("test_sample.py");
        std::fs::write(&path, "import pytest\n\nclass TestA:\n    @pytest.mark.parametrize('x', [1, 2])\n    def test_x(self, x):\n        assert x\n\ndef test_other():\n    pass\n").unwrap();
        for (line, expected) in [
            (4, "2 passed"),
            (6, "2 passed"),
            (7, "3 passed"),
            (8, "1 passed"),
        ] {
            let output = std::process::Command::new(workspace::python(project.path()))
                .current_dir(project.path())
                .args(["-c", PYTEST_HERE])
                .arg(&path)
                .arg(line.to_string())
                .output()
                .unwrap();
            let report = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && report.contains(expected),
                "{report}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    #[ignore = "requires a graphical session, Ruff and pytest"]
    fn tools_in_workbench() {
        use std::{fs, time::Duration};
        if !crate::gui_test::isolated_gtk_test() {
            return;
        }
        gtk::init().unwrap();
        let app = crate::application();
        app.register(gio::Cancellable::NONE).unwrap();
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::write(root.join("main.py"), "x = 0\r\n").unwrap();
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(true);
        let ide = crate::ProjectWindow::attach(&app).start(
            &app,
            root,
            crate::Appearance::new(root.join("settings.json"), None),
        );
        let run = || {
            glib::MainContext::default().block_on(async {
                for _ in 0..500 {
                    if !ide.console.running() {
                        return;
                    }
                    glib::timeout_future(Duration::from_millis(25)).await;
                }
                panic!("timeout: {}", ide.console.text());
            });
            ide.console.text()
        };
        let doc = ide.active().unwrap();
        doc.buffer.insert(&mut doc.buffer.end_iter(), "y=  2\n");
        ide.format_python();
        let output = run();
        assert_eq!(doc.text(), "x = 0\r\ny = 2\r\n", "{output}");
        assert_eq!(fs::read_to_string(&doc.path).unwrap(), "x = 0\r\n");
        doc.buffer.undo();
        assert_eq!(doc.text(), "x = 0\r\ny=  2\r\n");
        ide.format_python();
        doc.buffer.insert(&mut doc.buffer.end_iter(), "import os\n");
        assert!(run().contains("Document changed"));
        assert!(doc.text().contains("y=  2"));
        ide.lint_python();
        let report = run();
        assert!(
            report.contains("main.py:3:") && report.contains("F401"),
            "{report}"
        );
        let path = root.join("test_sample.py");
        fs::write(&path, "def test_a(): pass\ndef test_b(): pass\n").unwrap();
        ide.open_file(&path);
        ide.pytest_here();
        let report = run();
        assert!(report.contains("1 passed"), "{report}");
        ide.pytest_all();
        let report = run();
        assert!(report.contains("2 passed"), "{report}");
        let click = |caption: &str, package: Option<&str>, manager: PackageManager| {
            ide.python_environment();
            let dialog = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Window>().ok())
                .find(|window| window.title().as_deref() == Some("Python Environment"))
                .unwrap();
            let select = crate::gui_test::find_control(dialog.upcast_ref(), "environment-manager")
                .unwrap()
                .downcast::<gtk::DropDown>()
                .unwrap();
            assert_eq!(
                select.selected(),
                u32::from(ide.appearance.prefs.borrow().package_manager == PackageManager::Uv)
            );
            select.set_selected(u32::from(manager == PackageManager::Uv));
            let mut rows = vec![dialog.child().unwrap()];
            while let Some(widget) = rows.pop() {
                if let Some(button) = widget.downcast_ref::<gtk::Button>()
                    && button.label().as_deref() == Some(caption)
                {
                    if let Some(package) = package {
                        button
                            .prev_sibling()
                            .unwrap()
                            .downcast::<gtk::Entry>()
                            .unwrap()
                            .set_text(package);
                    }
                    assert!(button.is_sensitive());
                    button.emit_clicked();
                    if caption == "Install" {
                        ide.console.panel.set_visible(false);
                    }
                    return run();
                }
                let mut next = widget.first_child();
                while let Some(child) = next {
                    next = child.next_sibling();
                    rows.push(child);
                }
            }
            panic!("missing button {caption}");
        };
        use PackageManager::{Pip, Uv};
        let report = click("Create .venv", None, Pip);
        assert!(
            report.contains("exit code 0") && ide.interpreter.text().contains(".venv"),
            "{report}"
        );
        let report = click("List packages", None, Pip);
        assert!(
            report.contains("Package") && report.contains("exit code 0"),
            "{report}"
        );
        let report = click("Install", Some("pip"), Pip);
        assert!(report.contains("exit code 0"), "{report}");
        assert_eq!(ide.status.text(), "Install packages · completed");
        assert_eq!(
            ide.overlay.last_child().unwrap().widget_name(),
            "feedback-check"
        );
        assert_eq!(ide.logo.opacity(), 0.);
        // The offline test runner supplies a local pip wheel via UV_FIND_LINKS.
        if std::env::var_os("RATM_TEST_UV").is_some() {
            fs::rename(root.join(".venv"), root.join("pip-env")).unwrap();
            let report = click("Create .venv", None, Uv);
            assert!(
                report.starts_with("$ uv venv") && report.contains("exit code 0"),
                "{report}"
            );
            assert_eq!(
                crate::Preferences::load(&root.join("settings.json")).package_manager,
                Uv
            );
            let report = click("List packages", None, Pip);
            assert!(report.contains("exit code 0"), "{report}");
            let report = click("Install", Some("pip"), Uv);
            assert!(
                report.starts_with("$ uv pip install") && report.contains("exit code 0"),
                "{report}"
            );
            assert!(root.join(".venv/bin/pip").is_file());
            let report = click("List packages", None, Uv);
            assert!(
                report.starts_with("$ uv pip list")
                    && report.contains("Package")
                    && report.contains("exit code 0"),
                "{report}"
            );
            assert!(click("List packages", None, Pip).contains("exit code 0"));
        }
        ide.pytest_all();
        let report = run();
        assert!(report.contains("Install pytest"), "{report}");
        assert_eq!(
            ide.overlay.last_child().unwrap().widget_name(),
            "feedback-error"
        );
        glib::MainContext::default().block_on(async {
            for _ in 0..60 {
                if ide.logo.opacity() == 1. && ide.overlay.last_child() == ide.overlay.child() {
                    return;
                }
                glib::timeout_future(Duration::from_millis(25)).await;
            }
            panic!("Python tools feedback did not clear");
        });
        ide.window.upgrade().unwrap().destroy();
    }

    #[test]
    fn accepts_package_specs_but_not_flags_paths_or_commands() {
        assert_eq!(
            packages("ruff  pytest>=8 requests[socks]"),
            Some(vec!["ruff", "pytest>=8", "requests[socks]"])
        );
        for invalid in [
            "",
            "--user",
            "ruff -r requirements.txt",
            "../wheel",
            "ruff;echo",
            "a @ https://example.org",
        ] {
            assert!(packages(invalid).is_none());
        }
    }
}
