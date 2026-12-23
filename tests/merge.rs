mod common;

use rebase_against_the_machine::merge::{self, Choice};
use std::fs;

#[test]
fn diff3_resolutions_preserve_surrounding_edits_and_line_endings() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    common::conflict(root, false)?;
    fs::write(
        root.join("sample.py"),
        concat!(
            "# before ☀\r\n<<<<<<< current\r\na = 1\r\n||||||| base\r\na = 0\r\n=======\r\na = 2\r\n>>>>>>> other\r\n",
            "# keep this\r\n<<<<<<< current\r\nb = 3\r\n=======\r\nc = 4\r\n>>>>>>> other\r\n# end"
        ),
    )?;
    let snapshot = merge::inspect(root, "sample.py")?;
    assert_eq!(
        snapshot.resolve(&[Choice::Incoming, Choice::AppendBoth])?,
        "# before ☀\r\na = 2\r\n# keep this\r\nb = 3\r\nc = 4\r\n# end"
    );
    assert!(snapshot.resolve(&[Choice::Both]).is_err());
    assert_eq!(snapshot.resolve(&[Choice::Both; 2])?, snapshot.working);
    Ok(())
}

#[test]
fn ordinary_markers_use_git_base_and_leave_other_conflicts_alone() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let base = "slurm_required_version: \"25.05.9\"\nslurm_upgrade: false\nslurm_user: slurm\n";
    let current = base.replace(
        "slurm_user: slurm",
        "slurm_user:\n  name: slurm\n  uid: 900",
    );
    let incoming = base.replace("25.05.9", "26.11.1");
    let file = |settings: &str, value| format!("# config\n{settings}# next\nport: {value}\n");
    common::conflict_file(
        root,
        "main.yml",
        false,
        &file(base, 1),
        &file(&current, 2),
        &file(&incoming, 3),
    )?;
    let other = "# next\n<<<<<<< HEAD\nport: 2\n=======\nport: 3\n>>>>>>> other\n";
    let working =
        format!("# edited\n<<<<<<< HEAD\n{current}=======\n{incoming}>>>>>>> other\n{other}");
    fs::write(root.join("main.yml"), working.replace('\n', "\r\n"))?;
    let snapshot = merge::inspect(root, "main.yml")?;
    let merged = snapshot.resolve(&[Choice::Both; 2])?;
    let expected = format!("# edited\n{}{other}", current.replace("25.05.9", "26.11.1"));
    assert_eq!(merged, expected.replace('\n', "\r\n"));
    assert_eq!(merge::blocks(&merged)?.len(), 1);
    assert!(merge::validate("main.yml", &merged).is_err());
    Ok(())
}

#[test]
fn both_combines_adjacent_changes_in_real_git_conflict() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    common::conflict_with(root, false, "a\nb\n", "a1\nb\n", "a\nb1\nb2\n")?;
    let snapshot = merge::inspect(root, "sample.py")?;
    assert_eq!(snapshot.resolve(&[Choice::Both])?, "a1\nb1\nb2\n");
    Ok(())
}

#[test]
fn diff3_narrows_overlaps_and_preserves_labels() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    common::conflict(root, false)?;
    let working = concat!(
        "<<<<<<<< ours\na1\nb1\nc\n|||||||| original\na\nb\nc\n========\na\nb2\nc2\n>>>>>>>> theirs\n",
        "<<<<<<< ours\ninsert\nkeep\n||||||| base\nkeep\nremove\n=======\nkeep\n>>>>>>> theirs\n",
        "<<<<<<< ours\nsame\n||||||| base\n=======\nsame\n>>>>>>> theirs\n",
    );
    fs::write(root.join("sample.py"), working.replace('\n', "\r\n"))?;
    let snapshot = merge::inspect(root, "sample.py")?;
    let merged = snapshot.resolve(&[Choice::Both; 3])?;
    let expected = "a1\n<<<<<<<< ours\nb1\n|||||||| original\nb\n========\nb2\n>>>>>>>> theirs\nc2\ninsert\nkeep\nsame\n";
    assert_eq!(merged, expected.replace('\n', "\r\n"));
    fs::write(root.join("sample.py"), &merged)?;
    assert_eq!(
        merge::inspect(root, "sample.py")?.resolve(&[Choice::Both])?,
        merged
    );
    Ok(())
}

#[test]
fn competing_insertions_and_delete_vs_edit_need_review() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    common::conflict(root, false)?;
    let working = concat!(
        "<<<<<<< ours\nadd\n||||||| base\n=======\nother\n>>>>>>> theirs\n",
        "<<<<<<< ours\n||||||| base\nold\n=======\nchanged\n>>>>>>> theirs\n",
    );
    fs::write(root.join("sample.py"), working)?;
    assert_eq!(
        merge::inspect(root, "sample.py")?.resolve(&[Choice::Both; 2])?,
        working
    );
    Ok(())
}

#[test]
fn repeated_stage_text_is_not_enough_to_choose_an_ancestor() {
    let working = "<<<<<<< ours\none\ntwo\n=======\nfirst\nsecond\n>>>>>>> theirs\n";
    let mut blocks = merge::blocks(working).unwrap();
    merge::infer_bases(
        &mut blocks,
        "first\ntwo\none\nsecond\n",
        "one\ntwo\none\ntwo\n",
        "first\nsecond\nfirst\nsecond\n",
    );
    assert_eq!(blocks[0].replacement(Choice::Both), working);
}

#[test]
fn partial_merge_keeps_an_unterminated_closing_marker_on_its_own_line() {
    let working = "<<<<<<< ours\nx1\ny\n||||||| base\nx\ny\n=======\nx2\ny2\n>>>>>>> theirs";
    let blocks = merge::blocks(working).unwrap();
    let result = blocks[0].replacement(Choice::Both);
    assert_eq!(
        result,
        "<<<<<<< ours\nx1\n||||||| base\nx\n=======\nx2\n>>>>>>> theirs\ny2\n"
    );
}

#[test]
fn language_aware_additions_in_real_git_conflicts() -> anyhow::Result<()> {
    for (path, before, left, right, after) in [
        (
            "defaults.yml",
            "---\nuser:\n",
            "  # owner\n  name: '{{ account }}'\n",
            "  uid: 900  # fixed\n",
            "  active: true\n",
        ),
        (
            "work.py",
            "class Work:\n",
            "    @staticmethod\n    def size():\n        return 2\n",
            "    def run(self):\n        pass\n",
            "    enabled = True\n",
        ),
        (
            "config.py",
            "# flags\n",
            "SIZE = 10\n",
            "NAME = 'Twig'\n",
            "",
        ),
        (
            "prefs.py",
            "settings = {\n",
            "    'size': 10,\n",
            "    'name': 'Twig',\n",
            "}\n",
        ),
        (
            "deploy.sh",
            "#!/bin/bash\n",
            "start() {\n  echo start\n}\n",
            "function stop { echo stop; }\n",
            "exit 0\n",
        ),
        (
            "env.bash",
            "# settings\n",
            "export HOST='localhost'\n",
            "PORT=80\n",
            "",
        ),
        (
            "deploy",
            "#!/usr/bin/env bash\n",
            "FIRST=one\n",
            "SECOND=two\n",
            "",
        ),
    ] {
        let tmp = tempfile::tempdir()?;
        let file = |middle: &str| format!("{before}{middle}{after}");
        common::conflict_file(
            tmp.path(),
            path,
            false,
            &file(""),
            &file(left),
            &file(right),
        )?;
        let snapshot = merge::inspect(tmp.path(), path)?;
        let result = snapshot.resolve(&[Choice::Both])?;
        assert_eq!(result, file(&format!("{left}{right}")), "{path}");
        merge::validate(path, &result)?;
    }
    Ok(())
}

fn diff3(
    path: &str,
    before: &str,
    base: &str,
    left: &str,
    right: &str,
    after: &str,
) -> anyhow::Result<(String, String)> {
    let tmp = tempfile::tempdir()?;
    common::conflict_file(tmp.path(), path, false, "original\n", "left\n", "right\n")?;
    let working = format!(
        "{before}<<<<<<< ours\n{left}||||||| base\n{base}=======\n{right}>>>>>>> theirs\n{after}"
    );
    fs::write(tmp.path().join(path), &working)?;
    let result = merge::inspect(tmp.path(), path)?.resolve(&[Choice::Both])?;
    Ok((working, result))
}

#[test]
fn yaml_combines_nested_edits_by_key_and_preserves_a_reorder() -> anyhow::Result<()> {
    let (_, result) = diff3(
        "vars.yaml",
        "---\n",
        "user:\n  shell: /bin/bash\n  uid: 1\n  name: me\n",
        "user:\n  uid: 1\n  name: you\n  shell: /bin/bash\n",
        "user:\n  shell: /bin/zsh # login\n  uid: 2\n  name: me\n",
        "",
    )?;
    assert_eq!(
        result,
        "---\nuser:\n  uid: 2\n  name: you\n  shell: /bin/zsh # login\n"
    );
    Ok(())
}

#[test]
fn structured_conflicts_retain_only_the_contested_name() -> anyhow::Result<()> {
    for (path, a, b, x, y) in [
        ("vars.yml", "a: 1\n", "b: 2\n", "x: 1\n", "x: 2\n"),
        (
            "run.py",
            "a = 1\n",
            "b = 2\n",
            "def run():\n    return 1\n",
            "def run():\n    return 2\n",
        ),
        (
            "run.bash",
            "A=1\n",
            "B=2\n",
            "run() { echo 1; }\n",
            "run() { echo 2; }\n",
        ),
    ] {
        let (_, merged) = diff3(path, "", "", &format!("{a}{x}"), &format!("{y}{b}"), "")?;
        assert_eq!(
            merged,
            format!("{a}<<<<<<< ours\n{x}||||||| base\n=======\n{y}>>>>>>> theirs\n{b}"),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn data_commands_and_ambiguous_names_are_not_independent_declarations() -> anyhow::Result<()> {
    for (path, before, left, right, after) in [
        ("plain.txt", "", "a: 1\n", "b: 2\n", ""),
        (
            "script.sh",
            "cat <<'EOF'\n",
            "FIRST=1\n",
            "SECOND=2\n",
            "EOF\n",
        ),
        (
            "settings.py",
            "text = '''\n",
            "FIRST=1\n",
            "SECOND=2\n",
            "'''\n",
        ),
        ("vars.yml", "text: |\n", "  first: 1\n", "  second: 2\n", ""),
        (
            "tasks.yml",
            "",
            "- name: Start\n  command: start\n",
            "- name: Stop\n  command: stop\n",
            "",
        ),
        ("vars.yml", "", "x: 1\nx: 2\n", "y: 1\n", ""),
        ("vars.yml", "", "'x': 1\n", "x: 2\n", ""),
        ("script.bash", "", "cd here\n", "echo there\n", ""),
        ("script.sh", "", "A=$(date)\n", "B=$A\n", ""),
        ("script.py", "", "a = run()\n", "b = a\n", ""),
        ("script.py", "", "a = 1\na = 2\n", "b = 2\n", ""),
    ] {
        let (original, merged) = diff3(path, before, "", left, right, after)?;
        assert_eq!(merged, original, "{path}: {before}");
    }
    Ok(())
}

#[test]
fn duplicate_yaml_keys_are_rejected_within_the_same_mapping() {
    let err = merge::validate("vars.yml", "user:\n  uid: 1\n  'uid': 2\n").unwrap_err();
    assert!(err.to_string().contains("uid"));
    assert!(merge::validate("vars.yaml", "a:\n  uid: 1\nb:\n  uid: 2\n").is_ok());
    assert!(merge::validate("vars.yml", "a: {uid: 1, uid: 2}\n").is_err());
}

#[test]
fn newly_added_yaml_mapping_keeps_its_header_once() -> anyhow::Result<()> {
    let (_, merged) = diff3(
        "vars.yml",
        "",
        "",
        "user:\r\n  uid: 42\r\n",
        "user:\r\n  name: slurm\r\n",
        "",
    )?;
    assert_eq!(merged, "user:\r\n  uid: 42\r\n  name: slurm\r\n");
    Ok(())
}

#[test]
fn competing_renames_and_order_changes_are_not_combined() -> anyhow::Result<()> {
    for (base, left, right) in [
        ("x: 1\n", "a: 1\n", "b: 1\n"),
        ("x: 1\n", "a: 1\n", "x: 2\n"),
        (
            "a: 1\nb: 2\nc: 3\n",
            "b: 2\na: 1\nc: 3\n",
            "c: 3\nb: 2\na: 1\n",
        ),
    ] {
        let (original, merged) = diff3("config.yml", "", base, left, right, "")?;
        assert_eq!(merged, original);
    }
    Ok(())
}

#[test]
fn independent_changes_within_an_existing_function_still_merge() -> anyhow::Result<()> {
    let base = "def greet():\n    x = 0\n    y = 0\n    return x + y\n";
    let (_, merged) = diff3(
        "main.py",
        "",
        base,
        &base.replace("x = 0", "x = 1"),
        &base.replace("y = 0", "y = 2"),
        "",
    )?;
    assert_eq!(
        merged,
        "def greet():\n    x = 1\n    y = 2\n    return x + y\n"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn conflict_replaced_by_symlink_cannot_escape_repository() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    common::conflict(root, false)?;
    let snapshot = merge::inspect(root, "sample.py")?;
    let outside = tempfile::NamedTempFile::new()?;
    fs::write(outside.path(), &snapshot.working)?;
    fs::rename(root.join("sample.py"), root.join("original"))?;
    std::os::unix::fs::symlink(outside.path(), root.join("sample.py"))?;
    assert!(merge::inspect(root, "sample.py").is_err());
    assert!(merge::apply(root, "sample.py", &snapshot.version, "pass\n", true).is_err());
    assert_eq!(fs::read_to_string(outside.path())?, snapshot.working);
    Ok(())
}
