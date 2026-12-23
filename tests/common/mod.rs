use git2::{Repository, Signature};
use std::{fs, path::Path};

/// Produce real three-stage entries and conflict markers without shelling out to Git.
pub fn conflict(root: &Path, rebase: bool) -> anyhow::Result<()> {
    let sample = |value| format!("# café\nvalue = {value}\nprint(value)\n");
    conflict_with(root, rebase, &sample(0), &sample(1), &sample(2))
}

pub fn conflict_with(
    root: &Path,
    rebase: bool,
    base: &str,
    current: &str,
    incoming: &str,
) -> anyhow::Result<()> {
    conflict_file(root, "sample.py", rebase, base, current, incoming)
}

pub fn conflict_file(
    root: &Path,
    path: &str,
    rebase: bool,
    base: &str,
    current: &str,
    incoming: &str,
) -> anyhow::Result<()> {
    let repo = Repository::init(root)?;
    let author = Signature::now("Merge test", "test@example.com")?;
    let commit = |message: &str, text: &str, parents: &[&git2::Commit], update| {
        let mut builder = repo.treebuilder(None)?;
        builder.insert(path, repo.blob(text.as_bytes())?, 0o100644)?;
        let tree = repo.find_tree(builder.write()?)?;
        if update {
            fs::write(root.join(path), text).unwrap();
            let mut index = repo.index()?;
            index.add_path(Path::new(path))?;
            index.write()?;
        }
        repo.commit(
            update.then_some("HEAD"),
            &author,
            &author,
            message,
            &tree,
            parents,
        )
    };
    let base = repo.find_commit(commit("Base", base, &[], true)?)?;
    commit("Local change", current, &[&base], true)?;
    let other = commit("Other change", incoming, &[&base], false)?;
    let other = repo.find_annotated_commit(other)?;
    if rebase {
        let mut rebase = repo.rebase(None, Some(&other), None, None)?;
        rebase.next().expect("expected one replayed commit")?;
    } else {
        repo.merge(&[&other], None, None)?;
    }
    Ok(())
}
