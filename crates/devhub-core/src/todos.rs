use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::persistence::{
    PersistenceEvent, PersistenceFailure, PersistenceOperation, PersistenceRecoverySource,
    PersistenceReport,
};
use crate::Project;

const TODOS_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    /// Short id that tools use to update the item. Items saved before ids
    /// existed get a stable one when loaded.
    #[serde(default)]
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub done: bool,
    /// When the item was added, unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    /// When the item was last marked done, unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_at: Option<u64>,
}

impl TodoItem {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            id: new_todo_id(),
            text: text.into(),
            done: false,
            created: Some(unix_now()),
            done_at: None,
        }
    }

    /// Marks the item done or open, keeping when it was finished.
    pub fn set_done(&mut self, done: bool) {
        if done && !self.done {
            self.done_at = Some(unix_now());
        } else if !done {
            self.done_at = None;
        }
        self.done = done;
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

/// A new random 8-character id.
fn new_todo_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default(),
    );
    hasher.write_u64(COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    format!("{:08x}", hasher.finish() as u32)
}

/// A stable id for an item saved before ids existed: the same file always
/// gives the same ids, so a tool can update an item before the app re-saves.
fn legacy_todo_id(key: &str, index: usize, text: &str) -> String {
    // FNV-1a, fixed so ids do not change between runs or builds.
    let mut hash: u32 = 0x811c_9dc5;
    for byte in key.bytes().chain(index.to_le_bytes()).chain(text.bytes()) {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

fn fill_missing_ids(map: &mut TodoMap) {
    for (key, items) in map.iter_mut() {
        for (index, item) in items.iter_mut().enumerate() {
            if item.id.is_empty() {
                item.id = legacy_todo_id(key, index, &item.text);
            }
        }
    }
}

pub type TodoMap = BTreeMap<String, Vec<TodoItem>>;

#[derive(Debug, Default, Serialize, Deserialize)]
struct TodoFile {
    version: u32,
    #[serde(default)]
    projects: TodoMap,
}

/// The key a project's todos are stored under: the repository (its normalised
/// git remote) when it has one, so every copy shares one list; otherwise the
/// folder on its machine, named the same from every machine (a folder on
/// marchy is `folder:marchy:/path` whether it is scanned locally there or
/// over SSH from elsewhere), so a shared todo list finds it either way.
pub fn todo_store_key(project: &Project) -> String {
    if let Some(identity) = project
        .git_remote
        .as_deref()
        .and_then(crate::RemoteIdentity::parse)
    {
        return format!("repo:{}", identity.key());
    }
    let machine = match project.source.host() {
        Some(host) => machine_name_of_ssh_host(host),
        None => local_machine_name(),
    };
    format!("folder:{machine}:{}", project.path.display())
}

/// `marchy@marchy` -> `marchy`, `me@box.tail.ts.net` -> `box`.
fn machine_name_of_ssh_host(host: &str) -> String {
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.split('.').next().unwrap_or(host).to_ascii_lowercase()
}

/// This machine's short host name, lowercase; `local` when it cannot be read.
fn local_machine_name() -> String {
    let name = std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        })
        .unwrap_or_default();
    let name = machine_name_of_ssh_host(name.trim());
    if name.is_empty() {
        "local".into()
    } else {
        name
    }
}

pub fn todo_key(project: &Project) -> String {
    match project.source.host() {
        Some(host) => format!("ssh:{host}:{}", project.path.display()),
        None => format!("local:{}", project.path.display()),
    }
}

pub fn todos_path() -> Option<PathBuf> {
    crate::Config::config_dir().map(|dir| dir.join("todos.toml"))
}

pub fn load_todos() -> Result<PersistenceReport<TodoMap>, PersistenceFailure> {
    let path = todos_path().ok_or_else(|| {
        PersistenceFailure::other("cannot determine the devhub-gpui config directory")
    })?;
    load_todos_from_path_with_diagnostics(&path)
}

fn load_todos_from_path_with_diagnostics(
    path: &std::path::Path,
) -> Result<PersistenceReport<TodoMap>, PersistenceFailure> {
    let candidates =
        crate::persistence::read_candidates(path).map_err(PersistenceFailure::other)?;
    if candidates.is_empty() {
        return Ok(PersistenceReport::new(TodoMap::new()));
    }

    let live_snapshot = candidates
        .first()
        .filter(|candidate| candidate.kind == crate::persistence::CandidateKind::Live)
        .and_then(|candidate| candidate.contents.as_ref().ok())
        .cloned();
    let mut parse_errors = Vec::new();
    for candidate in candidates {
        let contents = match candidate.contents {
            Ok(contents) => contents,
            Err(error) if candidate.kind == crate::persistence::CandidateKind::Live => {
                return Err(PersistenceFailure::other(error));
            }
            Err(error) => {
                parse_errors.push(error);
                continue;
            }
        };
        let file: TodoFile = match toml::from_str(&contents) {
            Ok(file) => file,
            Err(error) => {
                parse_errors.push(format!(
                    "parsing {} {}: {error}",
                    candidate.kind.label(),
                    path.display()
                ));
                continue;
            }
        };

        if file.version != TODOS_VERSION {
            if candidate.kind == crate::persistence::CandidateKind::Live {
                return Ok(PersistenceReport::new(TodoMap::new()));
            }
            continue;
        }

        let mut events = Vec::new();
        if candidate.kind != crate::persistence::CandidateKind::Live {
            crate::persistence::restore_recovered(
                path,
                live_snapshot.as_deref(),
                contents.as_bytes(),
            )
            .map_err(|error| {
                error.into_failure(
                    crate::persistence::PersistenceStore::Todos,
                    PersistenceOperation::Recovery,
                )
            })?;
            let source = match candidate.kind {
                crate::persistence::CandidateKind::Backup => PersistenceRecoverySource::Backup,
                crate::persistence::CandidateKind::Temporary => {
                    PersistenceRecoverySource::Temporary
                }
                crate::persistence::CandidateKind::Live => unreachable!(),
            };
            events.push(PersistenceEvent::Recovered {
                store: crate::persistence::PersistenceStore::Todos,
                source,
            });
        }

        let mut projects = file.projects;
        fill_missing_ids(&mut projects);
        return Ok(PersistenceReport {
            value: projects,
            events,
        });
    }

    if parse_errors.is_empty() {
        Ok(PersistenceReport::new(TodoMap::new()))
    } else {
        Err(PersistenceFailure::other(parse_errors.join("; ")))
    }
}

pub fn save_project_todos(
    key: &str,
    items: &[TodoItem],
) -> Result<PersistenceReport<()>, PersistenceFailure> {
    let path = todos_path().ok_or_else(|| {
        PersistenceFailure::other("cannot determine the devhub-gpui config directory")
    })?;
    save_project_todos_to_path(&path, key, items)
}

fn save_project_todos_to_path(
    path: &std::path::Path,
    key: &str,
    items: &[TodoItem],
) -> Result<PersistenceReport<()>, PersistenceFailure> {
    mutate_todos(path, |map| {
        if items.is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), items.to_vec());
        }
        Ok(())
    })
}

/// Saves the todo panel's list for `key` without losing items added
/// elsewhere (by an agent) since the panel loaded: items the panel has win,
/// items in the file the panel never saw (`known_ids`) are kept, and items the
/// panel saw but no longer has stay removed. Returns the saved list.
pub fn save_project_todos_merged(
    key: &str,
    items: &[TodoItem],
    known_ids: &std::collections::HashSet<String>,
) -> Result<PersistenceReport<Vec<TodoItem>>, PersistenceFailure> {
    let path = todos_path().ok_or_else(|| {
        PersistenceFailure::other("cannot determine the devhub-gpui config directory")
    })?;
    save_project_todos_merged_to_path(&path, key, items, known_ids)
}

fn save_project_todos_merged_to_path(
    path: &std::path::Path,
    key: &str,
    items: &[TodoItem],
    known_ids: &std::collections::HashSet<String>,
) -> Result<PersistenceReport<Vec<TodoItem>>, PersistenceFailure> {
    mutate_todos(path, |map| {
        let mut merged = items.to_vec();
        for item in map.get(key).into_iter().flatten() {
            let in_panel = items.iter().any(|kept| kept.id == item.id);
            if !in_panel && !known_ids.contains(&item.id) {
                merged.push(item.clone());
            }
        }
        if merged.is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), merged.clone());
        }
        Ok(merged)
    })
}

/// Adds a todo to `key`'s list and returns it.
pub fn add_project_todo(key: &str, text: &str) -> Result<TodoItem, String> {
    let path = todos_path().ok_or("cannot determine the devhub-gpui config directory")?;
    add_project_todo_to_path(&path, key, text)
}

fn add_project_todo_to_path(
    path: &std::path::Path,
    key: &str,
    text: &str,
) -> Result<TodoItem, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("todo text cannot be empty".into());
    }
    let item = TodoItem::new(text);
    let added = item.clone();
    mutate_todos(path, move |map| {
        map.entry(key.to_string()).or_default().push(added);
        Ok(())
    })
    .map_err(|error| error.to_string())?;
    Ok(item)
}

/// Changes the text and/or done state of the todo `id` in `key`'s list and
/// returns the updated item.
pub fn update_project_todo(
    key: &str,
    id: &str,
    text: Option<&str>,
    done: Option<bool>,
) -> Result<TodoItem, String> {
    let path = todos_path().ok_or("cannot determine the devhub-gpui config directory")?;
    update_project_todo_to_path(&path, key, id, text, done)
}

fn update_project_todo_to_path(
    path: &std::path::Path,
    key: &str,
    id: &str,
    text: Option<&str>,
    done: Option<bool>,
) -> Result<TodoItem, String> {
    let text = text.map(str::trim);
    if text.is_some_and(str::is_empty) {
        return Err("todo text cannot be empty".into());
    }
    if text.is_none() && done.is_none() {
        return Err("nothing to update: pass text, done or both".into());
    }
    mutate_todos(path, |map| {
        let item = map
            .get_mut(key)
            .and_then(|items| items.iter_mut().find(|item| item.id == id))
            .ok_or_else(|| format!("no todo with id {id} in this project; call list_todos"))?;
        if let Some(text) = text {
            item.text = text.to_string();
        }
        if let Some(done) = done {
            item.set_done(done);
        }
        Ok(item.clone())
    })
    .map(|report| report.value)
    .map_err(|error| error.to_string())
}

/// One project's list from this machine's todo file.
pub fn load_project_todos(key: &str) -> Result<Vec<TodoItem>, String> {
    load_todos()
        .map(|report| report.value.get(key).cloned().unwrap_or_default())
        .map_err(|error| error.to_string())
}

/// What the app sends to save a project's list kept on another machine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodoSave {
    pub items: Vec<TodoItem>,
    pub known_ids: Vec<String>,
}

/// The shell that runs devhub-mcp on the machine keeping the todo list:
/// `~/.local/bin/devhub-mcp` if it is there, else the one on PATH.
const REMOTE_DEVHUB_MCP: &str = r#"p="$HOME/.local/bin/devhub-mcp"
if [ ! -x "$p" ]; then
    p="$(command -v devhub-mcp)" || { echo "devhub-mcp is not installed on this host" >&2; exit 127; }
fi
"#;

/// Reads a project's todos from the DevHub on `host` over SSH.
pub fn remote_load_todos(
    host: &str,
    key: &str,
    cancellation: &crate::CancellationToken,
) -> Result<Vec<TodoItem>, String> {
    let host = crate::validate_ssh_host(host)?;
    let script = format!(
        "{REMOTE_DEVHUB_MCP}\"$p\" --todos-get {}\n",
        crate::shell_quote(key)
    );
    let output = crate::remote::run_remote_scan_script(&host, &script, cancellation)?;
    serde_json::from_str(output.trim())
        .map_err(|error| format!("reading todos from {host}: {error}"))
}

/// Saves the todo panel's list to the DevHub on `host` over SSH, merged the
/// same way as a local save; returns the saved list.
pub fn remote_save_todos(
    host: &str,
    key: &str,
    items: &[TodoItem],
    known_ids: &std::collections::HashSet<String>,
    cancellation: &crate::CancellationToken,
) -> Result<Vec<TodoItem>, String> {
    let host = crate::validate_ssh_host(host)?;
    let payload = serde_json::to_string(&TodoSave {
        items: items.to_vec(),
        known_ids: known_ids.iter().cloned().collect(),
    })
    .map_err(|error| format!("serializing todos: {error}"))?;
    // One JSON line in a quoted here-document: nothing in it is expanded.
    let script = format!(
        "{REMOTE_DEVHUB_MCP}\"$p\" --todos-save {} <<'DEVHUB_TODOS_END'\n{payload}\nDEVHUB_TODOS_END\n",
        crate::shell_quote(key)
    );
    let output = crate::remote::run_remote_scan_script(&host, &script, cancellation)?;
    serde_json::from_str(output.trim()).map_err(|error| format!("saving todos on {host}: {error}"))
}

/// Loads (recovering a damaged file first), changes and saves the todo map,
/// holding the write lock from read to write.
fn mutate_todos<R>(
    path: &std::path::Path,
    change: impl FnOnce(&mut TodoMap) -> Result<R, String>,
) -> Result<PersistenceReport<R>, PersistenceFailure> {
    let load = load_todos_from_path_with_diagnostics(path)?;
    let mut result = None;
    crate::persistence::update_recoverable(path, |current| {
        let mut file = match current {
            None => TodoFile {
                version: TODOS_VERSION,
                projects: TodoMap::new(),
            },
            Some(raw) => {
                if let Ok(value) = toml::from_str::<toml::Value>(&raw) {
                    let existing_version = value
                        .get("version")
                        .and_then(toml::Value::as_integer)
                        .unwrap_or_default();
                    if existing_version > i64::from(TODOS_VERSION) {
                        return Err(format!(
                            "refusing to overwrite todos version {existing_version} at {}; this build supports version {TODOS_VERSION}",
                            path.display()
                        ));
                    }
                }
                toml::from_str::<TodoFile>(&raw)
                    .map_err(|error| format!("parsing {}: {error}", path.display()))?
            }
        };
        file.version = TODOS_VERSION;
        fill_missing_ids(&mut file.projects);
        result = Some(change(&mut file.projects)?);
        toml::to_string(&file)
            .map(String::into_bytes)
            .map_err(|error| format!("serializing todos: {error}"))
    })
    .map_err(|error| {
        error.into_failure(
            crate::persistence::PersistenceStore::Todos,
            PersistenceOperation::Write,
        )
    })?;
    Ok(PersistenceReport {
        value: result.expect("change ran before the write"),
        events: load.events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Project, ProjectSource, ProjectType};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture_project(name: &str, source: ProjectSource) -> Project {
        let mut project = Project {
            name: name.to_string(),
            path: PathBuf::from(format!(r"F:\fixtures\{name}")),
            source,
            project_type: ProjectType::Rust,
            has_git: false,
            git_remote: None,
            markers_found: vec!["Cargo.toml".to_string()],
            last_modified: None,
            search_key: String::new(),
            git_state: None,
        };
        project.refresh_search_key();
        project
    }

    #[test]
    fn todo_key_distinguishes_local_and_remote() {
        let local = fixture_project("alpha", ProjectSource::Local);
        let remote = fixture_project(
            "alpha",
            ProjectSource::Remote {
                name: "box".to_string(),
                host: "devbox".to_string(),
            },
        );
        let other_host = fixture_project(
            "alpha",
            ProjectSource::Remote {
                name: String::new(),
                host: "other".to_string(),
            },
        );

        let local_key = todo_key(&local);
        assert!(local_key.starts_with("local:"));
        assert!(todo_key(&remote).starts_with("ssh:devbox:"));
        assert_ne!(todo_key(&remote), local_key);
        assert_ne!(todo_key(&remote), todo_key(&other_host));
    }

    #[test]
    fn todos_roundtrip_through_toml() {
        let directory = test_directory("todos-roundtrip");
        let path = directory.join("todos.toml");
        let items = vec![TodoItem::new("wire the renderer"), {
            let mut item = TodoItem::new("done item");
            item.done = true;
            item
        }];

        save_project_todos_to_path(&path, "local:alpha", &items).unwrap();
        save_project_todos_to_path(&path, "ssh:box:beta", &[TodoItem::new("other project")])
            .unwrap();
        let loaded = load_todos_from_path_with_diagnostics(&path).unwrap();

        assert_eq!(loaded.value.len(), 2);
        assert_eq!(loaded.value["local:alpha"], items);
        assert_eq!(loaded.value["ssh:box:beta"].len(), 1);

        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn missing_file_loads_empty() {
        let directory = test_directory("todos-missing");
        let path = directory.join("todos.toml");

        let report = load_todos_from_path_with_diagnostics(&path).unwrap();

        assert!(report.value.is_empty());
        assert!(report.events.is_empty());
    }

    #[test]
    fn future_version_loads_empty_and_save_refuses() {
        let directory = test_directory("todos-future");
        let path = directory.join("todos.toml");
        std::fs::create_dir_all(&directory).unwrap();
        let future = b"version = 99\nprojects = {}\n";
        std::fs::write(&path, future).unwrap();

        assert!(load_todos_from_path_with_diagnostics(&path)
            .unwrap()
            .value
            .is_empty());
        let error =
            save_project_todos_to_path(&path, "local:alpha", &[TodoItem::new("x")]).unwrap_err();

        assert!(error
            .to_string()
            .contains("refusing to overwrite todos version 99"));
        assert_eq!(std::fs::read(&path).unwrap(), future);

        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn empty_items_remove_the_project_key() {
        let directory = test_directory("todos-remove");
        let path = directory.join("todos.toml");

        save_project_todos_to_path(&path, "local:alpha", &[TodoItem::new("x")]).unwrap();
        save_project_todos_to_path(&path, "local:alpha", &[]).unwrap();
        let loaded = load_todos_from_path_with_diagnostics(&path).unwrap();

        assert!(loaded.value.is_empty());

        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn malformed_live_is_restored_from_backup() {
        let directory = test_directory("todos-backup");
        let path = directory.join("todos.toml");
        std::fs::create_dir_all(&directory).unwrap();
        let backup_items = vec![TodoItem::new("last-known-good")];
        save_project_todos_to_path(&path, "local:alpha", &backup_items).unwrap();
        let backup = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path.with_extension("bak"), backup.as_bytes()).unwrap();
        std::fs::write(&path, b"this is not valid = [toml").unwrap();

        let report = load_todos_from_path_with_diagnostics(&path).unwrap();

        assert_eq!(
            report.events,
            [PersistenceEvent::Recovered {
                store: crate::persistence::PersistenceStore::Todos,
                source: PersistenceRecoverySource::Backup,
            }]
        );
        assert_eq!(report.value["local:alpha"], backup_items);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), backup);

        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn corrupt_live_without_backup_blocks_save() {
        let directory = test_directory("todos-corrupt");
        let path = directory.join("todos.toml");
        std::fs::create_dir_all(&directory).unwrap();
        let corrupt = b"this is not valid = [toml";
        std::fs::write(&path, corrupt).unwrap();

        let error =
            save_project_todos_to_path(&path, "local:alpha", &[TodoItem::new("x")]).unwrap_err();

        assert!(error.to_string().contains("parsing"));
        assert_eq!(std::fs::read(&path).unwrap(), corrupt);

        std::fs::remove_dir_all(directory).unwrap();
    }

    fn test_directory(label: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "devhub-gpui-{label}-{}-{unique}",
            std::process::id()
        ))
    }

    #[test]
    fn agents_add_and_update_todos_by_id_with_timestamps() {
        let path = test_path("add-update");
        let added =
            add_project_todo_to_path(&path, "repo:github.com/me/app", "  write docs ").unwrap();
        assert_eq!(added.text, "write docs");
        assert_eq!(added.id.len(), 8);
        assert!(added.created.is_some());

        let done = update_project_todo_to_path(
            &path,
            "repo:github.com/me/app",
            &added.id,
            None,
            Some(true),
        )
        .unwrap();
        assert!(done.done);
        assert!(done.done_at.is_some());
        let reopened = update_project_todo_to_path(
            &path,
            "repo:github.com/me/app",
            &added.id,
            Some("write better docs"),
            Some(false),
        )
        .unwrap();
        assert_eq!(reopened.text, "write better docs");
        assert_eq!(reopened.done_at, None);

        assert!(update_project_todo_to_path(
            &path,
            "repo:github.com/me/app",
            "nope",
            None,
            Some(true)
        )
        .is_err());
        assert!(add_project_todo_to_path(&path, "repo:github.com/me/app", "   ").is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn panel_saves_keep_items_an_agent_added_and_drop_removed_ones() {
        let path = test_path("merge");
        let key = "local:alpha";
        let first = add_project_todo_to_path(&path, key, "first").unwrap();
        let second = add_project_todo_to_path(&path, key, "second").unwrap();
        // The panel loaded both, then an agent added a third.
        let known: std::collections::HashSet<String> =
            [first.id.clone(), second.id.clone()].into_iter().collect();
        let agent = add_project_todo_to_path(&path, key, "from an agent").unwrap();

        // The user removes "second" in the panel and saves.
        let saved =
            save_project_todos_merged_to_path(&path, key, std::slice::from_ref(&first), &known)
                .unwrap()
                .value;
        let texts = saved
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(texts, ["first", "from an agent"]);
        assert!(saved.iter().any(|item| item.id == agent.id));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn items_saved_before_ids_get_stable_ids() {
        let path = test_path("legacy-ids");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "version = 1\n[[projects.\"local:alpha\"]]\ntext = \"old\"\ndone = false\n",
        )
        .unwrap();
        let first = load_todos_from_path_with_diagnostics(&path).unwrap().value;
        let again = load_todos_from_path_with_diagnostics(&path).unwrap().value;
        let id = &first["local:alpha"][0].id;
        assert_eq!(id.len(), 8);
        assert_eq!(id, &again["local:alpha"][0].id);
        let updated =
            update_project_todo_to_path(&path, "local:alpha", id, None, Some(true)).unwrap();
        assert!(updated.done);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn test_path(label: &str) -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::env::temp_dir()
            .join(format!(
                "devhub-core-todos-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ))
            .join("todos.toml")
    }

    #[test]
    fn folders_without_a_remote_are_keyed_by_machine_from_everywhere() {
        assert_eq!(machine_name_of_ssh_host("marchy@marchy"), "marchy");
        assert_eq!(machine_name_of_ssh_host("Datacenter"), "datacenter");
        assert_eq!(
            machine_name_of_ssh_host("me@box.tail1db465.ts.net:22"),
            "box"
        );

        let over_ssh = fixture_project(
            "notes",
            ProjectSource::Remote {
                name: "Marchy".into(),
                host: "marchy@marchy".into(),
            },
        );
        assert!(todo_store_key(&over_ssh).starts_with("folder:marchy:"));
        let mut repo = fixture_project("app", ProjectSource::Local);
        repo.git_remote = Some("git@github.com:me/app.git".into());
        assert_eq!(todo_store_key(&repo), "repo:github.com/me/app");
    }

    /// Runs against a real todo host: `DEVHUB_TODO_HOST=datacenter cargo test
    /// -p devhub-core -- --ignored todo_host`. Adds an item under a throwaway
    /// key, reads it back, deletes it as the panel does, and checks it is gone.
    #[test]
    #[ignore = "needs DEVHUB_TODO_HOST, an SSH host with devhub-mcp installed"]
    fn todo_host_round_trip_over_ssh() {
        let Ok(host) = std::env::var("DEVHUB_TODO_HOST") else {
            return;
        };
        let cancellation = crate::CancellationToken::new();
        let key = format!("folder:devhub-test:/round-trip-{}", std::process::id());
        let item = TodoItem::new("round trip");
        let none = std::collections::HashSet::new();
        let saved = remote_save_todos(
            &host,
            &key,
            std::slice::from_ref(&item),
            &none,
            &cancellation,
        )
        .expect("save on the todo host");
        assert_eq!(saved, std::slice::from_ref(&item));
        assert_eq!(
            remote_load_todos(&host, &key, &cancellation).unwrap(),
            std::slice::from_ref(&item)
        );
        let known = [item.id.clone()].into_iter().collect();
        let after = remote_save_todos(&host, &key, &[], &known, &cancellation).unwrap();
        assert!(after.is_empty());
        assert!(remote_load_todos(&host, &key, &cancellation)
            .unwrap()
            .is_empty());
    }
}
