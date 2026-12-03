//! Copies of one repository found in several places (a working copy, a clone
//! on another machine, a mirror) are shown as one entry. The copy with the
//! newest commit is the main one; the others stay listed with it.

use std::collections::HashMap;

use crate::{Project, RemoteIdentity};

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
}
