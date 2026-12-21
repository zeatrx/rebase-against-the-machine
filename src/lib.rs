use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub mod merge;

pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

pub fn read_text(path: &Path) -> io::Result<String> {
    let meta = path.metadata()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(io::Error::other("Open a regular text file up to 4 MiB."));
    }
    let text = fs::read_to_string(path)?;
    if text.contains('\0') {
        return Err(io::Error::other("Cannot edit binary files."));
    }
    Ok(text)
}

pub fn save(path: &Path, original: &str, updated: &str) -> io::Result<()> {
    if updated == original {
        return Ok(());
    }
    if path.symlink_metadata()?.is_symlink() || read_text(path)? != original {
        return Err(io::Error::other(format!(
            "{} changed on disk. Copy your edits before reopening the file.",
            path.display()
        )));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(updated.as_bytes())?;
    tmp.as_file()
        .set_permissions(path.metadata()?.permissions())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

pub fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut items = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if matches!(
            entry.file_name().to_str(),
            Some(
                ".git"
                    | "__pycache__"
                    | "target"
                    | "node_modules"
                    | ".venv"
                    | ".idea"
                    | ".pytest_cache"
            )
        ) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_file() || kind.is_dir() {
            items.push((kind.is_file(), entry.path()));
        }
    }
    items.sort();
    Ok(items.into_iter().map(|(_, path)| path).collect())
}

pub fn python(root: &Path) -> PathBuf {
    let venv = root.join(".venv/bin/python");
    if venv.is_file() {
        venv
    } else {
        "python3".into()
    }
}

pub fn create(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    use std::path::Component;
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(io::Error::other(
            "Enter a relative path inside the project.",
        ));
    }
    let mut parent = root.to_owned();
    for part in relative.parent().unwrap().components() {
        parent.push(part);
        if parent.is_symlink() {
            return Err(io::Error::other("Choose a directory, not a symbolic link."));
        }
        if !parent.exists() {
            fs::create_dir(&parent)?;
        }
    }
    let path = root.join(relative);
    fs::File::create_new(&path)?;
    Ok(path)
}

pub fn search(root: PathBuf, query: &str) -> Vec<(PathBuf, usize, String)> {
    let mut found = Vec::new();
    let mut dirs = vec![root];
    while let Some(dir) = dirs.pop() {
        let Ok(items) = entries(&dir) else { continue };
        for path in items {
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let Ok(text) = read_text(&path) else { continue };
            let by_name = path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_lowercase()
                .contains(query);
            for (line, s) in text.split('\n').enumerate() {
                if by_name || s.to_lowercase().contains(query) {
                    found.push((path.clone(), line, s.trim().chars().take(100).collect()));
                    if found.len() == 100 {
                        return found;
                    }
                    if by_name {
                        break;
                    }
                }
            }
        }
    }
    found
}
