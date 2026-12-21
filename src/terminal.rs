use crate::ui::*;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use sourceview5::{
    glib, gtk,
    gtk::gdk::{Key, ModifierType as Mods},
    prelude::*,
};
use std::{
    cell::RefCell,
    io::{Read, Write},
    path::Path,
    rc::{Rc, Weak},
    sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    thread,
    time::Duration,
};
use vt100::{Color, Parser, Screen};

struct Shell {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    input: SyncSender<String>,
    output: Receiver<Vec<u8>>,
}

impl Shell {
    fn spawn(root: &Path, program: &str, args: &[String], size: PtySize) -> anyhow::Result<Self> {
        anyhow::ensure!(root.is_dir(), "Cannot open {}", root.display());
        let pair = native_pty_system().openpty(size)?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut command = CommandBuilder::new(program);
        command.args(args);
        command.cwd(root);
        command.env("PWD", root);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env_remove("LINES");
        command.env_remove("COLUMNS");
        let child = pair.slave.spawn_command(command)?;
        drop(pair.slave);

        // A busy command or a paste into a stopped process must never block GTK.
        let (tx, output) = sync_channel(16);
        thread::spawn(move || {
            let mut chunk = [0; 8192];
            while let Ok(n) = reader.read(&mut chunk) {
                if n == 0 || tx.send(chunk[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let (input, rx) = sync_channel::<String>(128);
        thread::spawn(move || {
            for text in rx {
                if writer.write_all(text.as_bytes()).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            master: pair.master,
            child,
            input,
            output,
        })
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

// Interactive line editors query the cursor position before drawing a prompt.
struct Replies(Weak<Shell>);

impl vt100::Callbacks for Replies {
    fn unhandled_csi(
        &mut self,
        screen: &mut Screen,
        prefix: Option<u8>,
        _: Option<u8>,
        args: &[&[u16]],
        op: char,
    ) {
        let Some(shell) = self.0.upgrade() else {
            return;
        };
        let response = match (prefix, op, args) {
            (None, 'n', [[6]]) => {
                let (y, x) = screen.cursor_position();
                format!("\x1b[{};{}R", y + 1, (x + 1).min(screen.size().1))
            }
            (None, 'n', [[5]]) => "\x1b[0n".into(),
            (None, 'c', [[0]]) => "\x1b[?1;2c".into(),
            _ => return,
        };
        let _ = shell.input.try_send(response);
    }
}

pub struct Terminal {
    pub panel: gtk::Box,
    title: gtk::Label,
    view: gtk::TextView,
    shell: RefCell<Option<Rc<Shell>>>,
    parser: RefCell<Parser<Replies>>,
}

impl Terminal {
    pub fn new() -> Rc<Self> {
        let panel = column(0);
        panel.add_css_class("console");
        let bar = row(9);
        bar.add_css_class("bar");
        bar.append(&icon("console", 17));
        bar.append(&label("Terminal", "strong"));
        let title = flexible("", "muted");
        bar.append(&title);
        bar.append(&action(
            "minus",
            "Hide terminal  ·  Alt+F12",
            "win.terminal",
        ));
        panel.append(&bar);
        let view = gtk::TextView::builder()
            .name("terminal")
            .editable(false)
            .monospace(true)
            .cursor_visible(false)
            .left_margin(16)
            .right_margin(8)
            .top_margin(8)
            .bottom_margin(8)
            .build();
        let viewport = scroll(&view);
        // The VT screen owns scrollback; GTK only displays the visible rows.
        viewport.set_policy(gtk::PolicyType::External, gtk::PolicyType::External);
        panel.append(&viewport);
        panel.set_visible(false);
        let terminal = Rc::new(Self {
            panel,
            title,
            view,
            shell: RefCell::default(),
            parser: RefCell::new(Parser::new_with_callbacks(2, 2, 0, Replies(Weak::new()))),
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            terminal,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| terminal.key(key, mods).into()
        ));
        terminal.view.add_controller(keys);
        let wheel = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        wheel.connect_scroll(glib::clone!(
            #[weak]
            terminal,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, dy| {
                terminal.scroll_by((-dy * 3.) as isize);
                glib::Propagation::Stop
            }
        ));
        terminal.view.add_controller(wheel);
        terminal
    }

    pub fn show(self: &Rc<Self>, root: &Path) {
        let program = CommandBuilder::new_default_prog().get_shell();
        self.show_command(root, &program, &[], &root.display().to_string());
    }

    pub fn show_command(self: &Rc<Self>, root: &Path, program: &str, args: &[String], title: &str) {
        self.panel.set_visible(true);
        self.view.grab_focus();
        if self.running() {
            self.render();
            return;
        }
        let cell = self.view.create_pango_layout(Some("M"));
        let size = self.size(&cell).unwrap_or_default();
        let shell = match Shell::spawn(root, program, args, size) {
            Ok(shell) => Rc::new(shell),
            Err(error) => {
                self.view
                    .buffer()
                    .set_text(&format!("Cannot start {program}: {error}"));
                return;
            }
        };
        self.title
            .set_text(&format!("{}  ·  {title}", name(Path::new(program))));
        self.parser.replace(Parser::new_with_callbacks(
            size.rows,
            size.cols,
            2000,
            Replies(Rc::downgrade(&shell)),
        ));
        self.shell.replace(Some(shell.clone()));
        self.render();
        glib::timeout_add_local(
            Duration::from_millis(20),
            glib::clone!(
                #[weak(rename_to = terminal)]
                self,
                #[weak]
                shell,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || terminal.update(&shell, &cell)
            ),
        );
    }

    pub fn stop(&self) {
        self.shell.take();
    }

    pub fn running(&self) -> bool {
        self.shell.borrow().is_some()
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        let buf = self.view.buffer();
        buf.text(&buf.start_iter(), &buf.end_iter(), true).into()
    }

    fn size(&self, cell: &gtk::pango::Layout) -> Option<PtySize> {
        let (w, h) = cell.pixel_size();
        let width = self.view.width() - self.view.left_margin() - self.view.right_margin();
        let height = self.view.height() - self.view.top_margin() - self.view.bottom_margin();
        (self.view.is_mapped() && width > 0 && height > 0).then(|| PtySize {
            rows: (height / h.max(1)).clamp(2, 200) as u16,
            cols: (width / w.max(1)).clamp(2, 500) as u16,
            ..Default::default()
        })
    }

    fn update(&self, shell: &Shell, cell: &gtk::pango::Layout) -> glib::ControlFlow {
        let mut parser = self.parser.borrow_mut();
        let mut changed = false;
        if let Some(size) = self.size(cell)
            && parser.screen().size() != (size.rows, size.cols)
            && shell.master.resize(size).is_ok()
        {
            parser.screen_mut().set_size(size.rows, size.cols);
            changed = true;
        }
        // Bound both parsing work per frame and buffered output under load.
        for _ in 0..8 {
            match shell.output.try_recv() {
                Ok(bytes) => {
                    parser.process(&bytes);
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.stop();
                    self.title
                        .set_text("Shell exited  ·  Reopen terminal to start again");
                    changed = true;
                    break;
                }
            }
        }
        drop(parser);
        if changed && (self.panel.get_visible() || !self.running()) {
            self.render();
        }
        if self.running() {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    }

    fn render(&self) {
        let markup = screen_markup(self.parser.borrow().screen(), self.running());
        // Each frame owns its tags, including any arbitrary RGB values from the PTY.
        let buffer = gtk::TextBuffer::default();
        buffer.set_enable_undo(false);
        buffer.insert_markup(&mut buffer.start_iter(), &markup);
        self.view.set_buffer(Some(&buffer));
    }

    fn scroll_by(&self, lines: isize) {
        let mut parser = self.parser.borrow_mut();
        let old = parser.screen().scrollback();
        parser
            .screen_mut()
            .set_scrollback(old.saturating_add_signed(lines));
        if old != parser.screen().scrollback() {
            drop(parser);
            self.render();
        }
    }

    pub fn send(&self, text: &str) {
        self.scroll_by(isize::MIN);
        if let Some(shell) = self.shell.borrow().as_ref()
            && shell.input.try_send(text.to_owned()).is_err()
        {
            self.view.error_bell();
        }
    }

    fn key(self: &Rc<Self>, key: Key, mods: Mods) -> bool {
        let ctrl = mods.contains(Mods::CONTROL_MASK);
        let shift = mods.contains(Mods::SHIFT_MASK);
        let alt = mods.contains(Mods::ALT_MASK);
        if alt && matches!(key, Key::F12 | Key::_1 | Key::_4 | Key::_7 | Key::_9) {
            return false;
        }
        if (ctrl && shift && key.to_lower() == Key::c) || (ctrl && key == Key::Insert) {
            self.view.buffer().copy_clipboard(&self.view.clipboard());
        } else if (ctrl && shift && key.to_lower() == Key::v) || (shift && key == Key::Insert) {
            self.view.clipboard().read_text_async(
                sourceview5::gio::Cancellable::NONE,
                glib::clone!(
                    #[weak(rename_to = terminal)]
                    self,
                    move |result| {
                        if let Ok(Some(text)) = result {
                            let text = text
                                .replace('\x1b', "")
                                .replace("\r\n", "\n")
                                .replace('\n', "\r");
                            if terminal.parser.borrow().screen().bracketed_paste() {
                                terminal.send(&format!("\x1b[200~{text}\x1b[201~"));
                            } else {
                                terminal.send(&text);
                            }
                        }
                    }
                ),
            );
        } else if shift && matches!(key, Key::Page_Up | Key::Page_Down) {
            let rows = self.parser.borrow().screen().size().0 as isize;
            self.scroll_by(if key == Key::Page_Up { rows } else { -rows });
        } else {
            let app = self.parser.borrow().screen().application_cursor();
            let Some(text) = key_text(key, ctrl, alt, app) else {
                return false;
            };
            self.send(&text);
        }
        true
    }
}

fn key_text(key: Key, ctrl: bool, alt: bool, app: bool) -> Option<String> {
    let text = match key {
        Key::Return | Key::KP_Enter => "\r",
        Key::BackSpace => "\x7f",
        Key::Tab => "\t",
        Key::ISO_Left_Tab => "\x1b[Z",
        Key::Escape => "\x1b",
        Key::Insert => "\x1b[2~",
        Key::Delete => "\x1b[3~",
        Key::Page_Up => "\x1b[5~",
        Key::Page_Down => "\x1b[6~",
        Key::F1 => "\x1bOP",
        Key::F2 => "\x1bOQ",
        Key::F3 => "\x1bOR",
        Key::F4 => "\x1bOS",
        Key::F5 => "\x1b[15~",
        Key::F6 => "\x1b[17~",
        Key::F7 => "\x1b[18~",
        Key::F8 => "\x1b[19~",
        Key::F9 => "\x1b[20~",
        Key::F10 => "\x1b[21~",
        Key::F11 => "\x1b[23~",
        Key::F12 => "\x1b[24~",
        _ => {
            let suffix = match key {
                Key::Up => 'A',
                Key::Down => 'B',
                Key::Right => 'C',
                Key::Left => 'D',
                Key::Home => 'H',
                Key::End => 'F',
                _ => {
                    let mut ch = key.to_unicode()?;
                    if ctrl {
                        ch = match ch.to_ascii_uppercase() {
                            ' ' | '@'..='_' => (ch as u8 & 31) as char,
                            '?' => '\x7f',
                            _ => return None,
                        };
                    }
                    return Some(if alt {
                        format!("\x1b{ch}")
                    } else {
                        ch.to_string()
                    });
                }
            };
            let prefix = if ctrl {
                "[1;5"
            } else if alt {
                "[1;3"
            } else if app {
                "O"
            } else {
                "["
            };
            return Some(format!("\x1b{prefix}{suffix}"));
        }
    };
    Some(text.into())
}

fn screen_markup(screen: &Screen, running: bool) -> String {
    let (rows, cols) = screen.size();
    let (cy, cx) = screen.cursor_position();
    let cursor = running && !screen.hide_cursor() && screen.scrollback() == 0;
    let mut markup = String::new();
    for y in 0..rows {
        if y != 0 {
            markup.push('\n');
        }
        let plain = (Color::Default, Color::Default, false, false, false);
        let mut style = plain;
        let mut line = String::new();
        for x in 0..cols {
            let Some(cell) = screen.cell(y, x) else { break };
            if cell.is_wide_continuation() {
                continue;
            }
            let active = cursor && (y, x) == (cy, cx.min(cols - 1));
            let (mut fg, mut bg) = (cell.fgcolor(), cell.bgcolor());
            if active {
                fg = Color::Rgb(22, 30, 42);
                bg = Color::Rgb(151, 196, 255);
            } else if cell.inverse() {
                (fg, bg) = (bg, fg);
                if fg == Color::Default {
                    fg = Color::Idx(0);
                }
                if bg == Color::Default {
                    bg = Color::Idx(7);
                }
            }
            let next = (fg, bg, cell.bold(), cell.italic(), cell.underline());
            if next != style {
                if style != plain {
                    line.push_str("</span>");
                }
                if next != plain {
                    line.push_str("<span");
                    if fg != Color::Default {
                        line.push_str(&format!(" foreground=\"{}\"", color(fg)));
                    }
                    if bg != Color::Default {
                        line.push_str(&format!(" background=\"{}\"", color(bg)));
                    }
                    if cell.bold() {
                        line.push_str(" weight=\"bold\"");
                    }
                    if cell.italic() {
                        line.push_str(" style=\"italic\"");
                    }
                    if cell.underline() {
                        line.push_str(" underline=\"single\"");
                    }
                    line.push('>');
                }
                style = next;
            }
            match cell.contents() {
                "" => line.push(' '),
                text if text.contains(['&', '<', '>']) => {
                    line.push_str(&glib::markup_escape_text(text))
                }
                text => line.push_str(text),
            }
        }
        if style != plain {
            line.push_str("</span>");
        }
        markup.push_str(line.trim_end_matches(' '));
    }
    markup
}

fn color(value: Color) -> String {
    let (r, g, b) = match value {
        Color::Default => unreachable!(),
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Idx(i @ 0..=15) => {
            return [
                "#313746", "#e05764", "#38b584", "#d9a742", "#558de8", "#ad78e1", "#25a9b5",
                "#bbc3cf", "#778195", "#ff808b", "#78daaa", "#f7cf74", "#87b8ff", "#d3a6ff",
                "#74dadf", "#f7f9ff",
            ][i as usize]
                .into();
        }
        Color::Idx(i @ 16..=231) => {
            let n = i - 16;
            let scale = |v| if v == 0 { 0 } else { 55 + 40 * v };
            (scale(n / 36), scale(n / 6 % 6), scale(n % 6))
        }
        Color::Idx(i) => {
            let v = 8 + (i - 232) * 10;
            (v, v, v)
        }
    };
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn interactive_pty_uses_project_and_tracks_resize() {
        let project = tempfile::tempdir().unwrap();
        let shell = Shell::spawn(project.path(), "/bin/sh", &[], PtySize::default()).unwrap();
        let size = PtySize {
            rows: 14,
            cols: 97,
            ..Default::default()
        };
        shell.master.resize(size).unwrap();
        shell
            .input
            .send("test -t 0 && test -t 1 && pwd && stty size\r".into())
            .unwrap();
        let mut parser = Parser::new(size.rows, size.cols, 20);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let bytes = shell
                .output
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            parser.process(&bytes);
            let text = parser.screen().contents();
            if text.contains("14 97") {
                assert!(text.contains(project.path().to_str().unwrap()), "{text}");
                break;
            }
        }
        shell.input.send("exit\r".into()).unwrap();
        while shell
            .output
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
        {}
        assert!(matches!(
            shell.output.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
    }
}
