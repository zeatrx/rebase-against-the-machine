use super::*;

// Host Python runs only the lifecycle guard, isolated from project imports.
const GUARD: &str = include_str!("container.py");

fn image_name(image: &str) -> bool {
    image.starts_with(|c: char| c.is_ascii_alphanumeric())
        && image
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"./_:@-".contains(&c))
}

fn args<'a>(cli: &'a Path, image: &'a str, file: &'a Path, debug: bool) -> Vec<&'a OsStr> {
    let mut args = vec![
        OsStr::new("python3"),
        "-I".as_ref(),
        "-S".as_ref(),
        "-c".as_ref(),
        GUARD.as_ref(),
        cli.as_os_str(),
        image.as_ref(),
    ];
    if debug {
        args.extend([OsStr::new("-c"), DRIVER.as_ref()]);
    }
    args.push(file.as_os_str());
    args
}

impl Workbench {
    pub fn docker(self: &Rc<Self>) {
        let Some(doc) = self
            .active()
            .filter(|d| d.path.extension().is_some_and(|ext| ext == "py"))
        else {
            return self.message("Docker", "Open a Python file first.");
        };
        let dialog = gtk::Window::builder()
            .title(format!("Docker · {}", name(&doc.path)))
            .transient_for(&self.window.upgrade().unwrap())
            .modal(true)
            .destroy_with_parent(true)
            .default_width(430)
            .build();
        dialog.set_widget_name("docker");
        dialog.add_css_class("workbench");
        let panel = column(10);
        panel.set_margin_top(18);
        panel.set_margin_bottom(18);
        panel.set_margin_start(18);
        panel.set_margin_end(18);
        panel.append(&label("Local image with python3", "strong"));
        let image = gtk::Entry::builder()
            .placeholder_text("Image name, tag or ID")
            .build();
        image.set_widget_name("docker-image");
        panel.append(&image);
        let examples = row(6);
        examples.append(&label("Examples", "muted"));
        for tag in ["python:3.14-slim", "python:3.13"] {
            let pick = gtk::Button::with_label(tag);
            pick.connect_clicked(glib::clone!(
                #[weak]
                image,
                move |_| image.set_text(tag)
            ));
            examples.append(&pick);
        }
        panel.append(&examples);
        let hint = label(
            "Uses an existing local image with networking disabled. The project is mounted read-only at:",
            "muted",
        );
        hint.set_wrap(true);
        panel.append(&hint);
        let path = flexible(&self.root.to_string_lossy(), "strong");
        path.set_tooltip_text(Some(&self.root.to_string_lossy()));
        panel.append(&path);
        let buttons = row(8);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Cancel");
        cancel.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| dialog.close()
        ));
        buttons.append(&cancel);
        for (title, debug) in [("Run", false), ("Debug", true)] {
            let button = gtk::Button::with_label(title);
            button.set_widget_name(if debug { "docker-debug" } else { "docker-run" });
            button.add_css_class("stage");
            button.set_sensitive(false);
            image.connect_changed(glib::clone!(
                #[weak]
                button,
                move |e| {
                    button.set_sensitive(image_name(e.text().trim()));
                }
            ));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = ide)]
                self,
                #[weak]
                dialog,
                #[weak]
                image,
                #[weak]
                doc,
                move |_| {
                    let text = image.text();
                    dialog.close();
                    ide.launch_docker(&doc.path, text.trim(), debug);
                }
            ));
            buttons.append(&button);
        }
        panel.append(&buttons);
        dialog.set_child(Some(&panel));
        dialog.present();
    }

    fn launch_docker(self: &Rc<Self>, file: &Path, image: &str, debug: bool) {
        if self.console.running() || self.debugger.running() {
            return self.message("Docker", "Stop the current process first.");
        }
        let Some(cli) = glib::find_program_in_path("docker").filter(|p| p.is_absolute()) else {
            return self.message(
                "Docker CLI not found",
                "Install the Docker CLI and make sure docker is on PATH.",
            );
        };
        if !image_name(image) || !self.save_all() {
            return;
        }
        let args = args(&cli, image, file, debug);
        if debug {
            self.start_debug(file, &args);
        } else {
            let title = format!("Docker · {image} · {}", name(file));
            self.console.command(
                self,
                &title,
                &args,
                true,
                glib::clone!(
                    #[weak(rename_to = ide)]
                    self,
                    move |_| ide.refresh_actions()
                ),
            );
            self.refresh_actions();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{BufRead, BufReader, Write},
        os::unix::fs::PermissionsExt,
        process::{Command, Stdio},
    };

    // The stand-in records CLI arguments and executes only the local test
    // script. An absolute path ensures no test can reach a real Docker CLI.
    const FAKE: &str = r#"#!/usr/bin/env python3
import csv, json, os, sys
args = sys.argv[1:]
assert args[0] == '--host=unix:///tmp/test.sock'
assert 'DOCKER_AUTH_CONFIG' not in os.environ
assert not os.listdir(os.environ['DOCKER_CONFIG'])
with open('calls', 'a') as log:
    print(args[1], file=log)
cid = 'a' * 64
if args[1] == 'create':
    root = os.getcwd()
    assert args.count('--mount') == 1
    assert next(csv.reader([args[args.index('--mount') + 1]])) == [
        'type=bind', 'src='+root, 'dst='+root, 'readonly', 'bind-recursive=disabled']
    assert args[args.index('--workdir') + 1] == root
    assert '--pull=never' in args and '--rm' in args and '--network=none' in args
    assert f'--user={os.getuid()}:{os.getgid()}' in args
    entry = args[args.index('--entrypoint') + 1:]
    assert entry[:4] == ['python3', 'local:tag', '-B', '-u']
    with open('program', 'w') as f:
        json.dump(entry[2:], f)
    print(cid)
elif args[1] == 'start':
    assert args[2:] == ['--attach', '--interactive', cid]
    with open('program') as f:
        os.execv(sys.executable, [sys.executable, *json.load(f)])
else:
    assert args[1:] == ['rm', '--force', '--volumes', cid]
"#;

    fn command(root: &Path, debug: bool) -> Command {
        let cli = root.join("fake-cli");
        fs::write(&cli, FAKE).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        let file = root.join("example script.py");
        fs::write(&file, "v = 42\nprint(v)\n").unwrap();
        let args = args(&cli, "local:tag", &file, debug);
        let mut cmd = Command::new(args[0]);
        cmd.args(&args[1..])
            .current_dir(root)
            .env_remove("DOCKER_CONTEXT")
            .env("DOCKER_HOST", "unix:///tmp/test.sock")
            .env("DOCKER_AUTH_CONFIG", "not forwarded")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    #[test]
    fn local_run_preserves_project_paths_and_io() {
        let project = tempfile::Builder::new()
            .prefix("project, \"test\" ")
            .tempdir()
            .unwrap();
        let mut child = command(project.path(), false).spawn().unwrap();
        let _stdin = child.stdin.take().unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, b"42\n");
        assert_eq!(
            fs::read_to_string(project.path().join("calls")).unwrap(),
            "create\nstart\nrm\n"
        );
    }

    #[test]
    fn debugger_uses_same_driver_and_force_exit_removes_container() {
        let project = tempfile::tempdir().unwrap();
        let mut child = command(project.path(), true).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut frames = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut pause = || serde_json::from_str::<Frame>(&frames.next().unwrap().unwrap()).unwrap();
        assert_eq!(pause().line, 1);
        input.write_all(b"[\"over\",[]]\n").unwrap();
        let frame = pause();
        assert_eq!(frame.path, project.path().join("example script.py"));
        assert!(frame.variables.contains("v : int = 42"));
        child.kill().unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            fs::read_to_string(project.path().join("calls")).unwrap(),
            "create\nstart\nrm\n"
        );
    }

    #[test]
    fn reject_options_remote_context_and_missing_cli() {
        assert!(image_name("localhost:5000/org/python:3.13"));
        assert!(!image_name("--privileged"));
        assert!(!image_name("py --volume=/"));
        let project = tempfile::tempdir().unwrap();
        for (key, value) in [
            ("DOCKER_HOST", "tcp://example.org"),
            ("DOCKER_CONTEXT", "remote"),
        ] {
            let result = command(project.path(), false)
                .env(key, value)
                .output()
                .unwrap();
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains("local Unix socket"));
            assert!(!project.path().join("calls").exists());
        }
        let mut missing = command(project.path(), false);
        fs::remove_file(project.path().join("fake-cli")).unwrap();
        let result = missing.output().unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("Docker CLI not found"));
    }
}
