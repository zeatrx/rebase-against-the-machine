use anyhow::{Context, Result, bail, ensure};
use git2::{
    Branch, BranchType, Delta, DiffFormat, DiffOptions, Oid, RepositoryState, StatusOptions,
};
use rebase_against_the_machine::merge;
use std::{path::Path, process::Command};

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub staged: bool,
    pub kind: Delta,
    // Include the index version when checking for changes since review.
    index: Oid,
    mode: git2::FileMode,
}

impl Change {
    pub fn label(&self) -> &'static str {
        match self.kind {
            Delta::Added => "Added",
            Delta::Untracked => "New",
            Delta::Deleted => "Deleted",
            Delta::Conflicted => "Conflict",
            Delta::Typechange => "Type",
            Delta::Unreadable => "Unreadable",
            _ => "Modified",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Selection {
    File(Change),
    Commit(Oid),
}

#[derive(Clone, PartialEq)]
pub struct Tracking {
    pub remote: String,
    pub branch: String,
}

#[derive(Default, PartialEq)]
pub struct Snapshot {
    pub head: Option<Oid>,
    pub branch: Option<String>,
    pub branches: Vec<String>,
    pub tracking: Option<Tracking>,
    pub operation: Option<RepositoryState>,
    pub conflicts: bool,
    pub changes: Vec<Change>,
    pub history: Vec<(Oid, String, String)>,
}

impl Snapshot {
    pub fn can_finish_merge(&self) -> bool {
        self.operation == Some(RepositoryState::Merge) && !self.conflicts
    }
}

fn head(repo: &git2::Repository) -> Result<Option<git2::Reference<'_>>> {
    match repo.head() {
        Ok(reference) => Ok(Some(reference)),
        Err(e) if e.code() == git2::ErrorCode::UnbornBranch => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn inspect(root: &Path) -> Result<Snapshot> {
    let repo = merge::open(root)?;
    let mut state = Snapshot::default();
    let reference = repo.find_reference("HEAD")?;
    if let Some(name) = reference.symbolic_target()? {
        state.branch = name.strip_prefix("refs/heads/").map(str::to_owned);
        state.tracking = (|| {
            let remote = repo.branch_upstream_remote(name).ok()?;
            let remote = remote.as_str().ok()?;
            repo.find_remote(remote).ok()?;
            let merge = repo.branch_upstream_merge(name).ok()?;
            let branch = merge.as_str().ok()?.strip_prefix("refs/heads/")?;
            Some(Tracking {
                remote: remote.into(),
                branch: branch.into(),
            })
        })();
    }
    for branch in repo.branches(Some(BranchType::Local))? {
        state.branches.push(branch?.0.name()?.to_owned());
    }
    state.branches.sort();
    let operation = repo.state();
    if operation != RepositoryState::Clean {
        state.operation = Some(operation);
    }
    state.conflicts = repo.index()?.has_conflicts();
    if head(&repo)?.is_some() {
        let mut walk = repo.revwalk()?;
        walk.push_head()?;
        for id in walk.take(30) {
            let id = id?;
            state.head.get_or_insert(id);
            let commit = repo.find_commit(id)?;
            let subject = commit.summary().ok().flatten().unwrap_or("(no subject)");
            let author = String::from_utf8_lossy(commit.author().name_bytes()).into_owned();
            state.history.push((id, subject.replace('\0', "�"), author));
        }
    }
    // Keep rename halves independent: a literal path always targets one entry.
    let mut opts = StatusOptions::new();
    opts.update_index(false)
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_unreadable(true)
        .renames_head_to_index(false)
        .renames_index_to_workdir(false);
    for entry in repo.statuses(Some(&mut opts))?.iter() {
        let path = entry.path()?;
        for (staged, delta) in [
            (false, entry.index_to_workdir()),
            (true, entry.head_to_index()),
        ] {
            let Some(delta) = delta else { continue };
            if entry.status().is_conflicted() && staged && entry.index_to_workdir().is_some() {
                continue;
            }
            let index = if staged {
                delta.new_file()
            } else {
                delta.old_file()
            };
            state.changes.push(Change {
                path: path.into(),
                staged,
                kind: if entry.status().is_conflicted() {
                    Delta::Conflicted
                } else {
                    delta.status()
                },
                index: index.id(),
                mode: index.mode(),
            });
        }
    }
    Ok(state)
}

pub fn preview(root: &Path, selection: &Selection) -> Result<String> {
    let repo = merge::open(root)?;
    let mut opts = DiffOptions::new();
    opts.update_index(false).max_size(2 * 1024 * 1024);
    let mut text = String::new();
    let diff = match selection {
        Selection::File(file) => {
            if file.kind == Delta::Conflicted {
                return Ok(
                    "Unmerged file. Close this window and press Alt+9 to resolve it.".into(),
                );
            }
            opts.disable_pathspec_match(true).pathspec(&file.path)?;
            if file.staged {
                let tree = head(&repo)?.map(|h| h.peel_to_tree()).transpose()?;
                repo.diff_tree_to_index(tree.as_ref(), None, Some(&mut opts))?
            } else {
                opts.include_untracked(true)
                    .recurse_untracked_dirs(true)
                    .show_untracked_content(true);
                repo.diff_index_to_workdir(None, Some(&mut opts))?
            }
        }
        Selection::Commit(id) => {
            let commit = repo.find_commit(*id)?;
            let parent = if commit.parent_count() > 0 {
                Some(commit.parent(0)?.tree()?)
            } else {
                None
            };
            text = format!(
                "{id}\n{}\n\n{}\n\n",
                commit.author(),
                commit.message()?.trim()
            );
            repo.diff_tree_to_tree(parent.as_ref(), Some(&commit.tree()?), Some(&mut opts))?
        }
    };
    let mut truncated = false;
    let mut lines = 0;
    let result = diff.print(DiffFormat::Patch, |_, _, line| {
        lines += 1;
        if lines > 5000 || text.len() + line.content().len() > 256 * 1024 {
            truncated = true;
            return false;
        }
        if matches!(line.origin(), ' ' | '+' | '-') {
            text.push(line.origin());
        }
        text.push_str(&String::from_utf8_lossy(line.content()));
        true
    });
    if truncated {
        text.push_str("\n… Diff preview truncated");
    } else {
        result?;
    }
    if text.is_empty() {
        text.push_str("No text changes to display.");
    }
    Ok(text.replace('\0', "�"))
}

pub enum Action {
    Refresh,
    Toggle(Change),
    Commit(String),
    CommitMerge(String),
    Switch(String),
    Create(String),
    Pull,
    Push,
}

impl Action {
    pub fn updates_tree(&self) -> bool {
        matches!(self, Self::Switch(_) | Self::Create(_) | Self::Pull)
    }
}

pub fn apply(root: &Path, previous: &Snapshot, action: &Action) -> Result<&'static str> {
    if matches!(action, Action::Refresh) {
        return Ok("");
    }
    let state = inspect(root)?;
    ensure!(
        &state == previous,
        "Repository changed. Review the refreshed changes and try again."
    );
    ensure!(!state.conflicts, "Resolve conflicts first (Alt+9).");
    if matches!(action, Action::CommitMerge(_)) {
        ensure!(state.can_finish_merge(), "No resolved merge to commit.");
    } else if let Some(op) = state.operation {
        bail!("{op:?} in progress. Finish it first.");
    }
    if action.updates_tree() {
        ensure!(
            state.changes.is_empty(),
            "Commit or set aside your changes first."
        );
    }
    let mut git = Command::new("git");
    git.current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("--literal-pathspecs");
    #[cfg(test)]
    git.env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_COUNT", "0")
        .env_remove("GIT_CONFIG_PARAMETERS");
    let success = match action {
        Action::Refresh => unreachable!(),
        Action::Toggle(file) => {
            ensure!(
                state.changes.contains(file) && !file.path.ends_with('/'),
                "Select a changed file."
            );
            if file.staged {
                git.args(["reset", "-q", "--", &file.path]);
                "Unstaged"
            } else {
                git.args(["add", "--", &file.path]);
                "Staged"
            }
        }
        Action::Commit(message) | Action::CommitMerge(message) => {
            ensure!(!message.trim().is_empty(), "Enter a commit message.");
            git.args(["commit", "-m", message.trim()]);
            if matches!(action, Action::CommitMerge(_)) {
                // Choosing our version for every conflict can leave an empty diff.
                "Committed merge"
            } else {
                ensure!(
                    state.changes.iter().any(|c| c.staged),
                    "Stage changes first."
                );
                ensure!(state.branch.is_some(), "Create a branch before committing.");
                "Committed staged changes"
            }
        }
        Action::Switch(name) | Action::Create(name) => {
            ensure!(state.head.is_some(), "Make an initial commit first.");
            ensure!(
                !name.starts_with('-') && name != "@" && Branch::name_is_valid(name)?,
                "Invalid branch name."
            );
            git.args([
                "switch",
                "--no-guess",
                "--no-overwrite-ignore",
                "--no-recurse-submodules",
            ]);
            if matches!(action, Action::Create(_)) {
                git.arg("-c");
            } else {
                ensure!(state.branches.contains(name), "Select a local branch.");
            }
            git.arg(name);
            "Switched branch"
        }
        Action::Pull | Action::Push => {
            let target = state.tracking.context("Set an upstream branch first.")?;
            let remote = &target.remote;
            let reference = format!("refs/heads/{}", target.branch);
            ensure!(
                Branch::name_is_valid(&target.branch)?,
                "Invalid upstream branch."
            );
            if matches!(action, Action::Pull) {
                git.args([
                    "pull",
                    "--ff-only",
                    "--no-rebase",
                    "--no-autostash",
                    "--no-recurse-submodules",
                    "--no-squash",
                    "--",
                    remote,
                    &reference,
                ]);
                "Pulled (fast-forward only)"
            } else {
                git.args([
                    "push",
                    "--no-follow-tags",
                    "--recurse-submodules=no",
                    "--",
                    remote,
                    &format!("HEAD:{reference}"),
                ]);
                "Pushed to upstream"
            }
        }
    };
    let output = git.output().context("Could not run Git")?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        let detail = String::from_utf8_lossy(&output.stdout);
        bail!("Git failed: {} {}", error.trim(), detail.trim());
    }
    Ok(success)
}
