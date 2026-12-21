use crate::{Workbench, ui::*};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sourceview5::{self as source, gio, glib, gtk, prelude::*};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
};

const SCHEMA: &str = "SELECT name, type, sql FROM main.sqlite_schema
WHERE type IN ('table', 'view') AND name NOT GLOB 'sqlite_*'
ORDER BY name COLLATE NOCASE;";

// Each request gets a fresh connection. Authorize SQLite operations, including
// those in views and CTEs, rather than trying to parse SQL in the UI.
const READER: &str = r#"
import json, pathlib, resource, signal, sqlite3 as s, sys

def authorize(op, arg, function, database, source):
    if op in (s.SQLITE_SELECT, s.SQLITE_READ, s.SQLITE_RECURSIVE):
        return s.SQLITE_OK
    if op == s.SQLITE_FUNCTION and function.lower() not in (
        'load_extension', 'fts3_tokenizer', 'readfile', 'writefile'):
        return s.SQLITE_OK
    return s.SQLITE_DENY

def cell(value):
    if value is None:
        return 'NULL'
    if isinstance(value, bytes):
        return f'BLOB ({len(value)} bytes)'
    text = str(value).replace('\0', '␀')
    return text if len(text) <= 1024 else text[:1023] + '…'

signal.alarm(5)
resource.setrlimit(resource.RLIMIT_AS, (256 << 20, 256 << 20))
try:
    uri = pathlib.Path(sys.argv[1]).absolute().as_uri() + '?mode=ro'
    db = s.connect(uri, uri=True, timeout=1)
    db.execute('PRAGMA trusted_schema = OFF')
    db.execute('PRAGMA temp_store = MEMORY')
    db.execute('PRAGMA query_only = ON')
    if hasattr(db, 'setlimit'):
        db.setlimit(s.SQLITE_LIMIT_LENGTH, 8 << 20)
        db.setlimit(s.SQLITE_LIMIT_ATTACHED, 0)
    db.set_authorizer(authorize)
    cur = db.execute(sys.stdin.buffer.read().decode())
    if not cur.description:
        raise ValueError('Enter one read-only SELECT statement.')
    columns = [cell(c[0]) for c in cur.description[:48]]
    rows = []
    more = False
    for row in cur:
        if len(rows) >= min(200, 2000 // len(columns)):
            more = True
            break
        rows.append([cell(v) for v in row[:48]])
    print(json.dumps(dict(columns=columns, rows=rows, more=more, width=len(cur.description))))
except (s.Error, ValueError) as error:
    sys.exit(str(error)[:512])
"#;

#[derive(Deserialize)]
struct Results {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
    more: bool,
    width: usize,
}

fn query(path: &Path, sql: &str) -> Result<Results> {
    ensure!(path.is_file(), "Choose a local SQLite database file.");
    ensure!(sql.len() <= 65536, "SQL is limited to 64 KiB.");
    let mut child = Command::new("python3")
        .args(["-I", "-S", "-c", READER])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Cannot start system Python 3")?;
    let written = child.stdin.take().unwrap().write_all(sql.as_bytes());
    let output = child.wait_with_output()?;
    ensure!(output.status.code().is_some(), "Query stopped (5 s limit).");
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
            .trim()
            .replace('\0', "␀")
    );
    written?;
    Ok(serde_json::from_slice(&output.stdout)?)
}

struct Explorer {
    path: PathBuf,
    sql: source::Buffer,
    tables: gtk::Box,
    results: gtk::ScrolledWindow,
    status: gtk::Label,
}

impl Workbench {
    pub fn database(self: &Rc<Self>) {
        gtk::FileDialog::builder()
            .title("Open SQLite database")
            .initial_folder(&gio::File::for_path(&self.root))
            .build()
            .open(
                self.window.upgrade().as_ref(),
                gio::Cancellable::NONE,
                glib::clone!(
                    #[weak(rename_to = ide)]
                    self,
                    move |result| {
                        let Ok(file) = result else { return };
                        if let Some(path) = file.path() {
                            ide.show_database(path);
                        } else {
                            ide.message("Cannot open database", "Choose a local SQLite file.");
                        }
                    }
                ),
            );
    }

    pub fn show_database(&self, path: PathBuf) {
        let Some(parent) = self.window.upgrade() else {
            return;
        };
        let window = gtk::Window::builder()
            .transient_for(&parent)
            .destroy_with_parent(true)
            .title(format!("{} — SQLite explorer", name(&path)))
            .default_width(960)
            .default_height(640)
            .build();
        window.add_css_class("workbench");
        window.set_widget_name("database");
        let body = column(0);
        let header = row(10);
        header.add_css_class("header");
        header.append(&icon("table", 18));
        let file = flexible(&path.to_string_lossy(), "strong");
        file.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        header.append(&file);
        header.append(&label("Read only  ·  200 rows max", "muted"));
        let run = gtk::Button::with_label("Run SQL");
        run.set_widget_name("run-query");
        run.add_css_class("run");
        run.set_tooltip_text(Some("Run query  ·  Ctrl+Enter"));
        header.append(&run);
        body.append(&header);

        let sql = source::Buffer::new(None);
        sql.set_language(source::LanguageManager::default().language("sql").as_ref());
        sql.set_text(SCHEMA);
        let editor = source::View::with_buffer(&sql);
        editor.set_top_margin(10);
        editor.set_left_margin(10);
        editor.set_monospace(true);
        self.appearance.style_view(&editor);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[strong]
            run,
            move |_, key, _, state| {
                if key == gtk::gdk::Key::Return
                    && state.contains(gtk::gdk::ModifierType::CONTROL_MASK)
                {
                    if run.is_sensitive() {
                        run.emit_clicked();
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        editor.add_controller(keys);
        let db = Rc::new(Explorer {
            path,
            sql,
            tables: column(2),
            results: gtk::ScrolledWindow::new(),
            status: flexible("", "footer"),
        });
        db.tables.add_css_class("tree");
        db.tables.set_widget_name("db-tables");
        db.status.set_widget_name("db-summary");
        db.status.set_single_line_mode(true);
        let sidebar = column(0);
        sidebar.add_css_class("sidebar");
        let schema = db.shortcut(&run, "Schema", SCHEMA.to_owned());
        schema.add_css_class("stage");
        sidebar.append(&schema);
        sidebar.append(&scroll(&db.tables));
        let right = gtk::Paned::new(gtk::Orientation::Vertical);
        right.set_start_child(Some(&scroll(&editor)));
        right.set_position(145);
        right.set_resize_start_child(false);
        right.set_end_child(Some(&db.results));
        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.set_start_child(Some(&sidebar));
        split.set_position(210);
        split.set_resize_start_child(false);
        split.set_end_child(Some(&right));
        body.append(&split);
        body.append(&db.status);
        window.set_child(Some(&body));
        run.connect_clicked(move |run| db.execute(run));
        window.present();
        run.emit_clicked();
    }
}

impl Explorer {
    fn shortcut(&self, run: &gtk::Button, title: &str, query: String) -> gtk::Button {
        let button = gtk::Button::new();
        let caption = flexible(title, "strong");
        caption.set_single_line_mode(true);
        button.set_child(Some(&caption));
        button.set_tooltip_text(Some(&query));
        run.bind_property("sensitive", &button, "sensitive")
            .sync_create()
            .build();
        let buffer = self.sql.clone();
        button.connect_clicked(glib::clone!(
            #[weak]
            run,
            move |_| {
                // Keep the previous query available through Undo.
                buffer.begin_user_action();
                buffer.delete(&mut buffer.start_iter(), &mut buffer.end_iter());
                buffer.insert_at_cursor(&query);
                buffer.end_user_action();
                run.emit_clicked();
            }
        ));
        button
    }

    fn execute(self: &Rc<Self>, run: &gtk::Button) {
        let (start, end) = self.sql.bounds();
        let sql = self.sql.text(&start, &end, false).to_string();
        let schema = sql == SCHEMA;
        let path = self.path.clone();
        self.status.set_text("Running query…");
        self.status.remove_css_class("problem");
        self.results.set_child(gtk::Widget::NONE);
        run.set_sensitive(false);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = db)]
            self,
            #[weak]
            run,
            async move {
                let result = gio::spawn_blocking(move || query(&path, &sql)).await;
                run.set_sensitive(true);
                match result.unwrap_or_else(|_| Err(anyhow::anyhow!("Query worker failed"))) {
                    Ok(data) => db.display(&run, data, schema),
                    Err(error) => {
                        db.status.add_css_class("problem");
                        db.status.set_text(&error.to_string());
                    }
                }
                db.status.set_tooltip_text(Some(&db.status.text()));
            }
        ));
    }

    fn display(&self, run: &gtk::Button, data: Results, schema: bool) {
        if schema {
            clear(&self.tables);
            for entry in &data.rows {
                let name = &entry[0];
                // Never generate SQL from a shortened identifier.
                if name.ends_with('…') && name.chars().count() == 1024 {
                    continue;
                }
                let sql = format!("SELECT * FROM main.\"{}\";", name.replace('"', "\"\""));
                self.tables.append(&self.shortcut(run, name, sql));
            }
        }
        let grid = gtk::Grid::builder()
            .column_spacing(2)
            .row_spacing(2)
            .build();
        grid.add_css_class("tree");
        for (y, values) in std::iter::once(&data.columns).chain(&data.rows).enumerate() {
            for (x, value) in values.iter().enumerate() {
                let cell = label(value, if y == 0 { "strong" } else { "item" });
                cell.set_selectable(true);
                if y % 2 == 1 {
                    cell.add_css_class("sidebar");
                }
                if schema && x == 2 {
                    cell.set_wrap(true);
                    cell.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                    cell.set_max_width_chars(60);
                } else {
                    cell.set_single_line_mode(true);
                    cell.set_width_chars(value.chars().count().clamp(4, 24) as i32);
                    cell.set_max_width_chars(40);
                    cell.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    cell.set_tooltip_text(Some(value));
                }
                grid.attach(&cell, x as i32, y as i32, 1, 1);
            }
        }
        self.results.set_child(Some(&grid));
        let mut summary = format!("{} rows  ·  {} columns", data.rows.len(), data.width);
        if data.more || data.width > data.columns.len() {
            summary.push_str("  ·  Preview limited — narrow the SELECT or use OFFSET");
        } else if schema {
            summary.push_str("  ·  Select a table or view to browse rows");
        }
        self.status.set_text(&summary);
    }
}
