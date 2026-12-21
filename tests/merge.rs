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
        snapshot.resolve(&[Choice::Incoming, Choice::Both])?,
        "# before ☀\r\na = 2\r\n# keep this\r\nb = 3\r\nc = 4\r\n# end"
    );
    assert!(snapshot.resolve(&[Choice::Both]).is_err());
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
