use rebase_against_the_machine::{create, read_text, save, search};
use std::{fs, path::Path};

#[test]
fn external_edits_are_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let file = create(dir.path(), Path::new("pkg/tool.py")).unwrap();
    save(&file, "", "pass\n").unwrap();
    fs::write(&file, "print('external')\n").unwrap();
    assert!(save(&file, "pass\n", "print('editor')\n").is_err());
    assert_eq!(read_text(&file).unwrap(), "print('external')\n");
    assert!(create(dir.path(), Path::new("pkg/tool.py")).is_err());
}

#[test]
fn binary_and_out_of_project_files_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("blob");
    fs::write(&file, b"one\0two").unwrap();
    assert!(read_text(&file).is_err());
    assert!(create(dir.path(), Path::new("../outside.py")).is_err());
    assert!(create(dir.path(), &dir.path().join("absolute.py")).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path(), dir.path().join("link")).unwrap();
        assert!(create(dir.path(), Path::new("link/other.py")).is_err());
    }
}

#[test]
fn search_finds_nested_matches_but_skips_virtualenvs() {
    let dir = tempfile::tempdir().unwrap();
    for path in ["src/tool.py", ".venv/tool.py"] {
        let file = create(dir.path(), Path::new(path)).unwrap();
        fs::write(file, "# test\nprint('Hello')\n").unwrap();
    }
    let results = search(dir.path().to_owned(), "hello");
    assert_eq!(
        results,
        [(dir.path().join("src/tool.py"), 1, "print('Hello')".into())]
    );
}
