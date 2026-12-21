use git2::{Repository, Signature};
use std::{fs, path::Path};

/// Produce real three-stage entries and conflict markers without shelling out to Git.
pub fn conflict(root: &Path, rebase: bool) -> anyhow::Result<()> {
    let repo = Repository::init(root)?;
    let author = Signature::now("Merge test", "test@example.com")?;
    let commit = |message: &str, value: &str, parents: &[&git2::Commit], update| {
        let text = format!("# café\nvalue = {value}\nprint(value)\n");
        let mut builder = repo.treebuilder(None)?;
        builder.insert("sample.py", repo.blob(text.as_bytes())?, 0o100644)?;
        let tree = repo.find_tree(builder.write()?)?;
        if update {
            fs::write(root.join("sample.py"), text).unwrap();
            let mut index = repo.index()?;
            index.add_path(Path::new("sample.py"))?;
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
    let base = repo.find_commit(commit("Base", "0", &[], true)?)?;
    commit("Local change", "1", &[&base], true)?;
    let other = commit("Other change", "2", &[&base], false)?;
    let other = repo.find_annotated_commit(other)?;
    if rebase {
        let mut rebase = repo.rebase(None, Some(&other), None, None)?;
        rebase.next().expect("expected one replayed commit")?;
    } else {
        repo.merge(&[&other], None, None)?;
    }
    Ok(())
}
