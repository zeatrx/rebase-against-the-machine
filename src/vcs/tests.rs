use super::repository::*;
use crate::common;
use anyhow::Result;
use git2::Repository;
use std::{fs, path::Path};

#[test]
fn previews_distinguish_index_worktree_and_history_without_writing() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let repo = Repository::init(&root)?;
    let path = Path::new("example.py");
    let mut index = repo.index()?;
    fs::write(root.join(path), "original\n")?;
    index.add_path(path)?;
    let tree = repo.find_tree(index.write_tree()?)?;
    let author = git2::Signature::now("Fixture", "test@example.com")?;
    let id = repo.commit(Some("HEAD"), &author, &author, "First", &tree, &[])?;
    fs::write(root.join(path), "in index\n")?;
    index.add_path(path)?;
    index.write()?;
    fs::write(root.join(path), "on disk\n")?;
    let before = fs::read(repo.path().join("index"))?;
    let snapshot = inspect(&root)?;
    assert_eq!(snapshot.changes.len(), 2);
    for file in &snapshot.changes {
        let diff = preview(&root, &Selection::File(file.clone()))?;
        if file.staged {
            assert!(diff.contains("-original\n+in index"), "{diff}");
        } else {
            assert!(diff.contains("-in index\n+on disk"), "{diff}");
        }
    }
    assert!(preview(&root, &Selection::Commit(id))?.contains("+original"));
    assert_eq!(before, fs::read(repo.path().join("index"))?);
    Ok(())
}

fn cli_fixture() -> Result<Option<tempfile::TempDir>> {
    let Some(home) = std::env::var_os("HOME") else {
        return Ok(None);
    };
    let projects = Path::new(&home).join("git");
    if !projects.is_dir() || projects.canonicalize()? != projects {
        return Ok(None);
    }
    let temp = tempfile::tempdir_in(&projects)?;
    assert_eq!(
        temp.path().canonicalize()?.parent(),
        Some(projects.as_path())
    );
    Ok(Some(temp))
}

fn configure(repo: &Repository) -> Result<()> {
    let mut config = repo.config()?.open_level(git2::ConfigLevel::Local)?;
    config.set_str("user.name", "Fixture")?;
    config.set_str("user.email", "test@example.com")?;
    config.set_str("core.hooksPath", "/dev/null")?;
    config.set_bool("commit.gpgsign", false)?;
    Ok(())
}

#[test]
fn local_actions_target_literal_paths_and_protect_dirty_trees() -> Result<()> {
    let Some(temp) = cli_fixture()? else {
        return Ok(());
    };
    let root = temp.path();
    let repo = Repository::init(root)?;
    configure(&repo)?;
    let path = "literal*.py";
    fs::write(root.join(path), "reviewed\n")?;
    fs::write(root.join("literal2.py"), "other\n")?;
    let initial = inspect(root)?;
    let original = initial.branch.clone().unwrap();
    let file = initial
        .changes
        .iter()
        .find(|f| f.path == path)
        .unwrap()
        .clone();
    let diff = preview(root, &Selection::File(file.clone()))?;
    assert!(
        diff.contains("+reviewed") && !diff.contains("+other"),
        "{diff}"
    );
    apply(root, &initial, &Action::Toggle(file.clone()))?;
    let staged = inspect(root)?;
    assert_eq!(repo.index()?.len(), 1);
    fs::write(root.join(path), "replacement\n")?;
    let mut index = repo.index()?;
    index.add_path(Path::new(path))?;
    index.write()?;
    let err = apply(root, &staged, &Action::Commit("Unexpected".into())).unwrap_err();
    assert!(err.to_string().contains("Repository changed"));
    fs::write(root.join(path), "reviewed\n")?;
    index.add_path(Path::new(path))?;
    index.write()?;
    let staged_file = staged.changes.iter().find(|f| f.staged).unwrap();
    assert!(preview(root, &Selection::File(staged_file.clone()))?.contains("+reviewed"));
    apply(root, &staged, &Action::Toggle(staged_file.clone()))?;
    assert!(!inspect(root)?.changes.iter().any(|change| change.staged));
    apply(root, &inspect(root)?, &Action::Toggle(file))?;
    apply(root, &inspect(root)?, &Action::Commit("Initial".into()))?;
    let state = inspect(root)?;
    assert_eq!(state.history[0].1, "Initial");
    assert_eq!(state.changes.len(), 1);
    let create = Action::Create("feature/example".into());
    assert!(apply(root, &state, &create).is_err());
    fs::remove_file(root.join("literal2.py"))?;
    assert!(apply(root, &state, &create).is_err());
    apply(root, &inspect(root)?, &create)?;
    assert_eq!(inspect(root)?.branch.as_deref(), Some("feature/example"));
    fs::remove_file(root.join(path))?;
    let deleted = inspect(root)?;
    apply(root, &deleted, &Action::Toggle(deleted.changes[0].clone()))?;
    apply(root, &inspect(root)?, &Action::Commit("Remove file".into()))?;
    apply(root, &inspect(root)?, &Action::Switch(original))?;
    assert_eq!(fs::read_to_string(root.join(path))?, "reviewed\n");
    Ok(())
}

#[test]
fn push_then_fast_forward_from_configured_file_upstream() -> Result<()> {
    let Some(temp) = cli_fixture()? else {
        return Ok(());
    };
    let root = temp.path().join("work");
    let repo = Repository::init(&root)?;
    let upstream = Repository::init_bare(temp.path().join("upstream.git"))?;
    configure(&repo)?;
    configure(&upstream)?;
    repo.set_head("refs/heads/local")?;
    repo.remote("fixture", &format!("file://{}", upstream.path().display()))?;
    let mut config = repo.config()?.open_level(git2::ConfigLevel::Local)?;
    let target = "refs/heads/published";
    config.set_str("branch.local.remote", "fixture")?;
    config.set_str("branch.local.merge", target)?;

    fs::write(root.join("example.py"), "first\n")?;
    let mut index = repo.index()?;
    index.add_path(Path::new("example.py"))?;
    index.write()?;
    let author = git2::Signature::now("Fixture", "test@example.com")?;
    let tree = repo.find_tree(index.write_tree()?)?;
    let first = repo.commit(Some("HEAD"), &author, &author, "First", &tree, &[])?;
    apply(&root, &inspect(&root)?, &Action::Push)?;
    assert_eq!(upstream.refname_to_id(target)?, first);
    assert!(upstream.find_reference("refs/heads/local").is_err());

    let parent = upstream.find_commit(first)?;
    let mut builder = upstream.treebuilder(Some(&parent.tree()?))?;
    builder.insert("example.py", upstream.blob(b"second\n")?, 0o100644)?;
    let updated = upstream.find_tree(builder.write()?)?;
    let second = upstream.commit(
        Some(target),
        &author,
        &author,
        "Second",
        &updated,
        &[&parent],
    )?;
    apply(&root, &inspect(&root)?, &Action::Pull)?;
    let after = inspect(&root)?;
    assert_eq!(after.head, Some(second));
    assert_eq!(after.branch.as_deref(), Some("local"));
    assert!(after.changes.is_empty());
    assert_eq!(fs::read_to_string(root.join("example.py"))?, "second\n");
    Ok(())
}

#[test]
fn only_explicit_merge_commit_can_finish_a_resolved_merge() -> Result<()> {
    let Some(temp) = cli_fixture()? else {
        return Ok(());
    };
    let root = temp.path();
    common::conflict(root, false)?;
    let repo = Repository::open(root)?;
    configure(&repo)?;
    let commit = Action::CommitMerge("Merge topic".into());
    let unresolved = inspect(root)?;
    assert!(unresolved.conflicts);
    assert!(apply(root, &unresolved, &commit).is_err());

    // Keep our version, so the merge must be committable even with no staged diff.
    let path = Path::new("sample.py");
    let ours = repo.head()?.peel_to_tree()?.get_path(path)?.id();
    fs::write(root.join(path), repo.find_blob(ours)?.content())?;
    let mut index = repo.index()?;
    index.add_path(path)?;
    index.write()?;
    let resolved = inspect(root)?;
    assert!(resolved.can_finish_merge());
    assert!(resolved.changes.is_empty());
    for action in [
        Action::CommitMerge("  ".into()),
        Action::Commit("ordinary".into()),
        Action::Create("other".into()),
        Action::Toggle(unresolved.changes[0].clone()),
        Action::Pull,
        Action::Push,
    ] {
        assert!(apply(root, &resolved, &action).is_err());
    }
    apply(root, &resolved, &commit)?;
    let finished = inspect(root)?;
    assert!(finished.operation.is_none());
    let merged = repo.find_commit(finished.head.unwrap())?;
    assert_eq!(merged.parent_count(), 2);
    assert_eq!(merged.message()?.trim(), "Merge topic");
    assert!(apply(root, &finished, &commit).is_err());
    Ok(())
}
