use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::CancellationToken;

const MARKERS: &[(&str, ProjectType)] = &[
    ("Cargo.toml", ProjectType::Rust),
    ("package.json", ProjectType::Node),
    ("go.mod", ProjectType::Go),
    ("pyproject.toml", ProjectType::Python),
    ("requirements.txt", ProjectType::Python),
    ("Makefile", ProjectType::Make),
    ("CMakeLists.txt", ProjectType::CMake),
    ("*.asm", ProjectType::Assembly),
    ("*.sln", ProjectType::DotNet),
    ("*.csproj", ProjectType::DotNet),
    ("build.gradle", ProjectType::Java),
    ("pom.xml", ProjectType::Java),
    ("pubspec.yaml", ProjectType::Dart),
    (".git", ProjectType::Unknown),
    ("*.html", ProjectType::Unknown),
    ("*.js", ProjectType::Unknown),
    ("*.css", ProjectType::Unknown),
    ("*.ts", ProjectType::Unknown),
    ("*.tsx", ProjectType::Unknown),
    ("*.jsx", ProjectType::Unknown),
    ("*.py", ProjectType::Unknown),
    ("*.rb", ProjectType::Unknown),
    ("*.php", ProjectType::Unknown),
    ("*.swift", ProjectType::Unknown),
    ("*.kt", ProjectType::Unknown),
    ("*.dart", ProjectType::Unknown),
    ("*.vue", ProjectType::Unknown),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectType {
    Rust,
    Node,
    Go,
    Python,
    Make,
    CMake,
    Assembly,
    DotNet,
    Java,
    Dart,
    Unknown,
}

impl ProjectType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Node => "Node",
            Self::Go => "Go",
            Self::Python => "Python",
            Self::Make => "Make",
            Self::CMake => "CMake",
            Self::Assembly => "ASM",
            Self::DotNet => ".NET",
            Self::Java => "Java",
            Self::Dart => "Dart",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectSource {
    #[default]
    Local,
    Remote {
        name: String,
        host: String,
    },
}

impl ProjectSource {
    pub fn label(&self) -> &str {
        match self {
            Self::Local => "local",
            Self::Remote { name, host } => {
                if name.is_empty() {
                    host
                } else {
                    name
                }
            }
        }
    }

    pub fn host(&self) -> Option<&str> {
        match self {
            Self::Local => None,
            Self::Remote { host, .. } => Some(host),
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Remote { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub path: PathBuf,
    pub source: ProjectSource,
    pub project_type: ProjectType,
    pub has_git: bool,
    pub git_remote: Option<String>,
    pub markers_found: Vec<String>,
    pub last_modified: Option<u64>,
    pub search_key: String,
    /// Git state at scan time; `None` for folders that are not repositories
    /// and for catalogs written before DevHub recorded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_state: Option<crate::GitState>,
}

impl Project {
    pub fn refresh_search_key(&mut self) {
        self.search_key = format!(
            "{} {} {} {} {}",
            self.name,
            self.path.display(),
            self.source.label(),
            self.project_type.label(),
            self.git_remote.as_deref().unwrap_or_default()
        )
        .to_lowercase();
    }
}

pub fn scan_directories(dirs: &[PathBuf], max_depth: usize) -> Vec<Project> {
    scan_directories_inner(dirs, max_depth, None).unwrap_or_default()
}

pub fn scan_directories_cancellable(
    dirs: &[PathBuf],
    max_depth: usize,
    cancellation: &CancellationToken,
) -> Result<Vec<Project>, String> {
    scan_directories_inner(dirs, max_depth, Some(cancellation))
}

fn scan_directories_inner(
    dirs: &[PathBuf],
    max_depth: usize,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<Project>, String> {
    let mut projects = Vec::new();
    let mut seen = HashSet::new();

    for dir in dirs {
        check_cancelled(cancellation)?;
        if dir.exists() {
            scan_root(dir, max_depth, &mut projects, &mut seen, cancellation)?;
        }
    }

    crate::repo_state::fill_local_git_states(&mut projects, cancellation)?;
    sort_projects(&mut projects);
    Ok(projects)
}

pub fn sort_projects(projects: &mut [Project]) {
    projects.sort_by_cached_key(|project| {
        (
            project.source.label().to_lowercase(),
            project.name.to_lowercase(),
            project.path.to_string_lossy().to_lowercase(),
        )
    });
}

/// A root with a build marker is one project. A root that is only a git repo
/// (a repo of repos, a notes repo) is listed and searched inside. Below the
/// root, the first folder with a marker is a project and nothing inside it is
/// listed. Ignore rules come from repos inside the root only, so a repo above
/// the root cannot hide what the root holds.
fn scan_root(
    root: &Path,
    max_depth: usize,
    projects: &mut Vec<Project>,
    seen: &mut HashSet<PathBuf>,
    cancellation: Option<&CancellationToken>,
) -> Result<(), String> {
    check_cancelled(cancellation)?;
    let count_before = projects.len();
    if let Some(project) = detect_project(root) {
        let only_git = project.markers_found.iter().all(|marker| marker == ".git");
        insert_project(project, projects, seen);
        if !only_git {
            return Ok(());
        }
    }

    // Folders found to be projects. The walk reads a folder's contents only
    // after yielding it, so the filter can prune inside a project it just saw.
    let found: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let filter_found = Arc::clone(&found);
    let walker = ignore::WalkBuilder::new(root)
        .max_depth(Some(max_depth.max(1)))
        .hidden(true)
        .parents(false)
        .git_ignore(true)
        .git_global(true)
        .sort_by_file_name(|left, right| left.cmp(right))
        .filter_entry(move |entry| {
            let found = filter_found
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            !found
                .iter()
                .any(|project| entry.path().starts_with(project))
        })
        .build();

    for entry in walker.flatten() {
        check_cancelled(cancellation)?;
        let path = entry.path();
        if path == root || !entry.file_type().is_some_and(|kind| kind.is_dir()) {
            continue;
        }
        let mut found = found.lock().unwrap_or_else(|poison| poison.into_inner());
        if found.iter().any(|project| path.starts_with(project)) {
            continue;
        }
        if let Some(project) = detect_project(path) {
            found.push(path.to_path_buf());
            insert_project(project, projects, seen);
        }
    }

    if projects.len() == count_before {
        insert_project(
            build_local_project(root, ProjectType::Unknown, Vec::new()),
            projects,
            seen,
        );
    }
    Ok(())
}

fn detect_project(dir: &Path) -> Option<Project> {
    let mut markers_found = Vec::new();
    let mut project_type = ProjectType::Unknown;
    scan_markers_in_dir(dir, &mut markers_found, &mut project_type);
    if markers_found.is_empty() {
        return None;
    }
    if project_type == ProjectType::Unknown {
        project_type = type_from_subfolders(dir);
    }
    Some(build_local_project(dir, project_type, markers_found))
}

/// The type of a project whose build file sits one folder down (a Go
/// `backend/go.mod`), so the project keeps a useful label without its
/// subfolders becoming entries of their own.
fn type_from_subfolders(dir: &Path) -> ProjectType {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return ProjectType::Unknown;
    };
    let mut subfolders = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        })
        .collect::<Vec<_>>();
    subfolders.sort();
    for subfolder in subfolders {
        for (marker, marker_type) in MARKERS {
            if *marker_type != ProjectType::Unknown
                && !marker.starts_with('*')
                && subfolder.join(marker).exists()
            {
                return *marker_type;
            }
        }
    }
    ProjectType::Unknown
}

fn check_cancelled(cancellation: Option<&CancellationToken>) -> Result<(), String> {
    cancellation.map_or(Ok(()), CancellationToken::check)
}

fn build_local_project(
    dir: &Path,
    project_type: ProjectType,
    markers_found: Vec<String>,
) -> Project {
    let has_git = dir.join(".git").exists();
    let git_remote = has_git.then(|| read_git_remote(dir)).flatten();
    let name = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned());
    let last_modified = dir
        .metadata()
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(system_time_to_unix);

    let mut project = Project {
        name,
        path: dir.to_path_buf(),
        source: ProjectSource::Local,
        project_type,
        has_git,
        git_remote,
        markers_found,
        last_modified,
        search_key: String::new(),
        git_state: None,
    };
    project.refresh_search_key();
    project
}

fn insert_project(project: Project, projects: &mut Vec<Project>, seen: &mut HashSet<PathBuf>) {
    let canonical = project
        .path
        .canonicalize()
        .unwrap_or_else(|_| project.path.clone());
    if seen.insert(canonical) {
        projects.push(project);
    }
}

fn scan_markers_in_dir(
    dir: &Path,
    markers_found: &mut Vec<String>,
    project_type: &mut ProjectType,
) {
    for (marker, marker_type) in MARKERS {
        let found = marker
            .strip_prefix('*')
            .map(|extension| has_file_with_ext(dir, extension))
            .unwrap_or_else(|| dir.join(marker).exists());

        if found {
            if !markers_found.iter().any(|seen| seen == marker) {
                markers_found.push((*marker).to_string());
            }
            if *project_type == ProjectType::Unknown {
                *project_type = *marker_type;
            }
        }
    }
}

fn has_file_with_ext(dir: &Path, extension: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let expected = extension.strip_prefix('.').unwrap_or(extension);
    entries.flatten().any(|entry| {
        entry
            .path()
            .extension()
            .is_some_and(|actual| actual.eq_ignore_ascii_case(expected))
    })
}

fn read_git_remote(dir: &Path) -> Option<String> {
    let content = std::fs::read_to_string(dir.join(".git").join("config")).ok()?;
    let mut in_origin = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_origin = trimmed.contains("remote") && trimmed.contains("origin");
        } else if in_origin && trimmed.starts_with("url") {
            if let Some((_, url)) = trimmed.split_once('=') {
                return Some(url.trim().to_string());
            }
        }
    }
    None
}

fn system_time_to_unix(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            let id = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("devhub-core-{label}-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).expect("create test directory");
            Self { path }
        }

        fn create_dir(&self, relative: &str) -> PathBuf {
            let path = self.path.join(relative);
            fs::create_dir_all(&path).expect("create nested test directory");
            path
        }

        fn write(&self, relative: &str, contents: &str) {
            let path = self.path.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create test file parent");
            }
            fs::write(path, contents).expect("write test file");
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn detects_root_project_and_reads_git_metadata_without_git_process() {
        let root = TestDir::new("root-rust");
        root.write("Cargo.toml", "[package]\nname = \"fixture\"\n");
        root.write(
            ".git/config",
            "[remote \"origin\"]\n    url = https://example.com/fixture.git\n",
        );

        let projects = scan_directories(std::slice::from_ref(&root.path), 3);

        assert_eq!(projects.len(), 1);
        let project = &projects[0];
        assert_eq!(project.project_type, ProjectType::Rust);
        assert_eq!(project.markers_found, ["Cargo.toml", ".git"]);
        assert!(project.has_git);
        assert_eq!(
            project.git_remote.as_deref(),
            Some("https://example.com/fixture.git")
        );
        assert!(project.search_key.contains("rust"));
    }

    #[test]
    fn finds_and_sorts_child_projects_without_synthetic_parent() {
        let root = TestDir::new("children");
        root.create_dir("zeta");
        root.create_dir("alpha");
        root.write("zeta/package.json", "{}");
        root.write("alpha/Cargo.toml", "[package]\nname = \"alpha\"\n");

        let projects = scan_directories(std::slice::from_ref(&root.path), 2);

        assert_eq!(projects.len(), 2);
        assert_eq!(projects[0].name, "alpha");
        assert_eq!(projects[1].name, "zeta");
        assert!(projects.iter().all(|project| project.path != root.path));
    }

    #[test]
    fn deduplicates_repeated_roots_and_detects_case_insensitive_extensions() {
        let root = TestDir::new("assembly");
        root.write("main.ASM", "mov ax, bx");

        let projects = scan_directories(&[root.path.clone(), root.path.clone()], 1);

        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].project_type, ProjectType::Assembly);
        assert_eq!(projects[0].markers_found, ["*.asm"]);
    }

    #[test]
    fn skips_missing_roots() {
        let missing = std::env::temp_dir().join(format!(
            "devhub-core-missing-{}-{}",
            std::process::id(),
            NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed)
        ));

        assert!(scan_directories(&[missing], 2).is_empty());
    }

    #[test]
    fn cancelled_scan_stops_before_filesystem_discovery() {
        let token = CancellationToken::new();
        token.cancel();

        let error =
            scan_directories_cancellable(&[PathBuf::from("missing")], 2, &token).unwrap_err();

        assert_eq!(error, crate::OPERATION_CANCELLED);
    }

    #[test]
    fn detects_project_with_only_git_directory() {
        let root = TestDir::new("only-git");
        let project_dir = root.create_dir("my-web-app");
        fs::create_dir_all(project_dir.join(".git")).expect("create .git");
        root.write(
            "my-web-app/.git/config",
            "[remote \"origin\"]\n    url = https://example.com/web-app.git\n",
        );

        let projects = scan_directories(std::slice::from_ref(&root.path), 3);

        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "my-web-app");
        assert_eq!(projects[0].project_type, ProjectType::Unknown);
        assert!(projects[0].has_git);
        assert!(projects[0].markers_found.contains(&".git".to_string()));
        assert_eq!(
            projects[0].git_remote.as_deref(),
            Some("https://example.com/web-app.git")
        );
    }

    #[test]
    fn detects_project_with_only_code_file_extensions() {
        let root = TestDir::new("code-files");
        let project_dir = root.create_dir("my-site");
        fs::write(project_dir.join("index.html"), "<html></html>").expect("write index.html");
        fs::write(project_dir.join("style.css"), "body {}").expect("write style.css");

        let projects = scan_directories(std::slice::from_ref(&root.path), 3);

        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "my-site");
        assert_eq!(projects[0].project_type, ProjectType::Unknown);
        assert!(!projects[0].has_git);
        assert!(projects[0].markers_found.contains(&"*.html".to_string()));
        assert!(projects[0].markers_found.contains(&"*.css".to_string()));
    }

    #[test]
    fn detects_project_with_only_python_files() {
        let root = TestDir::new("python-files");
        let project_dir = root.create_dir("pyscript");
        fs::write(project_dir.join("main.py"), "print('hello')").expect("write main.py");

        let projects = scan_directories(std::slice::from_ref(&root.path), 3);

        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "pyscript");
        assert_eq!(projects[0].project_type, ProjectType::Unknown);
        assert!(projects[0].markers_found.contains(&"*.py".to_string()));
    }

    fn names(projects: &[Project]) -> Vec<&str> {
        projects
            .iter()
            .map(|project| project.name.as_str())
            .collect()
    }

    #[test]
    fn stops_at_the_first_project_folder() {
        let root = TestDir::new("workspace");
        root.write("ws/Cargo.toml", "[workspace]\n");
        root.write("ws/crates/core/Cargo.toml", "[package]\n");
        root.write("ws/web/package.json", "{}");

        let projects = scan_directories(std::slice::from_ref(&root.path), 4);

        assert_eq!(names(&projects), ["ws"]);
    }

    #[test]
    fn searches_inside_plain_folders_and_git_only_roots() {
        let root = TestDir::new("repo-of-folders");
        root.write(".git/config", "");
        root.write("notes.md", "");
        root.write("claude.proj/tool/Cargo.toml", "[package]\n");
        root.write("claude.proj/tool/sub/package.json", "{}");

        let projects = scan_directories(std::slice::from_ref(&root.path), 2);

        let root_name = root
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut expected = vec![root_name.as_str(), "tool"];
        expected.sort_by_key(|name| name.to_lowercase());
        assert_eq!(names(&projects), expected);
    }

    #[test]
    fn a_repo_above_a_root_does_not_hide_it() {
        let root = TestDir::new("ignored-engine");
        root.write(".git/config", "");
        root.write(".gitignore", "engine/\n");
        root.write("engine/game/.git/config", "");
        root.write("engine/game/game/Cargo.toml", "[package]\n");
        root.write("app/package.json", "{}");
        let engine = root.path.join("engine");

        let alone = scan_directories(std::slice::from_ref(&root.path), 3);
        assert!(!names(&alone).contains(&"game"));

        let both = scan_directories(&[root.path.clone(), engine], 3);
        let found = names(&both);
        assert!(found.contains(&"game"));
        assert!(found.contains(&"app"));
        assert_eq!(found.iter().filter(|name| **name == "game").count(), 1);
    }

    #[test]
    fn detects_flutter_projects() {
        let root = TestDir::new("flutter");
        root.write("dash/pubspec.yaml", "name: dash\n");
        root.write("dash/linux/CMakeLists.txt", "");

        let projects = scan_directories(std::slice::from_ref(&root.path), 3);

        assert_eq!(names(&projects), ["dash"]);
        assert_eq!(projects[0].project_type, ProjectType::Dart);
    }

    #[test]
    fn takes_the_type_from_a_subfolder_without_listing_it() {
        let root = TestDir::new("subfolder-type");
        root.write("app/.git/config", "");
        root.write("app/backend/go.mod", "module app\n");

        let projects = scan_directories(std::slice::from_ref(&root.path), 3);

        assert_eq!(names(&projects), ["app"]);
        assert_eq!(projects[0].project_type, ProjectType::Go);
    }
}
