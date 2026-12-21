//! One bounded stdio session per explicit command. Each session sees a fresh
//! snapshot, including unsaved Python buffers, and owns no GTK objects.
use crate::workspace;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sourceview5::glib;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

pub fn python(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("py" | "pyi")
    )
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: i32,
    pub character: i32,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub start: Position,
    pub end: Position,
}

#[derive(Deserialize)]
struct Location {
    uri: String,
    range: Span,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextEdit {
    range: Span,
    new_text: String,
}

#[derive(Deserialize)]
struct Target {
    uri: String,
    version: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocumentEdit {
    text_document: Target,
    edits: Vec<TextEdit>,
}

pub enum Action {
    Definition,
    References,
    Complete,
    Rename { old: String, new: String },
}

pub struct Query {
    pub root: PathBuf,
    pub path: PathBuf,
    pub cursor: Position,
    pub buffers: BTreeMap<PathBuf, String>,
    pub action: Action,
}

pub struct Change {
    pub path: PathBuf,
    pub before: String,
    pub spans: Vec<Span>,
}

pub enum Answer {
    Locations(Vec<(PathBuf, Span)>),
    Completions(Vec<String>),
    Rename(Vec<Change>),
}

fn send(out: &mut impl Write, msg: Value) -> Result<()> {
    let data = serde_json::to_vec(&msg)?;
    write!(out, "Content-Length: {}\r\n\r\n", data.len())?;
    out.write_all(&data)?;
    out.flush()?;
    Ok(())
}

fn receive(input: &mut impl BufRead) -> Result<Value> {
    let mut length = None;
    let mut headers = input.by_ref().take(8192);
    loop {
        let mut line = String::new();
        ensure!(
            headers.read_line(&mut line)? > 0,
            "Jedi closed the connection"
        );
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("Content-Length")
        {
            length = Some(value.trim().parse::<usize>()?);
        }
    }
    let size = length.context("Missing LSP message length")?;
    ensure!(size <= 16 * 1024 * 1024, "Jedi response too large");
    let mut data = vec![0; size];
    input.read_exact(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}

struct Rpc<R, W> {
    input: R,
    out: W,
}

impl<R: BufRead, W: Write> Rpc<R, W> {
    fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        send(
            &mut self.out,
            json!({"jsonrpc":"2.0","method":method,"params":params}),
        )
    }

    fn request(&mut self, id: u32, method: &str, params: Value) -> Result<Value> {
        send(
            &mut self.out,
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
        )?;
        loop {
            let mut msg = receive(&mut self.input)?;
            if msg.get("method").is_some() {
                if let Some(id) = msg.get("id") {
                    send(
                        &mut self.out,
                        json!({"jsonrpc":"2.0","id":id,
                        "error":{"code":-32601,"message":"Unsupported client request"}}),
                    )?;
                }
                continue;
            }
            if msg["id"] == id {
                if let Some(error) = msg.get("error") {
                    bail!(
                        "Jedi: {}",
                        error["message"].as_str().unwrap_or("request failed")
                    );
                }
                return Ok(msg.get_mut("result").context("Missing Jedi result")?.take());
            }
        }
    }
}

fn uri(path: &Path) -> Result<String> {
    Ok(glib::filename_to_uri(path, None)?.to_string())
}

fn project_path(root: &Path, uri: &str) -> Result<PathBuf> {
    ensure!(!uri.contains('\0'), "Invalid file URI");
    let (path, host) = glib::filename_from_uri(uri)?;
    ensure!(
        host.is_none()
            && path.starts_with(root)
            && path.canonicalize()? == path
            && python(&path)
            && path.is_file(),
        "Not a local project Python file: {}",
        path.display()
    );
    Ok(path)
}

fn locations(raw: Value) -> Result<Vec<Location>> {
    if raw.is_null() {
        return Ok(vec![]);
    }
    if raw.is_array() {
        Ok(serde_json::from_value(raw)?)
    } else {
        Ok(vec![serde_json::from_value(raw)?])
    }
}

impl Query {
    pub fn run(self: std::sync::Arc<Self>) -> Result<Answer> {
        let exe = glib::find_program_in_path("jedi-language-server")
            .unwrap_or_else(|| self.root.join(".venv/bin/jedi-language-server"));
        ensure!(
            exe.is_file(),
            "Open Run → Python Environment to create .venv and install Jedi Language Server, or put jedi-language-server on PATH."
        );
        let mut child = Command::new(exe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Could not start jedi-language-server")?;
        let mut rpc = Rpc {
            input: BufReader::new(child.stdout.take().unwrap()),
            out: child.stdin.take().unwrap(),
        };
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let result = self.session(&mut rpc);
            let _ = rpc.request(4, "shutdown", Value::Null);
            let _ = rpc.notify("exit", Value::Null);
            drop(rpc);
            let _ = tx.send(result);
        });
        let result = rx.recv_timeout(Duration::from_secs(25));
        if result.is_ok() {
            for _ in 0..10 {
                if child.try_wait()?.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        result.context("Jedi timed out or disconnected")?
    }

    fn session(&self, rpc: &mut Rpc<impl BufRead, impl Write>) -> Result<Answer> {
        // GTK and Jedi both count Unicode code points, not bytes or UTF-16 units.
        let init = rpc.request(1, "initialize", json!({
            "processId":std::process::id(), "rootUri":uri(&self.root)?,
            "capabilities":{"general":{"positionEncodings":["utf-32"]},
                "workspace":{"workspaceEdit":{"documentChanges":true}}},
            "initializationOptions":{"completion":{"disableSnippets":true},"diagnostics":{"enable":false}}
        }))?;
        ensure!(
            init["capabilities"]["positionEncoding"] == "utf-32",
            "Update jedi-language-server for UTF-32 position support."
        );
        rpc.notify("initialized", json!({}))?;
        for (path, text) in &self.buffers {
            rpc.notify(
                "textDocument/didOpen",
                json!({"textDocument":{
                    "uri":uri(path)?, "languageId":"python", "version":1, "text":text
                }}),
            )?;
        }
        let mut params = json!({"textDocument":{"uri":uri(&self.path)?}, "position":self.cursor});
        if matches!(self.action, Action::Complete) {
            let value = rpc.request(2, "textDocument/completion", params)?;
            let items = value.get("items").unwrap_or(&value);
            let words = items
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| item["insertTextFormat"] != 2 && item["textEdit"].is_null())
                .filter_map(|item| {
                    item["insertText"]
                        .as_str()
                        .or_else(|| item["label"].as_str())
                })
                .filter(|word| !word.is_empty() && !word.chars().any(char::is_control))
                .map(str::to_owned)
                .collect();
            return Ok(Answer::Completions(words));
        }
        let value = if matches!(self.action, Action::Definition) {
            rpc.request(2, "textDocument/definition", params.clone())?
        } else {
            let mut refs = params.clone();
            refs["context"] = json!({"includeDeclaration":true});
            rpc.request(2, "textDocument/references", refs)?
        };
        let refs = locations(value)?;
        if let Action::Rename { old, new } = &self.action {
            let mut files = BTreeMap::<PathBuf, Vec<Span>>::new();
            for loc in refs {
                let path = project_path(&self.root, &loc.uri)?;
                ensure!(
                    !path
                        .strip_prefix(&self.root)?
                        .components()
                        .any(|c| matches!(
                            c.as_os_str().to_str(),
                            Some(".venv" | ".git" | "site-packages")
                        )),
                    "Cannot rename symbols in dependencies"
                );
                files.entry(path).or_default().push(loc.range);
            }
            ensure!(
                files.get(&self.path).is_some_and(|spans| spans
                    .iter()
                    .any(|s| s.start <= self.cursor && self.cursor <= s.end)),
                "No renameable symbol here"
            );
            ensure!(files.len() <= 100, "Rename affects too many files");
            let mut changes = BTreeMap::new();
            for (path, mut spans) in files {
                spans.sort();
                spans.dedup();
                let before = workspace::read_text(&path)?;
                ensure!(
                    self.buffers.get(&path).is_none_or(|s| *s == before),
                    "File changed on disk: {}",
                    path.display()
                );
                changes.insert(
                    path.clone(),
                    Change {
                        path,
                        before,
                        spans,
                    },
                );
            }
            params["newName"] = json!(new);
            let mut edit = rpc.request(3, "textDocument/rename", params)?;
            let docs: Vec<DocumentEdit> = serde_json::from_value(edit["documentChanges"].take())
                .context("Jedi could not safely rename this symbol using text edits")?;
            let mut checked = Vec::new();
            for doc in docs {
                let path = project_path(&self.root, &doc.text_document.uri)?;
                let version = i32::from(self.buffers.contains_key(&path));
                ensure!(
                    doc.text_document.version.is_none_or(|v| v == version),
                    "Stale edit"
                );
                let change = changes.remove(&path).context("Unexpected rename target")?;
                change.verify(old, new, doc.edits)?;
                checked.push(change);
            }
            ensure!(changes.is_empty(), "Jedi could not rename all references");
            return Ok(Answer::Rename(checked));
        }
        Ok(Answer::Locations(
            refs.into_iter()
                .filter_map(|loc| Some((project_path(&self.root, &loc.uri).ok()?, loc.range)))
                .collect(),
        ))
    }
}

impl Change {
    // Jedi's difflib edits may span multiple lines or change only a suffix.
    // Accept them only if they exactly reproduce the semantic reference edits.
    fn verify(&self, old: &str, new: &str, mut edits: Vec<TextEdit>) -> Result<()> {
        let text = self.before.replace("\r\n", "\n");
        ensure!(
            !text.contains(['\r', '\u{2029}']),
            "Unsupported line separator"
        );
        let mut lines = vec![0];
        lines.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        let offset = |p: Position| -> Result<usize> {
            let start = *lines.get(p.line as usize).context("Invalid edit line")?;
            let line = text[start..].split_inclusive('\n').next().unwrap_or("");
            let byte = line
                .char_indices()
                .map(|(i, _)| i)
                .chain([line.len()])
                .nth(p.character as usize)
                .context("Invalid edit column")?;
            Ok(start + byte)
        };
        let apply = |edits: &[TextEdit], semantic: bool| -> Result<String> {
            let mut result = String::new();
            let mut pos = 0;
            for edit in edits {
                let start = offset(edit.range.start)?;
                let end = offset(edit.range.end)?;
                ensure!(pos <= start && start <= end, "Overlapping rename edits");
                if semantic {
                    ensure!(
                        edit.range.start.line == edit.range.end.line
                            && edit.range.start.character >= 0
                            && edit.range.end.character > edit.range.start.character,
                        "Invalid reference range"
                    );
                    ensure!(&text[start..end] == old, "Stale or ambiguous reference");
                    ensure!(
                        !text[..start].ends_with(super::word_char)
                            && !text[end..].starts_with(super::word_char),
                        "Reference only covers part of an identifier"
                    );
                }
                result.push_str(&text[pos..start]);
                result.push_str(&edit.new_text.replace("\r\n", "\n"));
                pos = end;
            }
            result.push_str(&text[pos..]);
            Ok(result)
        };
        edits.sort_by_key(|e| e.range);
        let expected: Vec<_> = self
            .spans
            .iter()
            .map(|&range| TextEdit {
                range,
                new_text: new.to_owned(),
            })
            .collect();
        ensure!(
            apply(&expected, true)? == apply(&edits, false)?,
            "Jedi edits disagree with references in {}",
            self.path.display()
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::Arc};

    fn at(line: i32, character: i32) -> Position {
        Position { line, character }
    }

    #[test]
    fn rpc_skips_notifications_and_handles_interleaved_requests() -> Result<()> {
        let mut bytes = vec![];
        send(
            &mut bytes,
            json!({"method":"window/logMessage","params":{"message":"🦀"}}),
        )?;
        send(&mut bytes, json!({"method":"unsupported","id":1}))?;
        send(&mut bytes, json!({"id":1,"result":["Δ"]}))?;
        let mut rpc = Rpc {
            input: bytes.as_slice(),
            out: vec![],
        };
        assert_eq!(rpc.request(1, "initialize", json!({}))?, json!(["Δ"]));
        let mut sent = rpc.out.as_slice();
        assert_eq!(receive(&mut sent)?["method"], "initialize");
        assert_eq!(receive(&mut sent)?["error"]["code"], -32601);
        assert!(receive(&mut &b"Content-Length: 999999999\r\n\r\n"[..]).is_err());
        Ok(())
    }

    #[test]
    fn rename_accepts_partial_diffs_but_rejects_unrelated_or_stale_edits() -> Result<()> {
        let change = Change {
            path: "test.py".into(),
            before: "# test\r\n'🦀'; foo() # foo\r\n".into(),
            spans: vec![Span {
                start: at(1, 5),
                end: at(1, 8),
            }],
        };
        let insert = |column| TextEdit {
            range: Span {
                start: at(1, column),
                end: at(1, column),
            },
            new_text: "_new".into(),
        };
        change.verify("foo", "foo_new", vec![insert(8)])?;
        assert!(
            change
                .verify("foo", "foo_new", vec![insert(8), insert(16)])
                .is_err()
        );
        assert!(change.verify("bar", "foo_new", vec![insert(8)]).is_err());
        assert!(change.verify("foo", "foo_new", vec![insert(99)]).is_err());
        Ok(())
    }

    #[test]
    fn restricts_results_to_local_project_sources() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().canonicalize()?;
        let root = dir.join("project");
        fs::create_dir(&root)?;
        let path = root.join("a # b.py");
        fs::write(&path, "")?;
        assert_eq!(project_path(&root, &uri(&path)?)?, path);
        let outside = dir.join("other.py");
        fs::write(&outside, "")?;
        assert!(project_path(&root, &uri(&outside)?).is_err());
        assert!(project_path(&root, "file://remote/test.py").is_err());
        #[cfg(unix)]
        {
            let link = root.join("alias.py");
            std::os::unix::fs::symlink(outside, &link)?;
            assert!(project_path(&root, &uri(&link)?).is_err());
        }
        Ok(())
    }

    #[test]
    fn live_jedi() -> Result<()> {
        if std::env::var_os("RATM_TEST_JEDI").is_none() {
            return Ok(());
        }
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let path = root.join("main.py");
        let helper = root.join("helpers.py");
        let source = "from helpers import greet\nprint(greet())  # greet\n";
        fs::write(&helper, "def greet():\n    return 'greet'\n")?;
        fs::write(&path, source)?;
        let run = |action, text: &str, cursor| {
            Arc::new(Query {
                root: root.clone(),
                path: path.clone(),
                cursor,
                buffers: BTreeMap::from([(path.clone(), text.to_owned())]),
                action,
            })
            .run()
        };
        let cursor = at(1, 8);
        let Answer::Locations(defs) = run(Action::Definition, source, cursor)? else {
            panic!()
        };
        assert!(
            defs.iter()
                .any(|(p, s)| p == &helper && s.start == at(0, 4))
        );
        let Answer::Locations(refs) = run(Action::References, source, cursor)? else {
            panic!()
        };
        assert_eq!(refs.len(), 3);
        let Answer::Completions(words) = run(Action::Complete, "'🦀'.upp", at(0, 7))? else {
            panic!()
        };
        assert!(words.iter().any(|s| s == "upper"));
        let rename = || Action::Rename {
            old: "greet".into(),
            new: "greet_user".into(),
        };
        let Answer::Rename(changes) = run(rename(), source, cursor)? else {
            panic!()
        };
        assert_eq!(changes.len(), 2);
        assert_eq!(changes.iter().map(|c| c.spans.len()).sum::<usize>(), 3);
        assert_eq!(fs::read_to_string(&path)?, source);
        fs::write(&path, "# stale\n")?;
        assert!(run(rename(), source, cursor).is_err());
        Ok(())
    }
}
