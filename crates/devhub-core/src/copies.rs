//! Copies of one repository found in several places (a working copy, a clone
//! on another machine, a mirror) are shown as one entry. The copy with the
//! newest commit is the main one; the others stay listed with it.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::{todo_key, CancellationToken, CopyComparison, Project, RemoteIdentity};

/// One repository and every copy of it in the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyGroup {
    /// Indices into the catalog, main copy first.
    pub copies: Vec<usize>,
}

impl CopyGroup {
    pub fn primary(&self) -> usize {
        self.copies[0]
    }

    pub fn others(&self) -> &[usize] {
        &self.copies[1..]
    }
}

/// Groups the catalog by git remote. Projects without a recognisable remote
/// stay on their own. Within a group the order is: newest commit first; then
/// the earliest match in `preferred_sources` (a source label such as `local`
/// or an SSH host's name, or a folder whose copies it covers; `local` comes
/// first when the list is empty); then a
/// copy without uncommitted changes, so old work left in a stale copy does
/// not win a tie; then path. Groups come back in catalog order of their first
/// copy.
pub fn group_copies(projects: &[Project], preferred_sources: &[String]) -> Vec<CopyGroup> {
    let mut groups: Vec<CopyGroup> = Vec::new();
    let mut by_identity: HashMap<String, usize> = HashMap::new();
    for (index, project) in projects.iter().enumerate() {
        let identity = project
            .git_remote
            .as_deref()
            .and_then(RemoteIdentity::parse)
            .map(|identity| identity.key());
        if let Some(&group) = identity.as_ref().and_then(|key| by_identity.get(key)) {
            groups[group].copies.push(index);
            continue;
        }
        if let Some(key) = identity {
            by_identity.insert(key, groups.len());
        }
        groups.push(CopyGroup {
            copies: vec![index],
        });
    }
    for group in &mut groups {
        group.copies.sort_by_cached_key(|&index| {
            let project = &projects[index];
            let state = project.git_state.as_ref();
            (
                std::cmp::Reverse(state.and_then(|state| state.last_commit).unwrap_or(0)),
                source_rank(project, preferred_sources),
                state.is_some_and(|state| state.changed > 0),
                project.path.to_string_lossy().to_lowercase(),
            )
        });
    }
    groups
}

/// Maps every catalog index to the index of its group in `groups`.
pub fn group_of_each(groups: &[CopyGroup], project_count: usize) -> Vec<usize> {
    let mut owner = vec![0; project_count];
    for (group_index, group) in groups.iter().enumerate() {
        for &copy in &group.copies {
            if let Some(slot) = owner.get_mut(copy) {
                *slot = group_index;
            }
        }
    }
    owner
}

fn source_rank(project: &Project, preferred_sources: &[String]) -> usize {
    let label = project.source.label();
    if preferred_sources.is_empty() {
        return usize::from(project.source.is_remote());
    }
    preferred_sources
        .iter()
        .map(|preferred| preferred.trim())
        .position(|preferred| {
            if preferred.contains('/') || preferred.contains('\\') {
                project.path.starts_with(preferred)
            } else {
                preferred.eq_ignore_ascii_case(label)
            }
        })
        .unwrap_or(preferred_sources.len())
}

/// Commits `(ahead, behind)` of a copy against its main copy.
type Counts = (u32, u32);

/// One copy to measure against its main copy.
struct Comparison {
    copy: usize,
    main_id: String,
    copy_oid: String,
    main_oid: String,
    /// Where git may count: the main copy's repository first, then the copy's.
    repos: Vec<(Option<String>, String)>,
    counts: Option<(u32, u32)>,
}

/// After a scan, measures each copy that is not its repository's main copy
/// against the main copy, the way GitHub compares branches: commits the copy
/// has that the main copy lacks (ahead) and the other way round (behind).
/// Git counts in a repository that holds both commits, the main copy's first,
/// then the copy's own; local repositories directly, each SSH host in one
/// batched script. Results land in [`crate::GitState::vs_main`]. Returns
/// problems per host; they never stop the scan.
pub fn compare_copies(
    projects: &mut [Project],
    preferred_sources: &[String],
    cancellation: &CancellationToken,
) -> Vec<String> {
    let mut jobs = Vec::new();
    for group in group_copies(projects, preferred_sources) {
        let main = &projects[group.primary()];
        let Some(main_oid) = main
            .git_state
            .as_ref()
            .and_then(|state| state.head_oid.clone())
        else {
            continue;
        };
        for &copy_index in group.others() {
            let copy = &projects[copy_index];
            let Some(copy_oid) = copy
                .git_state
                .as_ref()
                .and_then(|state| state.head_oid.clone())
            else {
                continue;
            };
            let same = copy_oid == main_oid;
            jobs.push(Comparison {
                copy: copy_index,
                main_id: todo_key(main),
                repos: vec![repo_location(main), repo_location(copy)],
                copy_oid,
                main_oid: main_oid.clone(),
                counts: same.then_some((0, 0)),
            });
        }
    }

    let mut errors = Vec::new();
    for attempt in 0..2 {
        let mut by_host: BTreeMap<Option<String>, Vec<usize>> = BTreeMap::new();
        for (index, job) in jobs.iter().enumerate() {
            if job.counts.is_none() {
                by_host
                    .entry(job.repos[attempt].0.clone())
                    .or_default()
                    .push(index);
            }
        }
        for (host, indices) in by_host {
            if cancellation.check().is_err() {
                return errors;
            }
            match host {
                None => {
                    for index in indices {
                        let job = &jobs[index];
                        jobs[index].counts = count_locally(
                            Path::new(&job.repos[attempt].1),
                            &job.copy_oid,
                            &job.main_oid,
                            cancellation,
                        );
                    }
                }
                Some(host) => match count_remotely(&host, &jobs, &indices, attempt, cancellation) {
                    Ok(counts) => {
                        for (index, result) in counts {
                            jobs[index].counts = result;
                        }
                    }
                    Err(error) => errors.push(format!("comparing copies on {host}: {error}")),
                },
            }
        }
    }

    for job in jobs {
        if let Some(state) = projects[job.copy].git_state.as_mut() {
            state.vs_main = Some(CopyComparison {
                main_id: job.main_id,
                ahead: job.counts.map(|(ahead, _)| ahead),
                behind: job.counts.map(|(_, behind)| behind),
            });
        }
    }
    errors
}

fn repo_location(project: &Project) -> (Option<String>, String) {
    (
        project.source.host().map(str::to_string),
        project.path.to_string_lossy().into_owned(),
    )
}

fn is_commit_id(value: &str) -> bool {
    (7..=64).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `(ahead, behind)` of `copy_oid` against `main_oid`, counted in `repo`, or
/// `None` when the repository lacks either commit.
fn count_locally(
    repo: &Path,
    copy_oid: &str,
    main_oid: &str,
    cancellation: &CancellationToken,
) -> Option<(u32, u32)> {
    for oid in [copy_oid, main_oid] {
        crate::git::run_local_git_in(
            repo,
            &["cat-file", "-e", &format!("{oid}^{{commit}}")],
            cancellation,
        )
        .ok()?;
    }
    let output = crate::git::run_local_git_in(
        repo,
        &[
            "rev-list",
            "--left-right",
            "--count",
            &format!("{copy_oid}...{main_oid}"),
        ],
        cancellation,
    )
    .ok()?;
    parse_counts(&String::from_utf8_lossy(&output))
}

fn parse_counts(text: &str) -> Option<(u32, u32)> {
    let mut numbers = text.split_whitespace().map(|value| value.parse().ok());
    Some((numbers.next()??, numbers.next()??))
}

/// Counts every job of one host in a single SSH call.
fn count_remotely(
    host: &str,
    jobs: &[Comparison],
    indices: &[usize],
    attempt: usize,
    cancellation: &CancellationToken,
) -> Result<Vec<(usize, Option<Counts>)>, String> {
    let mut script = String::from(
        r#"count() {
    if git -C "$2" cat-file -e "$3^{commit}" 2>/dev/null && git -C "$2" cat-file -e "$4^{commit}" 2>/dev/null; then
        printf '%s	%s
' "$1" "$(git -C "$2" rev-list --left-right --count "$3...$4" 2>/dev/null)"
    else
        printf '%s	?
' "$1"
    fi
}
"#,
    );
    for &index in indices {
        let job = &jobs[index];
        let path = &job.repos[attempt].1;
        if crate::remote::is_windows_remote_path(path)
            || !is_commit_id(&job.copy_oid)
            || !is_commit_id(&job.main_oid)
        {
            continue;
        }
        script.push_str(&format!(
            "count {index} {} {} {}\n",
            crate::remote::shell_quote(path),
            job.copy_oid,
            job.main_oid
        ));
    }
    let output = crate::remote::run_remote_scan_script(host, &script, cancellation)?;
    Ok(output
        .lines()
        .filter_map(|line| {
            let (index, counts) = line.split_once('\t')?;
            Some((index.parse().ok()?, parse_counts(counts)))
        })
        .filter(|(index, _)| indices.contains(index))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GitState, ProjectSource, ProjectType};
    use std::path::PathBuf;

    fn copy(
        path: &str,
        host: Option<&str>,
        remote: Option<&str>,
        commit: u64,
        changed: u32,
    ) -> Project {
        let mut project = Project {
            name: path.rsplit('/').next().unwrap().into(),
            path: PathBuf::from(path),
            source: host.map_or(ProjectSource::Local, |host| ProjectSource::Remote {
                name: host.into(),
                host: host.into(),
            }),
            project_type: ProjectType::Unknown,
            has_git: remote.is_some(),
            git_remote: remote.map(str::to_string),
            markers_found: Vec::new(),
            last_modified: None,
            search_key: String::new(),
            git_state: remote.map(|_| GitState {
                last_commit: Some(commit),
                changed,
                ..GitState::default()
            }),
        };
        project.refresh_search_key();
        project
    }

    #[test]
    fn newest_commit_wins_then_preferred_source_then_clean_copy() {
        let projects = vec![
            copy(
                "/marchy/journey",
                Some("marchy"),
                Some("https://github.com/me/journey.git"),
                100,
                3,
            ),
            copy(
                "/drive1/journey",
                None,
                Some("git@github.com:me/journey.git"),
                100,
                2,
            ),
            copy(
                "/mirror/journey",
                None,
                Some("https://github.com/me/Journey"),
                100,
                0,
            ),
            copy("/notes", None, None, 0, 0),
            copy(
                "/marchy/newer",
                Some("marchy"),
                Some("https://github.com/me/newer.git"),
                200,
                0,
            ),
            copy(
                "/mirror/newer",
                None,
                Some("https://github.com/me/newer.git"),
                150,
                0,
            ),
        ];

        let groups = group_copies(&projects, &[]);

        assert_eq!(groups.len(), 3);
        assert_eq!(
            groups[0].copies,
            [2, 1, 0],
            "local before remote, clean before changed"
        );
        assert_eq!(groups[1].copies, [3]);
        assert_eq!(
            groups[2].copies,
            [4, 5],
            "a newer commit beats the preferred source"
        );

        let marchy_first = group_copies(&projects, &["marchy".into()]);
        assert_eq!(marchy_first[0].primary(), 0);

        let drive_first = group_copies(&projects, &["/drive1".into(), "local".into()]);
        assert_eq!(
            drive_first[0].copies,
            [1, 2, 0],
            "a folder entry ranks its copies"
        );

        let owner = group_of_each(&groups, projects.len());
        assert_eq!(owner, [0, 0, 0, 1, 2, 2]);
    }

    fn git(dir: &std::path::Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=DevHub",
                "-c",
                "user.email=devhub@example.invalid",
            ])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?}");
    }

    fn real_copy(path: &std::path::Path) -> Project {
        let mut project = copy(
            &path.to_string_lossy(),
            None,
            Some("https://github.com/me/app.git"),
            0,
            0,
        );
        project.git_state = Some(crate::repo_state::local_git_state(
            path,
            &CancellationToken::new(),
        ));
        project
    }

    #[test]
    fn copies_are_counted_against_the_main_copy() {
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!("devhub-core-compare-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let bare = root.join("remote.git");
        let mirror = root.join("mirror");
        let work = root.join("work");
        git(
            &root,
            &[
                "init",
                "--quiet",
                "--bare",
                "-b",
                "main",
                bare.to_str().unwrap(),
            ],
        );
        git(
            &root,
            &[
                "clone",
                "--quiet",
                bare.to_str().unwrap(),
                work.to_str().unwrap(),
            ],
        );
        git(&work, &["checkout", "--quiet", "-b", "main"]);
        for message in ["one", "two"] {
            git(
                &work,
                &["commit", "--quiet", "--allow-empty", "-m", message],
            );
        }
        git(&work, &["push", "--quiet", "-u", "origin", "main"]);
        git(
            &root,
            &[
                "clone",
                "--quiet",
                bare.to_str().unwrap(),
                mirror.to_str().unwrap(),
            ],
        );
        // The working copy falls behind by two pushed commits and has one of its own.
        git(&work, &["reset", "--quiet", "--hard", "HEAD~1"]);
        git(
            &work,
            &["commit", "--quiet", "--allow-empty", "-m", "local"],
        );
        git(
            &mirror,
            &["commit", "--quiet", "--allow-empty", "-m", "three"],
        );

        let mut projects = vec![real_copy(&mirror), real_copy(&work)];
        // The mirror's commit is newer, so it is the main copy.
        projects[0].git_state.as_mut().unwrap().last_commit = Some(2_000_000_000);
        let errors = compare_copies(&mut projects, &[], &CancellationToken::new());
        assert!(errors.is_empty(), "{errors:?}");
        let vs_main = projects[1]
            .git_state
            .as_ref()
            .unwrap()
            .vs_main
            .clone()
            .unwrap();
        // The mirror lacks "local", so git counts in the working copy, which
        // lacks "three": neither holds both, so the counts are unknown.
        assert_eq!(vs_main.main_id, todo_key(&projects[0]));
        assert_eq!((vs_main.ahead, vs_main.behind), (None, None));

        // Once the working copy has fetched the mirror's work, git can count.
        git(&mirror, &["push", "--quiet", "origin", "main"]);
        git(&work, &["fetch", "--quiet"]);
        let mut projects = vec![real_copy(&mirror), real_copy(&work)];
        projects[0].git_state.as_mut().unwrap().last_commit = Some(2_000_000_000);
        compare_copies(&mut projects, &[], &CancellationToken::new());
        let vs_main = projects[1]
            .git_state
            .as_ref()
            .unwrap()
            .vs_main
            .clone()
            .unwrap();
        assert_eq!((vs_main.ahead, vs_main.behind), (Some(1), Some(2)));
        let _ = std::fs::remove_dir_all(&root);
    }
}
