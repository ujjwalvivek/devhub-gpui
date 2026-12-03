mod activity;
mod cache;
mod cancellation;
mod config;
mod copies;
mod discovery;
mod git;
mod persistence;
mod remote;
mod repo_state;
mod ssh;
mod todos;
mod tools;
mod workspace;

pub use activity::{activity_log_path, append_activity, read_recent_activity, ActivityEntry};
pub use cache::{
    cache_path, load_projects, load_projects_with_diagnostics, save_projects,
    save_projects_with_diagnostics,
};
pub use cancellation::{CancellationToken, OPERATION_CANCELLED};
pub use config::{
    generate_mcp_auth_token, normalize_ssh_host, AppearanceMode, Config, ProjectLocator,
    RemoteHostConfig, ThemeId,
};
pub use copies::{compare_copies, group_copies, group_of_each, CopyGroup};
pub use discovery::{
    scan_directories, scan_directories_cancellable, sort_projects, Project, ProjectSource,
    ProjectType,
};
pub use git::{
    git_branches_cancellable, git_commit_cancellable, git_commit_diff_cancellable,
    git_diff_cancellable, git_discard_cancellable, git_fetch_cancellable, git_log_cancellable,
    git_push_cancellable, git_remote_to_github_url, git_stage_all_cancellable,
    git_stage_cancellable, git_status, git_status_cancellable, git_status_summary_cancellable,
    git_switch_branch_cancellable, git_unstage_all_cancellable, git_unstage_cancellable,
    CommitEntry, CommitFileChange, GitBranch, GitDiffKind, GitError, GitErrorKind, GitFileChange,
    GitLineStats, GitOperationResult, GitStatus, HISTORY_PAGE_SIZE,
};
pub use persistence::{
    PersistenceEvent, PersistenceFailure, PersistenceOperation, PersistenceRecoverySource,
    PersistenceReport, PersistenceStore,
};
pub use remote::{
    check_ssh_connection, check_ssh_connection_cancellable, encode_powershell_command,
    is_windows_remote_path, list_remote_subdirs, list_remote_subdirs_cancellable,
    open_project_in_zed, powershell_quote, scan_remote_host, scan_remote_host_cancellable,
    shell_quote, validate_remote_path, validate_ssh_host, zed_ssh_uri, DirectoryEntry,
};
pub use repo_state::{
    relative_age, retain_owned_projects, CopyComparison, GitState, RemoteIdentity,
};
pub use todos::{
    add_project_todo, load_project_todos, load_todos, remote_load_todos, remote_save_todos,
    save_project_todos, save_project_todos_merged, todo_key, todo_store_key, todos_path,
    update_project_todo, TodoItem, TodoMap, TodoSave,
};
pub use tools::{
    tool_add_todo, tool_git_diff, tool_git_diff_cancellable, tool_git_log,
    tool_git_log_cancellable, tool_git_status, tool_git_status_cancellable, tool_list_projects,
    tool_list_projects_query, tool_list_todos, tool_list_tree, tool_list_tree_cancellable,
    tool_project_overview, tool_project_overview_cancellable, tool_read_file,
    tool_read_file_cancellable, tool_search_content, tool_search_content_cancellable,
    tool_update_todo, CatalogListing, CatalogQuery, CommitSummary, CompactCatalog, CompactProject,
    FileContent, GitDiffResult, GitLogResult, GitOverview, GitStatusResult, ProjectCatalog,
    ProjectOverview, ProjectSummary, ProjectTree, SearchMatch, SearchResults, StatusChange,
    ToolContext, TreeEntry,
};
pub use workspace::{
    list_local_subdirs, list_project_tree, list_project_tree_cancellable, list_tree,
    list_tree_cancellable, local_roots, read_file, read_project_file,
    read_project_file_cancellable, read_project_readme, read_project_readme_cancellable,
    read_readme, search_content, search_content_cancellable, search_project_content,
    search_project_content_cancellable, FileEntry, SearchHit, TreeListing,
};
