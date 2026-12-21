use crate::{Workbench, terminal::Terminal, ui::*};
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{path::Path, rc::Rc};

// SSHFS presents remote files as ordinary local paths. Match the deepest
// containing mount so projects below the mount point use the right directory.
fn mounted_project(root: &Path, mounts: &str) -> Option<(String, String)> {
    let decode = |s: &str| {
        s.replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\134", "\\")
    };
    mounts
        .lines()
        .filter_map(|line| {
            let (info, source) = line.split_once(" - fuse.sshfs ")?;
            let mount = decode(info.split_whitespace().nth(4)?);
            let relative = root.strip_prefix(&mount).ok()?;
            let source = decode(source.split_whitespace().next()?);
            let (host, dir) = source.split_once(':')?;
            let project = Path::new(dir).join(relative);
            Some((mount.len(), host.to_owned(), project.to_str()?.to_owned()))
        })
        .max_by_key(|(len, _, _)| *len)
        .map(|(_, host, dir)| (host, dir))
}

fn arguments(host: &str, dir: &str, script: Option<&Path>) -> Option<Vec<String>> {
    if host.is_empty()
        || host.starts_with('-')
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@.-_".contains(c))
        || !dir.starts_with('/')
        || dir.chars().any(char::is_control)
    {
        return None;
    }
    // OpenSSH passes the last argument to the remote login shell.
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let program = match script {
        None => "exec \"${SHELL:-/bin/sh}\" -l".into(),
        Some(path) => {
            let script = quote(&format!("./{}", path.to_str()?));
            format!(
                "if test -x .venv/bin/python; then exec .venv/bin/python -u {script}; else exec python3 -u {script}; fi"
            )
        }
    };
    Some(vec![
        "-t".into(),
        host.into(),
        format!("cd {} && {program}", quote(dir)),
    ])
}

impl Workbench {
    pub fn ssh(self: &Rc<Self>) {
        let Some(parent) = self.window.upgrade() else {
            return;
        };
        let dialog = gtk::Window::builder()
            .title("SSH development")
            .modal(true)
            .transient_for(&parent)
            .destroy_with_parent(true)
            .default_width(510)
            .build();
        dialog.set_widget_name("ssh-project");
        dialog.add_css_class("preferences");
        let body = column(10);
        body.add_css_class("settings-page");
        body.append(&label("Remote project", "strong"));
        let host = gtk::Entry::builder()
            .placeholder_text("SSH config alias or user@host")
            .build();
        let dir = gtk::Entry::builder()
            .placeholder_text("/absolute/remote/project")
            .build();
        if let Some((server, path)) = self.ssh_target.borrow().clone().or_else(|| {
            mounted_project(
                &self.root,
                &std::fs::read_to_string("/proc/self/mountinfo").ok()?,
            )
        }) {
            host.set_text(&server);
            dir.set_text(&path);
        }
        body.append(&host);
        body.append(&dir);
        let hint = label(
            "Open an SSHFS-mounted project to edit remote files directly. Run uses the same relative path on the host. Files are not uploaded.",
            "muted",
        );
        hint.set_wrap(true);
        body.append(&hint);
        let actions = row(8);
        let script = self
            .active()
            .filter(|d| d.path.extension().is_some_and(|ext| ext == "py"));
        for (caption, run) in [
            ("Open SSH terminal", false),
            ("Save & run remote file", true),
        ] {
            let button = gtk::Button::with_label(caption);
            if run {
                button.add_css_class("apply");
                button.set_sensitive(script.is_some());
            }
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = ide)]
                self,
                #[weak]
                dialog,
                #[weak]
                host,
                #[weak]
                dir,
                #[weak]
                hint,
                #[strong]
                script,
                move |_| {
                    let server = host.text().trim().to_owned();
                    let path = dir.text().to_string();
                    let file = script
                        .as_ref()
                        .and_then(|d| d.path.strip_prefix(&ide.root).ok())
                        .filter(|_| run);
                    let Some(args) = arguments(&server, &path, file) else {
                        hint.set_text(
                            "Enter a host name or SSH alias and an absolute project directory.",
                        );
                        return;
                    };
                    if run && (file.is_none() || !ide.save_all()) {
                        return;
                    }
                    dialog.close();
                    let title = format!("{server}:{path}");
                    ide.ssh_target.replace(Some((server, path)));
                    ide.remote_terminal(&title, &args);
                }
            ));
            actions.append(&button);
        }
        body.append(&actions);
        dialog.set_child(Some(&body));
        dialog.present();
    }

    fn remote_terminal(&self, title: &str, args: &[String]) {
        let Some(parent) = self.window.upgrade() else {
            return;
        };
        let window = gtk::ApplicationWindow::builder()
            .application(&parent.application().unwrap())
            .title(title)
            .default_width(840)
            .default_height(460)
            .transient_for(&parent)
            .destroy_with_parent(true)
            .build();
        window.add_css_class("workbench");
        let terminal = Terminal::new();
        window.set_child(Some(&terminal.panel));
        let close = gio::SimpleAction::new("terminal", None);
        close.connect_activate(glib::clone!(
            #[weak]
            window,
            move |_, _| window.close()
        ));
        window.add_action(&close);
        window.connect_close_request(glib::clone!(
            #[strong]
            terminal,
            move |_| {
                terminal.stop();
                glib::Propagation::Proceed
            }
        ));
        window.present();
        terminal.show_command(&self.root, "ssh", args, title);
    }
}

#[test]
fn maps_nested_sshfs_project_and_quotes_paths() {
    let mounts = r"334 332 0:80 / /mnt/my\040work rw - fuse.sshfs dev@host:/work rw";
    let (host, dir) = mounted_project(Path::new("/mnt/my work/don's repo"), mounts).unwrap();
    assert_eq!(dir, "/work/don's repo");
    assert!(arguments("-V", &dir, None).is_none());
    let args = arguments(&host, &dir, Some(Path::new("a/$script.py"))).unwrap();
    assert_eq!(args[1], "dev@host");
    assert!(args[2].starts_with(r"cd '/work/don'\''s repo' && "));
    assert!(args[2].contains("'./a/$script.py'"));
}
