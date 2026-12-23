//! Shared, repository-scoped conflict operations for the editor and MCP.
use anyhow::{Context, Result, bail, ensure};
use git2::{IndexEntry, Repository, RepositoryState};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Component, Path},
    process::{Command, Stdio},
};

mod combine;
mod syntax;
pub use combine::infer_bases;

const LIMIT: usize = 512 * 1024;

pub fn open(root: &Path) -> Result<Repository> {
    let repo = Repository::open(root).context("Open the root of a Git working tree")?;
    let workdir = repo
        .workdir()
        .context("Bare repositories have no working tree")?;
    ensure!(
        workdir.canonicalize()? == root,
        "Expected the repository root"
    );
    Ok(repo)
}

#[derive(Serialize)]
pub struct Status {
    pub operation: &'static str,
    pub current_label: String,
    pub incoming_label: String,
    pub conflicts: Vec<String>,
}

fn labels(repo: &Repository) -> (&'static str, String, String) {
    use RepositoryState::*;
    let (operation, reference, incoming) = match repo.state() {
        Rebase | RebaseInteractive | RebaseMerge | ApplyMailboxOrRebase => {
            ("rebase", "REBASE_HEAD", "Replayed commit")
        }
        Merge => ("merge", "MERGE_HEAD", "Merged commit"),
        CherryPick | CherryPickSequence => ("cherry-pick", "CHERRY_PICK_HEAD", "Picked commit"),
        Revert | RevertSequence => ("revert", "REVERT_HEAD", "Reverting"),
        _ => ("none", "", "Incoming"),
    };
    let describe = |reference: &str| {
        repo.revparse_single(reference)
            .ok()
            .and_then(|obj| {
                let commit = obj.as_commit()?;
                Some(format!(
                    "{} {}",
                    &commit.id().to_string()[..8],
                    commit.summary().ok().flatten().unwrap_or("")
                ))
            })
            .unwrap_or_default()
    };
    let current = if operation == "rebase" {
        "Rebased so far".to_owned()
    } else {
        repo.head()
            .ok()
            .and_then(|h| h.shorthand().ok().map(str::to_owned))
            .unwrap_or_else(|| "HEAD".into())
    };
    let other = if reference.is_empty() {
        incoming.into()
    } else {
        format!("{incoming}: {}", describe(reference))
    };
    (operation, format!("{current}: {}", describe("HEAD")), other)
}

pub fn status(root: &Path) -> Result<Status> {
    let repo = open(root)?;
    let (operation, current_label, incoming_label) = labels(&repo);
    let mut conflicts = Vec::new();
    for item in repo.index()?.conflicts()? {
        let entry = item?;
        for side in [entry.ancestor, entry.our, entry.their]
            .into_iter()
            .flatten()
        {
            conflicts.push(String::from_utf8(side.path).context("Non-UTF-8 Git path")?);
        }
    }
    conflicts.sort();
    conflicts.dedup();
    Ok(Status {
        operation,
        current_label,
        incoming_label,
        conflicts,
    })
}

#[derive(Serialize)]
pub struct Conflict {
    pub path: String,
    pub version: String,
    pub current_label: String,
    pub incoming_label: String,
    pub base: Option<String>,
    pub current: Option<String>,
    pub incoming: Option<String>,
    pub working: String,
    pub blocks: Vec<Block>,
}

fn read_stage(
    repo: &Repository,
    entry: Option<IndexEntry>,
    version: &mut blake3::Hasher,
) -> Result<Option<String>> {
    let Some(entry) = entry else {
        version.update(b"missing");
        return Ok(None);
    };
    ensure!(
        matches!(entry.mode, 0o100644 | 0o100755),
        "Only regular files are supported"
    );
    let blob = repo.find_blob(entry.id)?;
    ensure!(
        blob.size() <= LIMIT && !blob.content().contains(&0),
        "Expected text up to 512 KiB per side"
    );
    version
        .update(entry.id.as_bytes())
        .update(&entry.mode.to_le_bytes());
    Ok(Some(std::str::from_utf8(blob.content())?.to_owned()))
}

pub fn inspect(root: &Path, path: &str) -> Result<Conflict> {
    let repo = open(root)?;
    let relative = Path::new(path);
    ensure!(
        !path.is_empty()
            && !path.contains('\0')
            && relative
                .components()
                .all(|c| { matches!(c, Component::Normal(part) if part != ".git") }),
        "Expected a repository-relative conflict path"
    );
    let stages = repo
        .index()?
        .conflict_get(relative)
        .context("Path is not an unmerged file")?;
    for stage in [&stages.ancestor, &stages.our, &stages.their]
        .into_iter()
        .flatten()
    {
        ensure!(
            stage.path == path.as_bytes(),
            "Use the exact path from merge_status"
        );
    }
    let file = root.join(path);
    ensure!(
        file.canonicalize()? == file && !file.is_symlink(),
        "Symbolic links are not supported"
    );
    let working = crate::read_text(&file)?;
    ensure!(working.len() <= LIMIT, "Working file exceeds 512 KiB");
    let (operation, current_label, incoming_label) = labels(&repo);
    let mut version = blake3::Hasher::new();
    version.update(&serde_json::to_vec(&(
        path,
        operation,
        &current_label,
        &incoming_label,
    ))?);
    let base = read_stage(&repo, stages.ancestor, &mut version)?;
    let current = read_stage(&repo, stages.our, &mut version)?;
    let incoming = read_stage(&repo, stages.their, &mut version)?;
    version.update(working.as_bytes());
    let mut blocks = blocks(&working)?;
    if let (Some(base), Some(current), Some(incoming)) = (&base, &current, &incoming) {
        infer_bases(&mut blocks, base, current, incoming);
    }
    Ok(Conflict {
        path: path.into(),
        version: version.finalize().to_hex().to_string(),
        current_label,
        incoming_label,
        base,
        current,
        incoming,
        blocks,
        working,
    })
}

#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Current,
    Incoming,
    Both,
    AppendBoth,
}

#[derive(Serialize)]
pub struct Block {
    pub first_line: usize,
    pub last_line: usize,
    pub current: String,
    pub incoming: String,
    #[serde(skip)]
    base: Option<String>,
    #[serde(skip)]
    markers: Markers,
    #[serde(skip)]
    start: usize,
    #[serde(skip)]
    end: usize,
}

struct Markers {
    start: String,
    ancestor: Option<String>,
    separator: String,
    end: String,
}

impl Block {
    pub fn replacement(&self, choice: Choice) -> String {
        match choice {
            Choice::Current => self.current.clone(),
            Choice::Incoming => self.incoming.clone(),
            Choice::Both => self.combine(),
            Choice::AppendBoth => format!("{}{}", self.current, self.incoming),
        }
    }
}

fn marker(line: &str) -> Option<(u8, usize)> {
    let ch = *line.as_bytes().first()?;
    if !matches!(ch, b'<' | b'|' | b'=' | b'>') {
        return None;
    }
    let len = line.bytes().take_while(|&b| b == ch).count();
    let rest = &line[len..];
    (len >= 7 && (rest.trim().is_empty() || (ch != b'=' && rest.starts_with(' '))))
        .then_some((ch, len))
}

// Keep byte offsets for lossless replacement and line numbers for GTK and agents.
pub fn blocks(text: &str) -> Result<Vec<Block>> {
    let mut result = Vec::new();
    let mut lines = text.split_inclusive('\n').enumerate();
    let mut offset = 0;
    while let Some((line_no, line)) = lines.next() {
        let start = offset;
        offset += line.len();
        let Some((b'<', width)) = marker(line) else {
            continue;
        };
        let left = offset;
        let mut ancestor = None;
        let mut separator = None;
        loop {
            let (last, line) = lines.next().context("Incomplete conflict markers")?;
            let pos = offset;
            offset += line.len();
            let Some((kind, size)) = marker(line) else {
                continue;
            };
            ensure!(width == size, "Mismatched conflict marker widths");
            match kind {
                b'|' if ancestor.is_none() && separator.is_none() => ancestor = Some((pos, offset)),
                b'=' if separator.is_none() => separator = Some((pos, offset)),
                b'>' => {
                    let (middle, right) = separator.context("Missing conflict separator")?;
                    result.push(Block {
                        first_line: line_no + 1,
                        last_line: last + 1,
                        current: text[left..ancestor.map_or(middle, |(pos, _)| pos)].into(),
                        incoming: text[right..pos].into(),
                        base: ancestor.map(|(_, after)| text[after..middle].into()),
                        markers: Markers {
                            start: text[start..left].into(),
                            ancestor: ancestor.map(|(a, b)| text[a..b].into()),
                            separator: text[middle..right].into(),
                            end: line.into(),
                        },
                        start,
                        end: offset,
                    });
                    break;
                }
                _ => bail!("Nested or malformed conflict at line {}", last + 1),
            }
        }
    }
    Ok(result)
}

// GTK edits the live buffer; MCP assembles a preview from the same edits.
pub fn edits<'a>(
    path: &Path,
    text: &str,
    blocks: &'a [Block],
    choose: impl Fn(usize) -> Option<Choice>,
) -> Vec<(&'a Block, String)> {
    let views = std::cell::OnceCell::new();
    blocks
        .iter()
        .enumerate()
        .filter_map(|(i, block)| {
            let choice = choose(i)?;
            let replacement = match choice {
                Choice::Both if block.base.is_some() && block.current != block.incoming => views
                    .get_or_init(|| syntax::Views::new(path, text, blocks))
                    .as_ref()
                    .and_then(|views| views.combine(i, block))
                    .unwrap_or_else(|| block.combine()),
                _ => block.replacement(choice),
            };
            (text[block.start..block.end] != replacement).then_some((block, replacement))
        })
        .collect()
}

impl Conflict {
    pub fn resolve(&self, choices: &[Choice]) -> Result<String> {
        ensure!(
            !choices.is_empty() && choices.len() == self.blocks.len(),
            "Supply one choice per block, or the complete resolved text"
        );
        let mut result = String::new();
        let mut offset = 0;
        for (block, replacement) in edits(Path::new(&self.path), &self.working, &self.blocks, |i| {
            Some(choices[i])
        }) {
            result.push_str(&self.working[offset..block.start]);
            result.push_str(&replacement);
            offset = block.end;
        }
        result.push_str(&self.working[offset..]);
        Ok(result)
    }
}

pub fn first_marker_line(text: &str) -> Option<usize> {
    text.lines()
        .position(|line| marker(line).is_some())
        .map(|n| n + 1)
}

pub fn validate(path: &str, text: &str) -> Result<()> {
    ensure!(
        text.len() <= LIMIT && !text.contains('\0'),
        "Expected text up to 512 KiB"
    );
    if let Some(line) = first_marker_line(text) {
        bail!("Unresolved conflict marker at line {line}");
    }
    syntax::check_yaml_keys(Path::new(path), text)?;
    if path.ends_with(".py") || path.ends_with(".pyi") {
        let mut child = Command::new("python3")
            .args([
                "-I",
                "-S",
                "-c",
                "import sys; compile(sys.stdin.buffer.read(), '<resolution>', 'exec')",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("Python syntax checking requires python3")?;
        let written = child.stdin.take().unwrap().write_all(text.as_bytes());
        let result = child.wait_with_output()?;
        ensure!(
            result.status.success(),
            "Python check failed: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        );
        written?;
    }
    Ok(())
}

pub fn apply(root: &Path, path: &str, version: &str, text: &str, stage: bool) -> Result<()> {
    validate(path, text)?;
    let snapshot = inspect(root, path)?;
    ensure!(
        snapshot.version == version,
        "Conflict changed; inspect it again"
    );
    let file = root.join(path);
    crate::save(&file, &snapshot.working, text)?;
    if stage {
        let stage_file = || -> Result<()> {
            let repo = open(root)?;
            let mut index = repo.index()?;
            ensure!(
                file.canonicalize()? == file && crate::read_text(&file)? == text,
                "File changed before staging"
            );
            index.conflict_get(Path::new(path))?;
            index.add_path(Path::new(path))?;
            index.write()?;
            Ok(())
        };
        stage_file().context("Resolution saved, but staging failed")?;
    }
    Ok(())
}
