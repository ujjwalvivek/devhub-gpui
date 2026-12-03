//! Per-repository state recorded at scan time (branch, changed files, ahead and
//! behind, stashes, an operation in progress, last commit) and remote identity
//! used to keep only the user's own repositories.
//!
//! Local repositories are read with git processes and parsed here; SSH
//! repositories are read inside the scan script by [`REMOTE_REPO_STATE_FUNCTION`]
//! and arrive as tab-separated fields. A test runs that shell function on a
//! real repository and checks it agrees with the local parser.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{CancellationToken, Project};

/// What git says about a repository when it was last scanned.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitState {
    /// Current branch; `None` when HEAD is detached or unborn.
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub detached: bool,
    /// Short id of HEAD; `None` before the first commit.
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub upstream: Option<String>,
    #[serde(default)]
    pub ahead: u32,
    #[serde(default)]
    pub behind: u32,
    /// Distinct paths with any change, untracked files included.
    #[serde(default)]
    pub changed: u32,
    #[serde(default)]
    pub staged: u32,
    #[serde(default)]
    pub unstaged: u32,
    #[serde(default)]
    pub untracked: u32,
    #[serde(default)]
    pub conflicted: u32,
    #[serde(default)]
    pub stashes: u32,
    /// merge, rebase, cherry-pick, revert or bisect.
    #[serde(default)]
    pub operation: Option<String>,
    /// Committer time of HEAD, unix seconds.
    #[serde(default)]
    pub last_commit: Option<u64>,
    /// Set when git could not report on the repository.
    #[serde(default)]
    pub error: Option<String>,
    /// Full commit id of HEAD.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_oid: Option<String>,
    /// Full commit id of the upstream branch as of the last fetch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_oid: Option<String>,
    /// When the repository last fetched (FETCH_HEAD's time), unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<u64>,
    /// How this copy compares with the main copy of its repository, set by
    /// the scan for copies that are not the main one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vs_main: Option<CopyComparison>,
}

/// One copy measured against the main copy of the same repository, the way
/// GitHub compares branches: commits this copy has that the main copy lacks
/// (ahead) and the other way round (behind).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyComparison {
    /// The main copy's id (as `list_projects` gives it).
    pub main_id: String,
    /// `None` when neither repository holds the other's commit, so git cannot
    /// count; the copies then differ by an unknown amount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
}

impl CopyComparison {
    /// GitHub's wording: `1 commit ahead of, 3 commits behind main`,
    /// `3 commits behind main`, `same commit as main`.
    pub fn describe(&self, main_label: &str) -> String {
        match (self.ahead, self.behind) {
            (Some(0), Some(0)) => format!("same commit as {main_label}"),
            (Some(ahead), Some(0)) => {
                format!("{ahead} {} ahead of {main_label}", plural(ahead, "commit"))
            }
            (Some(0), Some(behind)) => {
                format!("{behind} {} behind {main_label}", plural(behind, "commit"))
            }
            (Some(ahead), Some(behind)) => format!(
                "{ahead} {} ahead of, {behind} {} behind {main_label}",
                plural(ahead, "commit"),
                plural(behind, "commit")
            ),
            _ => format!(
                "differs from {main_label} (git cannot count: neither has the other's commit)"
            ),
        }
    }
}

fn plural(count: u32, word: &str) -> String {
    if count == 1 {
        word.to_string()
    } else {
        format!("{word}s")
    }
}

/// `5 minutes ago`, `3 hours ago`, `15 days ago`.
pub fn relative_age(now: u64, then: u64) -> String {
    let elapsed = now.saturating_sub(then);
    let (count, unit) = match elapsed {
        0..=59 => return "just now".into(),
        60..=3_599 => (elapsed / 60, "minute"),
        3_600..=86_399 => (elapsed / 3_600, "hour"),
        _ => (elapsed / 86_400, "day"),
    };
    format!(
        "{count} {} ago",
        if count == 1 {
            unit.to_string()
        } else {
            format!("{unit}s")
        }
    )
}

impl GitState {
    pub fn is_clean(&self) -> bool {
        self.error.is_none()
            && self.changed == 0
            && self.ahead == 0
            && self.operation.is_none()
            && !self.detached
    }

    /// One line for agents and tooltips, e.g. `main, ahead 2 of origin/main,
    /// 3 changed (1 staged, 1 unstaged, 1 untracked), 1 stash, last commit 4 days ago`.
    pub fn describe(&self, now: u64) -> String {
        if let Some(error) = &self.error {
            return format!("git error: {error}");
        }
        let mut parts = Vec::new();
        parts.push(match (&self.branch, &self.head) {
            (Some(branch), Some(_)) => branch.clone(),
            (Some(branch), None) => format!("{branch} (no commits)"),
            (None, Some(head)) => format!("detached at {head}"),
            (None, None) => "no commits".into(),
        });
        match &self.upstream {
            Some(upstream) => {
                let mut sync = Vec::new();
                if self.ahead > 0 {
                    sync.push(format!("ahead {}", self.ahead));
                }
                if self.behind > 0 {
                    sync.push(format!("behind {}", self.behind));
                }
                let fetched = match self.fetched_at {
                    Some(at) => format!("fetched {}", relative_age(now, at)),
                    None => "not fetched since clone".into(),
                };
                if sync.is_empty() {
                    parts.push(format!("in sync with {upstream} ({fetched})"));
                } else {
                    parts.push(format!("{} of {upstream} ({fetched})", sync.join(", ")));
                }
            }
            None if self.branch.is_some() => parts.push("no upstream".into()),
            None => {}
        }
        if let Some(operation) = &self.operation {
            parts.push(format!("{operation} in progress"));
        }
        if self.changed == 0 {
            parts.push("clean".into());
        } else {
            let detail = [
                (self.staged, "staged"),
                (self.unstaged, "unstaged"),
                (self.untracked, "untracked"),
                (self.conflicted, "conflicted"),
            ]
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, label)| format!("{count} {label}"))
            .collect::<Vec<_>>()
            .join(", ");
            parts.push(format!("{} changed ({detail})", self.changed));
        }
        if self.stashes > 0 {
            parts.push(format!(
                "{} stash{}",
                self.stashes,
                if self.stashes == 1 { "" } else { "es" }
            ));
        }
        if let Some(last) = self.last_commit {
            let days = now.saturating_sub(last) / 86_400;
            parts.push(match days {
                0 => "last commit today".into(),
                1 => "last commit 1 day ago".into(),
                days => format!("last commit {days} days ago"),
            });
        }
        parts.join(", ")
    }

    pub(crate) fn failed(detail: impl Into<String>) -> Self {
        Self {
            error: Some(detail.into()),
            ..Self::default()
        }
    }

    /// Parses `git status --porcelain=v2 --branch` output.
    pub(crate) fn from_porcelain_v2(status: &str) -> Self {
        let mut state = Self::default();
        for line in status.lines() {
            if let Some(oid) = line.strip_prefix("# branch.oid ") {
                state.head = (oid != "(initial)").then(|| short_id(oid));
                state.head_oid = (oid != "(initial)").then(|| oid.to_string());
            } else if let Some(head) = line.strip_prefix("# branch.head ") {
                if head == "(detached)" {
                    state.detached = true;
                } else {
                    state.branch = Some(head.to_string());
                }
            } else if let Some(upstream) = line.strip_prefix("# branch.upstream ") {
                state.upstream = Some(upstream.to_string());
            } else if let Some(counts) = line.strip_prefix("# branch.ab ") {
                let mut counts = counts.split_whitespace();
                state.ahead = parse_count(counts.next().map(|value| value.trim_start_matches('+')));
                state.behind =
                    parse_count(counts.next().map(|value| value.trim_start_matches('-')));
            } else if line.starts_with("1 ") || line.starts_with("2 ") {
                state.changed += 1;
                let xy = line.as_bytes().get(2..4).unwrap_or(b"..");
                if xy[0] != b'.' {
                    state.staged += 1;
                }
                if xy[1] != b'.' {
                    state.unstaged += 1;
                }
            } else if line.starts_with("u ") {
                state.changed += 1;
                state.conflicted += 1;
            } else if line.starts_with("? ") {
                state.changed += 1;
                state.untracked += 1;
            }
        }
        state
    }

    /// Reads the fields [`REMOTE_REPO_STATE_FUNCTION`] prints, in its order.
    pub(crate) fn from_remote_fields<'a>(
        mut fields: impl Iterator<Item = &'a str>,
    ) -> Option<Self> {
        let oid = fields.next()?;
        if oid == "!status" {
            return Some(Self::failed("git status failed"));
        }
        let head = fields.next()?;
        let upstream = fields.next()?;
        let mut next_count = || parse_count(fields.next());
        let ahead = next_count();
        let behind = next_count();
        let changed = next_count();
        let staged = next_count();
        let unstaged = next_count();
        let untracked = next_count();
        let conflicted = next_count();
        let stashes = next_count();
        let operation = fields.next().filter(|value| !value.is_empty());
        let last_commit = fields.next().and_then(|value| value.parse().ok());
        let upstream_oid = fields.next().filter(|value| !value.is_empty());
        let fetched_at = fields.next().and_then(|value| value.parse().ok());
        Some(Self {
            branch: (!head.is_empty() && head != "(detached)").then(|| head.to_string()),
            detached: head == "(detached)",
            head: (!oid.is_empty() && oid != "(initial)").then(|| short_id(oid)),
            upstream: (!upstream.is_empty()).then(|| upstream.to_string()),
            ahead,
            behind,
            changed,
            staged,
            unstaged,
            untracked,
            conflicted,
            stashes,
            operation: operation.map(str::to_string),
            last_commit,
            error: None,
            head_oid: (!oid.is_empty() && oid != "(initial)").then(|| oid.to_string()),
            upstream_oid: upstream_oid.map(str::to_string),
            fetched_at,
            vs_main: None,
        })
    }

    /// Fills in what porcelain output does not carry, from the git directory.
    pub(crate) fn read_git_dir(&mut self, git_dir: &Path) {
        self.operation = operation_in_progress(git_dir).map(str::to_string);
        self.stashes = std::fs::read_to_string(git_dir.join("logs").join("refs").join("stash"))
            .map(|log| log.lines().filter(|line| !line.is_empty()).count() as u32)
            .unwrap_or_default();
        self.fetched_at = std::fs::metadata(git_dir.join("FETCH_HEAD"))
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs());
    }
}

fn short_id(oid: &str) -> String {
    oid.chars().take(7).collect()
}

fn parse_count(value: Option<&str>) -> u32 {
    value
        .and_then(|value| value.parse().ok())
        .unwrap_or_default()
}

fn operation_in_progress(git_dir: &Path) -> Option<&'static str> {
    if git_dir.join("rebase-merge").is_dir() || git_dir.join("rebase-apply").is_dir() {
        Some("rebase")
    } else if git_dir.join("MERGE_HEAD").is_file() {
        Some("merge")
    } else if git_dir.join("CHERRY_PICK_HEAD").is_file() {
        Some("cherry-pick")
    } else if git_dir.join("REVERT_HEAD").is_file() {
        Some("revert")
    } else if git_dir.join("BISECT_LOG").is_file() {
        Some("bisect")
    } else {
        None
    }
}

/// Shell function for the SSH scan: `repo_state DIR` prints, each after a tab,
/// oid, branch, upstream, ahead, behind, changed, staged, unstaged, untracked,
/// conflicted, stashes, operation, last commit time, upstream commit, last
/// fetch time. Git ref names cannot hold
/// tabs, so the fields stay separable. On failure it prints `!status` alone.
pub(crate) const REMOTE_REPO_STATE_FUNCTION: &str = r#"repo_state() {
    d="$1"
    st="$(GIT_OPTIONAL_LOCKS=0 git -C "$d" status --porcelain=v2 --branch 2>/dev/null)" || {
        printf '\t!status'
        return 0
    }
    gd="$(git -C "$d" rev-parse --absolute-git-dir 2>/dev/null)"
    last="$(git -C "$d" log -1 --format=%ct 2>/dev/null)"
    op=""
    if [ -d "$gd/rebase-merge" ] || [ -d "$gd/rebase-apply" ]; then
        op=rebase
    elif [ -f "$gd/MERGE_HEAD" ]; then
        op=merge
    elif [ -f "$gd/CHERRY_PICK_HEAD" ]; then
        op=cherry-pick
    elif [ -f "$gd/REVERT_HEAD" ]; then
        op=revert
    elif [ -f "$gd/BISECT_LOG" ]; then
        op=bisect
    fi
    upoid="$(git -C "$d" rev-parse -q --verify '@{upstream}' 2>/dev/null)"
    fetched="$(stat -c %Y "$gd/FETCH_HEAD" 2>/dev/null)"
    stashes=0
    if [ -f "$gd/logs/refs/stash" ]; then
        stashes="$(grep -c . "$gd/logs/refs/stash" 2>/dev/null || echo 0)"
    fi
    printf '%s\n' "$st" | awk -v op="$op" -v stashes="$stashes" -v last="$last" -v upoid="$upoid" -v fetched="$fetched" '
        /^# branch\.oid / { oid = $3 }
        /^# branch\.head / { head = $3 }
        /^# branch\.upstream / { up = $3 }
        /^# branch\.ab / { a = substr($3, 2); b = substr($4, 2) }
        /^[12] / { n++; if (substr($2, 1, 1) != ".") s++; if (substr($2, 2, 1) != ".") u++ }
        /^u / { n++; c++ }
        /^\? / { n++; t++ }
        END {
            printf "\t%s\t%s\t%s\t%d\t%d\t%d\t%d\t%d\t%d\t%d\t%d\t%s\t%s\t%s\t%s", oid, head, up, a + 0, b + 0, n, s, u, t, c, stashes, op, last, upoid, fetched
        }'
}
"#;

/// Reads the state of a local repository. Never fails: problems land in
/// [`GitState::error`] so one broken repository does not stop a scan.
pub(crate) fn local_git_state(dir: &Path, cancellation: &CancellationToken) -> GitState {
    let status = match crate::git::run_local_git_in(
        dir,
        &["status", "--porcelain=v2", "--branch"],
        cancellation,
    ) {
        Ok(output) => output,
        Err(error) => return GitState::failed(error),
    };
    let mut state = GitState::from_porcelain_v2(&String::from_utf8_lossy(&status));
    if let Ok(git_dir) =
        crate::git::run_local_git_in(dir, &["rev-parse", "--absolute-git-dir"], cancellation)
    {
        let git_dir = String::from_utf8_lossy(&git_dir).trim().to_string();
        if !git_dir.is_empty() {
            state.read_git_dir(Path::new(&git_dir));
        }
    }
    if state.upstream.is_some() {
        state.upstream_oid = crate::git::run_local_git_in(
            dir,
            &["rev-parse", "-q", "--verify", "@{upstream}"],
            cancellation,
        )
        .ok()
        .map(|output| String::from_utf8_lossy(&output).trim().to_string())
        .filter(|oid| !oid.is_empty());
    }
    if state.head.is_some() {
        state.last_commit =
            crate::git::run_local_git_in(dir, &["log", "-1", "--format=%ct"], cancellation)
                .ok()
                .and_then(|output| String::from_utf8_lossy(&output).trim().parse().ok());
    }
    state
}

/// Fills [`Project::git_state`] for local repositories, a few at a time.
pub(crate) fn fill_local_git_states(
    projects: &mut [Project],
    cancellation: Option<&CancellationToken>,
) -> Result<(), String> {
    const WORKERS: usize = 8;
    let fallback = CancellationToken::new();
    let cancellation = cancellation.unwrap_or(&fallback);
    let mut repos = projects
        .iter_mut()
        .filter(|project| project.has_git && !project.source.is_remote())
        .collect::<Vec<_>>();
    let chunk = repos.len().div_ceil(WORKERS).max(1);
    std::thread::scope(|scope| {
        for group in repos.chunks_mut(chunk) {
            scope.spawn(move || {
                for project in group {
                    if cancellation.check().is_err() {
                        return;
                    }
                    project.git_state = Some(local_git_state(&project.path, cancellation));
                }
            });
        }
    });
    cancellation.check()
}

/// A git remote reduced to host, owner and name, so the same repository is
/// recognised whether it was cloned over https, http or ssh.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoteIdentity {
    pub host: String,
    pub owner: String,
    pub name: String,
}

impl RemoteIdentity {
    pub fn parse(remote: &str) -> Option<Self> {
        let remote = remote.trim();
        let rest = if let Some((scheme, rest)) = remote.split_once("://") {
            if !matches!(scheme, "https" | "http" | "ssh" | "git") {
                return None;
            }
            rest
        } else if let Some((user_host, path)) = remote.split_once(':') {
            // scp form: git@github.com:owner/name.git
            if user_host.contains('/') {
                return None;
            }
            return Self::from_parts(user_host, path);
        } else {
            return None;
        };
        let (authority, path) = rest.split_once('/')?;
        Self::from_parts(authority, path)
    }

    fn from_parts(authority: &str, path: &str) -> Option<Self> {
        let host = authority.rsplit('@').next()?;
        let host = host.split(':').next()?.to_ascii_lowercase();
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let mut segments = path.split('/').filter(|segment| !segment.is_empty());
        let owner = segments.next()?.to_ascii_lowercase();
        let name = segments
            .next_back()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if host.is_empty() || name.is_empty() {
            return None;
        }
        Some(Self { host, owner, name })
    }

    pub fn key(&self) -> String {
        format!("{}/{}/{}", self.host, self.owner, self.name)
    }
}

/// Keeps projects without a remote and projects whose remote owner is listed.
/// An empty owner list keeps everything.
pub fn retain_owned_projects(projects: &mut Vec<Project>, owners: &[String]) {
    if owners.is_empty() {
        return;
    }
    projects.retain(|project| {
        let Some(remote) = project.git_remote.as_deref() else {
            return true;
        };
        match RemoteIdentity::parse(remote) {
            Some(identity) => owners
                .iter()
                .any(|owner| owner.trim().eq_ignore_ascii_case(&identity.owner)),
            None => true,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    #[cfg(unix)]
    use std::process::Command;

    #[test]
    fn parses_porcelain_v2_branch_and_changes() {
        let status = "# branch.oid 0123456789abcdef\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -5\n1 M. N... 100644 100644 100644 a b src/a.rs\n1 .M N... 100644 100644 100644 a b src/b.rs\n1 MM N... 100644 100644 100644 a b src/c.rs\n2 R. N... 100644 100644 100644 a b R100 new\told\nu UU N... 1 2 3 4 a b c d conflict.rs\n? notes.txt\n? scratch/\n";
        let state = GitState::from_porcelain_v2(status);
        assert_eq!(state.branch.as_deref(), Some("main"));
        assert_eq!(state.head.as_deref(), Some("0123456"));
        assert_eq!(state.upstream.as_deref(), Some("origin/main"));
        assert_eq!((state.ahead, state.behind), (2, 5));
        assert_eq!(state.changed, 7);
        assert_eq!(state.staged, 3);
        assert_eq!(state.unstaged, 2);
        assert_eq!(state.conflicted, 1);
        assert_eq!(state.untracked, 2);
        assert!(!state.is_clean());
    }

    #[test]
    fn parses_detached_and_unborn_heads() {
        let detached =
            GitState::from_porcelain_v2("# branch.oid abcdef1234\n# branch.head (detached)\n");
        assert!(detached.detached);
        assert_eq!(detached.branch, None);
        let unborn = GitState::from_porcelain_v2("# branch.oid (initial)\n# branch.head main\n");
        assert_eq!(unborn.head, None);
        assert_eq!(unborn.branch.as_deref(), Some("main"));
    }

    #[test]
    fn normalises_remote_forms_to_one_identity() {
        let forms = [
            "https://github.com/UjjwalVivek/Journey.git",
            "http://github.com/ujjwalvivek/journey",
            "git@github.com:ujjwalvivek/journey.git",
            "ssh://git@github.com:22/ujjwalvivek/journey.git",
            "https://token@github.com/ujjwalvivek/journey/",
        ];
        for form in forms {
            assert_eq!(
                RemoteIdentity::parse(form)
                    .map(|identity| identity.key())
                    .as_deref(),
                Some("github.com/ujjwalvivek/journey"),
                "{form}"
            );
        }
        assert_eq!(RemoteIdentity::parse("/srv/git/local.git"), None);
    }

    fn project(name: &str, remote: Option<&str>) -> Project {
        let mut project = Project {
            name: name.into(),
            path: PathBuf::from(format!("/p/{name}")),
            source: crate::ProjectSource::Local,
            project_type: crate::ProjectType::Unknown,
            has_git: remote.is_some(),
            git_remote: remote.map(str::to_string),
            markers_found: Vec::new(),
            last_modified: None,
            search_key: String::new(),
            git_state: None,
        };
        project.refresh_search_key();
        project
    }

    #[test]
    fn keeps_own_and_remoteless_projects_only() {
        let mut projects = vec![
            project("mine", Some("https://github.com/UjjwalVivek/mine.git")),
            project("aseprite", Some("https://github.com/aseprite/aseprite.git")),
            project("gram", Some("https://codeberg.org/GramEditor/gram.git")),
            project("notes", None),
        ];
        retain_owned_projects(&mut projects, &["ujjwalvivek".into()]);
        let names = projects.iter().map(|p| p.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names, ["mine", "notes"]);

        let mut all = vec![project(
            "aseprite",
            Some("https://github.com/aseprite/aseprite.git"),
        )];
        retain_owned_projects(&mut all, &[]);
        assert_eq!(all.len(), 1);
    }

    #[cfg(unix)]
    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=DevHub",
                "-c",
                "user.email=devhub@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?}");
    }

    /// The SSH scan's shell function and the local parser must agree.
    #[test]
    #[cfg(unix)]
    fn remote_shell_function_matches_local_reading() {
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let root =
            std::env::temp_dir().join(format!("devhub-core-repo-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let upstream = root.join("upstream.git");
        let work = root.join("work");
        std::fs::create_dir_all(&root).unwrap();
        git(
            &root,
            &[
                "init",
                "--quiet",
                "--bare",
                "-b",
                "main",
                upstream.to_str().unwrap(),
            ],
        );
        git(
            &root,
            &[
                "clone",
                "--quiet",
                upstream.to_str().unwrap(),
                work.to_str().unwrap(),
            ],
        );
        git(&work, &["checkout", "--quiet", "-b", "main"]);
        std::fs::write(work.join("a.txt"), "one\n").unwrap();
        std::fs::write(work.join("b.txt"), "one\n").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "--quiet", "-m", "first"]);
        git(&work, &["push", "--quiet", "-u", "origin", "main"]);
        std::fs::write(work.join("a.txt"), "two\n").unwrap();
        git(&work, &["commit", "--quiet", "-am", "second"]);
        std::fs::write(work.join("stash.txt"), "s\n").unwrap();
        git(&work, &["add", "stash.txt"]);
        git(&work, &["stash", "--quiet"]);
        std::fs::write(work.join("a.txt"), "three\n").unwrap();
        git(&work, &["add", "a.txt"]);
        std::fs::write(work.join("b.txt"), "changed\n").unwrap();
        std::fs::write(work.join("new.txt"), "n\n").unwrap();

        let local = local_git_state(&work, &CancellationToken::new());
        let script = format!("{REMOTE_REPO_STATE_FUNCTION}\nrepo_state \"$1\"\n");
        let output = Command::new("sh")
            .arg("-c")
            .arg(&script)
            .arg("sh")
            .arg(&work)
            .output()
            .expect("run sh");
        let text = String::from_utf8(output.stdout).unwrap();
        let remote = GitState::from_remote_fields(text.split('\t').skip(1)).expect("fields");
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(local.error, None);
        assert_eq!(local.branch.as_deref(), Some("main"));
        assert_eq!(local.upstream.as_deref(), Some("origin/main"));
        assert_eq!((local.ahead, local.behind), (1, 0));
        assert_eq!(
            (local.changed, local.staged, local.unstaged, local.untracked),
            (3, 1, 1, 1)
        );
        assert_eq!(local.stashes, 1);
        assert!(local.last_commit.is_some());
        assert_eq!(remote, local);
    }

    #[test]
    fn describes_state_in_one_line() {
        let state = GitState::from_porcelain_v2(
            "# branch.oid 0123456789\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -0\n1 M. N... 1 1 1 a b x\n? y\n",
        );
        let state = GitState {
            stashes: 1,
            last_commit: Some(1_000_000 - 4 * 86_400),
            fetched_at: Some(1_000_000 - 2 * 3_600),
            ..state
        };
        assert_eq!(
            state.describe(1_000_000),
            "main, ahead 2 of origin/main (fetched 2 hours ago), 2 changed (1 staged, 1 untracked), 1 stash, last commit 4 days ago"
        );
        let never = GitState {
            fetched_at: None,
            ..state
        };
        assert!(never
            .describe(1_000_000)
            .contains("(not fetched since clone)"));

        let behind = CopyComparison {
            main_id: "m".into(),
            ahead: Some(1),
            behind: Some(3),
        };
        assert_eq!(
            behind.describe("main copy"),
            "1 commit ahead of, 3 commits behind main copy"
        );
        let ahead = CopyComparison {
            ahead: Some(2),
            behind: Some(0),
            ..behind.clone()
        };
        assert_eq!(ahead.describe("main copy"), "2 commits ahead of main copy");
        let same = CopyComparison {
            ahead: Some(0),
            behind: Some(0),
            ..behind.clone()
        };
        assert_eq!(same.describe("main copy"), "same commit as main copy");
        assert_eq!(relative_age(10_000, 10_000 - 61), "1 minute ago");
        let clean = GitState::from_porcelain_v2("# branch.oid 0123456789\n# branch.head main\n");
        assert_eq!(clean.describe(0), "main, no upstream, clean");
    }
}
