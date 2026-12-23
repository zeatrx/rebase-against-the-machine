#![cfg(feature = "mcp")]
mod common;

use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

struct Client {
    child: Child,
    lines: Receiver<String>,
    id: u32,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Client {
    fn start(root: &Path, write: bool) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ratm-mcp"));
        command
            .arg("--repo")
            .arg(root)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY");
        if write {
            command.arg("--write");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            lines,
            id: 0,
        };
        let init = client.request(
            "initialize",
            json!({
                "protocolVersion":"2025-11-25", "capabilities":{},
                "clientInfo":{"name":"integration-test","version":"1"}
            }),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "ratm-mcp", "{init}");
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}));
        let line = self.lines.recv_timeout(Duration::from_secs(8)).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], self.id, "{line}");
        response
    }

    fn call(&mut self, name: &str, arguments: Value, expect_error: bool) -> Value {
        let response = self.request("tools/call", json!({"name":name, "arguments":arguments}));
        let result = &response["result"];
        assert_eq!(result["isError"], expect_error, "{response}");
        result["structuredContent"].clone()
    }
}

#[test]
fn preview_merges_independent_yaml_keys_without_writing() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    common::conflict_file(
        root,
        "defaults.yml",
        false,
        "---\n",
        "---\nport: 22\n",
        "---\nhost: localhost\n",
    )?;
    let mut reader = Client::start(root, false);
    let info = reader.call("inspect_conflict", json!({"path":"defaults.yml"}), false);
    let preview = reader.call(
        "preview_resolution",
        json!({"path":"defaults.yml","version":info["version"],"choices":["both"]}),
        false,
    );
    assert_eq!(preview["content"], "---\nport: 22\nhost: localhost\n");
    assert_eq!(
        fs::read_to_string(root.join("defaults.yml"))?,
        info["working"]
    );
    Ok(())
}

#[test]
fn agent_can_review_then_apply_only_the_inspected_conflict() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    common::conflict(root, false)?;
    let file = root.join("sample.py");
    let original = fs::read_to_string(&file)?;
    let mut reader = Client::start(root, false);
    let tools = reader.request("tools/list", json!({}));
    assert!(
        !tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "apply_resolution")
    );
    let rejected = reader.request(
        "tools/call",
        json!({"name":"apply_resolution","arguments":{"preview_id":"test","stage":true}}),
    );
    assert!(rejected.get("error").is_some() || rejected["result"]["isError"] == true);
    let status = reader.call("merge_status", json!({}), false);
    assert_eq!(status["conflicts"], json!(["sample.py"]));
    assert_eq!(status["operation"], "merge");
    assert_eq!(status["writable"], false);
    for path in [
        "../sample.py",
        ".git/config",
        "/etc/passwd",
        "not-a-conflict",
    ] {
        reader.call("inspect_conflict", json!({"path":path}), true);
    }
    let inspect = json!({"path":"sample.py"});
    let info = reader.call("inspect_conflict", inspect.clone(), false);
    assert_eq!(info["blocks"][0]["current"], "value = 1\n");
    assert_eq!(info["blocks"][0]["incoming"], "value = 2\n");
    assert!(info["base"].as_str().unwrap().contains("value = 0"));
    reader.call(
        "preview_resolution",
        json!({"path":"sample.py","version":info["version"],"choices":["both"]}),
        true,
    );
    let appended = reader.call(
        "preview_resolution",
        json!({"path":"sample.py","version":info["version"],"choices":["append_both"]}),
        false,
    );
    assert_eq!(
        appended["content"],
        "# café\nvalue = 1\nvalue = 2\nprint(value)\n"
    );
    let plan = json!({"path":"sample.py","version":info["version"],"choices":["incoming"]});
    let preview = reader.call("preview_resolution", plan.clone(), false);
    assert_eq!(preview["content"], "# café\nvalue = 2\nprint(value)\n");
    assert_eq!(fs::read_to_string(&file)?, original);

    let mut writer = Client::start(root, true);
    for content in ["<<<<<<< HEAD\nv = 1\n", "if True\n"] {
        writer.call(
            "preview_resolution",
            json!({"path":"sample.py","version":info["version"],"content":content}),
            true,
        );
    }
    let preview = writer.call("preview_resolution", plan.clone(), false);
    let apply = json!({"preview_id":preview["preview_id"],"stage":true});
    fs::write(&file, format!("{original}# concurrent edit\n"))?;
    writer.call("apply_resolution", apply.clone(), true);
    assert!(fs::read_to_string(&file)?.ends_with("# concurrent edit\n"));
    writer.call("preview_resolution", plan, true);
    let updated = writer.call("inspect_conflict", inspect, false);
    let preview = writer.call(
        "preview_resolution",
        json!({"path":"sample.py","version":updated["version"],"choices":["current"]}),
        false,
    );
    writer.call("apply_resolution", apply, true);
    let apply = json!({"preview_id":preview["preview_id"],"stage":true});
    writer.call("apply_resolution", apply.clone(), false);
    writer.call("apply_resolution", apply, true);
    assert_eq!(
        writer.call("merge_status", json!({}), false)["conflicts"],
        json!([])
    );
    let staged = git2::Repository::open(root)?
        .index()?
        .get_path(Path::new("sample.py"), 0)
        .unwrap();
    let content = fs::read(&file)?;
    assert_eq!(
        git2::Repository::open(root)?
            .find_blob(staged.id)?
            .content(),
        content
    );
    assert_eq!(
        content,
        "# café\nvalue = 1\nprint(value)\n# concurrent edit\n".as_bytes()
    );
    Ok(())
}

#[test]
fn rebase_labels_and_unstaged_manual_resolution() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    common::conflict(root, true)?;
    let mut client = Client::start(root, true);
    let status = client.call("merge_status", json!({}), false);
    assert_eq!(status["operation"], "rebase");
    let info = client.call("inspect_conflict", json!({"path":"sample.py"}), false);
    assert!(
        info["current_label"]
            .as_str()
            .unwrap()
            .starts_with("Rebased so far")
    );
    assert!(
        info["incoming_label"]
            .as_str()
            .unwrap()
            .starts_with("Replayed commit")
    );
    assert!(info["current"].as_str().unwrap().contains("value = 2"));
    assert!(info["incoming"].as_str().unwrap().contains("value = 1"));
    let content = "# café\nvalue = 3\nprint(value)\n";
    let preview = client.call(
        "preview_resolution",
        json!({"path":"sample.py","version":info["version"],"content":content}),
        false,
    );
    client.call(
        "apply_resolution",
        json!({"preview_id":preview["preview_id"],"stage":false}),
        false,
    );
    assert_eq!(fs::read_to_string(root.join("sample.py"))?, content);
    assert_eq!(
        client.call("merge_status", json!({}), false)["conflicts"],
        json!(["sample.py"])
    );
    Ok(())
}
