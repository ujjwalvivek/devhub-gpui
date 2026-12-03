pub mod http;

use std::time::Instant;

use devhub_core::{
    append_activity, todo_key, tool_add_todo, tool_git_diff_cancellable, tool_git_log_cancellable,
    tool_git_status_cancellable, tool_list_projects_query, tool_list_todos,
    tool_list_tree_cancellable, tool_project_overview_cancellable, tool_read_file_cancellable,
    tool_search_content_cancellable, tool_update_todo, ActivityEntry, CancellationToken,
    CatalogQuery, Project, ToolContext,
};
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, ServerCapabilities, ServerInfo},
    schemars, tool, tool_handler, tool_router, ErrorData, ServerHandler,
};

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
struct ListQuery {
    /// "compact" (default): one line per repository. "full": every field of
    /// every copy.
    detail: Option<String>,
    /// Only repositories whose name, path, host, type or git remote (of any
    /// copy) contains this text, case-insensitive.
    query: Option<String>,
    /// Only repositories where some copy has uncommitted changes, unpushed
    /// commits, stashes or an unfinished merge or rebase.
    changed_only: Option<bool>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct AddTodo {
    project: String,
    /// The todo's text.
    text: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct UpdateTodo {
    project: String,
    /// The todo's id from list_todos.
    id: String,
    /// New text, if changing it.
    text: Option<String>,
    /// Mark done (true) or open again (false).
    done: Option<bool>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ProjectQuery {
    project: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct TreeQuery {
    project: String,
    max_depth: Option<usize>,
    show_hidden: Option<bool>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ReadQuery {
    project: String,
    path: String,
    start_line: Option<usize>,
    max_lines: Option<usize>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct SearchQuery {
    project: String,
    query: String,
    max_hits: Option<usize>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct DiffQuery {
    project: String,
    path: Option<String>,
    max_chars: Option<usize>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct LogQuery {
    project: String,
    skip: Option<usize>,
    count: Option<usize>,
}

#[derive(Clone)]
pub struct DevHubMcp;

#[tool_router]
impl DevHubMcp {
    #[tool(
        description = "List the DevHub catalog, one entry per repository. A repository found in several places (copies) is listed once, as its copy with the newest commit. Compact by default: id, name, source (local or SSH host), type, a one-line git state from the last scan (branch, ahead/behind, changed files, stashes, last commit, last fetch), copy count, ids of copies with local work, pinned, open todos. detail \"full\" adds path, remote, markers and every copy with its own git state and comparison to the main copy. Filter with query (text in any copy's name, path, host, type or remote) and changed_only. Answered from the local catalog cache; catalog_as_of (epoch seconds) stamps its freshness."
    )]
    async fn list_projects(
        &self,
        Parameters(query): Parameters<ListQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let catalog_query = CatalogQuery {
            full: query
                .detail
                .as_deref()
                .is_some_and(|detail| detail.trim().eq_ignore_ascii_case("full")),
            query: query.query,
            changed_only: query.changed_only.unwrap_or(false),
        };
        run(
            "list_projects",
            None,
            request_cancellation,
            move |context, _, _| Ok(tool_list_projects_query(context, &catalog_query)),
        )
        .await
    }

    #[tool(
        description = "Summarize one project: README excerpt, top-level layout, live git state, last commit, and the user's todos. Live bounded reads; SSH projects cost network round-trips (seconds)."
    )]
    async fn project_overview(
        &self,
        Parameters(query): Parameters<ProjectQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        run(
            "project_overview",
            Some(query.project),
            request_cancellation,
            move |context, project, cancellation| {
                let project = expect_project(project)?;
                tool_project_overview_cancellable(context, project, cancellation)
            },
        )
        .await
    }

    #[tool(
        description = "List the file tree of a project (gitignore-aware, bounded depth and entries). Local: instant. SSH: live remote read (network round-trip)."
    )]
    async fn list_tree(
        &self,
        Parameters(query): Parameters<TreeQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let depth = query.max_depth.unwrap_or(2);
        let hidden = query.show_hidden.unwrap_or(false);
        run(
            "list_tree",
            Some(query.project),
            request_cancellation,
            move |_, project, cancellation| {
                let project = expect_project(project)?;
                tool_list_tree_cancellable(project, depth, hidden, cancellation)
            },
        )
        .await
    }

    #[tool(
        description = "Read a line range of a text file; the result carries the absolute path and line range for editor navigation. Binary files are refused. Local: instant. SSH: live remote read (network round-trip)."
    )]
    async fn read_file(
        &self,
        Parameters(query): Parameters<ReadQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let start = query.start_line.unwrap_or(1);
        let lines = query.max_lines.unwrap_or(400);
        run(
            "read_file",
            Some(query.project),
            request_cancellation,
            move |_, project, cancellation| {
                let project = expect_project(project)?;
                tool_read_file_cancellable(project, &query.path, start, lines, cancellation)
            },
        )
        .await
    }

    #[tool(
        description = "Search project file contents (gitignore-aware, bounded matches with path, line, and preview). Local: instant. SSH: live remote search (network round-trip)."
    )]
    async fn search_content(
        &self,
        Parameters(query): Parameters<SearchQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let max_hits = query.max_hits.unwrap_or(50);
        run(
            "search_content",
            Some(query.project),
            request_cancellation,
            move |_, project, cancellation| {
                let project = expect_project(project)?;
                tool_search_content_cancellable(project, &query.query, max_hits, cancellation)
            },
        )
        .await
    }

    #[tool(
        description = "Live git status of a project: branch, upstream, ahead/behind, and changed files with line stats. Local: instant. SSH: network round-trip."
    )]
    async fn git_status(
        &self,
        Parameters(query): Parameters<ProjectQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        run(
            "git_status",
            Some(query.project),
            request_cancellation,
            move |_, project, cancellation| {
                let project = expect_project(project)?;
                tool_git_status_cancellable(project, cancellation)
            },
        )
        .await
    }

    #[tool(
        description = "Unified diffs for changed files in a project, optionally filtered by path substring (bounded file count and characters). Local: instant. SSH: network round-trip."
    )]
    async fn git_diff(
        &self,
        Parameters(query): Parameters<DiffQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let max_chars = query.max_chars.unwrap_or(60_000);
        run(
            "git_diff",
            Some(query.project),
            request_cancellation,
            move |_, project, cancellation| {
                let project = expect_project(project)?;
                tool_git_diff_cancellable(project, query.path.as_deref(), max_chars, cancellation)
            },
        )
        .await
    }

    #[tool(
        description = "Commit history page of a project: hash, author, date, message, refs, and changed-file summary. Local: instant. SSH: network round-trip."
    )]
    async fn git_log(
        &self,
        Parameters(query): Parameters<LogQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let skip = query.skip.unwrap_or(0);
        let count = query.count.unwrap_or(15);
        run(
            "git_log",
            Some(query.project),
            request_cancellation,
            move |_, project, cancellation| {
                let project = expect_project(project)?;
                tool_git_log_cancellable(project, skip, count, cancellation)
            },
        )
        .await
    }

    #[tool(
        description = "Add a todo to a project's DevHub list (shared by every copy of a repository; shown in DevHub's todo panel). Returns the new item with its id. Todos are never deleted through MCP: mark finished ones done with update_todo, so the list keeps a history of the work."
    )]
    async fn add_todo(
        &self,
        Parameters(query): Parameters<AddTodo>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let text = query.text;
        run(
            "add_todo",
            Some(query.project),
            request_cancellation,
            move |_, project, _| tool_add_todo(expect_project(project)?, &text),
        )
        .await
    }

    #[tool(
        description = "Update a todo in a project's DevHub list by id (from list_todos): change its text and/or mark it done or open. Done items keep when they were finished. Returns the updated item."
    )]
    async fn update_todo(
        &self,
        Parameters(query): Parameters<UpdateTodo>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let UpdateTodo {
            project,
            id,
            text,
            done,
        } = query;
        run(
            "update_todo",
            Some(project),
            request_cancellation,
            move |_, project, _| {
                tool_update_todo(expect_project(project)?, &id, text.as_deref(), done)
            },
        )
        .await
    }

    #[tool(
        description = "List the user's DevHub todo items for a project: id, text, done, when added and when finished. Shared by every copy of a repository. Instant, local."
    )]
    async fn list_todos(
        &self,
        Parameters(query): Parameters<ProjectQuery>,
        request_cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        run(
            "list_todos",
            Some(query.project),
            request_cancellation,
            move |context, project, _| {
                let project = expect_project(project)?;
                Ok(tool_list_todos(context, project))
            },
        )
        .await
    }
}

#[tool_handler]
impl ServerHandler for DevHubMcp {
    fn get_info(&self) -> ServerInfo {
        let mut info = ServerInfo::default();
        info.instructions = Some(
            "DevHub project intelligence. Every tool is read-only and bounded except \
             add_todo and update_todo, which only change DevHub's own todo list. \
             Call list_projects to discover the catalog, then pass a project name or path \
             to the other tools. A name picks a repository's main copy (newest commit); \
             pass a copy's id or path to read another copy. SSH-backed tools perform live remote reads and can take \
             seconds. File and search results include path and line references that editors \
             can open directly."
                .into(),
        );
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info.server_info.name = "devhub-mcp".into();
        info.server_info.title = Some("DevHub".into());
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info
    }
}

fn expect_project(project: Option<&Project>) -> Result<&Project, String> {
    project.ok_or_else(|| "missing project".to_string())
}

fn resolve_project<'a>(context: &'a ToolContext, query: &str) -> Result<&'a Project, String> {
    context.resolve(query).ok_or_else(|| {
        let lowered = query.trim().to_lowercase();
        let suggestions = context
            .projects
            .iter()
            .filter(|project| project.name.to_lowercase().contains(&lowered))
            .take(5)
            .map(todo_key)
            .collect::<Vec<_>>();
        if suggestions.is_empty() {
            format!("no project matches '{query}'; call list_projects to see the catalog")
        } else {
            format!(
                "no unique project matches '{query}'; did you mean: {}?",
                suggestions.join(", ")
            )
        }
    })
}

async fn run<T, F>(
    tool: &'static str,
    project_query: Option<String>,
    request_cancellation: tokio_util::sync::CancellationToken,
    work: F,
) -> Result<CallToolResult, ErrorData>
where
    T: serde::Serialize + Send + 'static,
    F: FnOnce(&ToolContext, Option<&Project>, &CancellationToken) -> Result<T, String>
        + Send
        + 'static,
{
    let cancellation = CancellationToken::new();
    let cancellation_bridge = cancellation.clone();
    let watcher = tokio::spawn(async move {
        request_cancellation.cancelled().await;
        cancellation_bridge.cancel();
    });
    let outcome = tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let mut activity_project = project_query.clone();
        let result = (|| {
            cancellation.check()?;
            let context = ToolContext::load()?;
            let resolved = match project_query.as_deref() {
                Some(query) => Some(resolve_project(&context, query)?),
                None => None,
            };
            if let Some(project) = resolved {
                activity_project = Some(todo_key(project));
            }
            work(&context, resolved, &cancellation)
        })();
        (started.elapsed(), activity_project, result)
    })
    .await;
    watcher.abort();
    let outcome = outcome
        .map_err(|error| ErrorData::internal_error(format!("tool task failed: {error}"), None))?;

    let (duration, project, result) = outcome;
    let entry = ActivityEntry::new(tool, project, result.is_ok(), duration.as_millis() as u64);
    let _ = append_activity(&match &result {
        Ok(_) => entry,
        Err(error) => entry.with_detail(error.clone()),
    });

    match result {
        Ok(value) => {
            let payload = serde_json::to_string_pretty(&value).map_err(|error| {
                ErrorData::internal_error(format!("serializing tool result: {error}"), None)
            })?;
            Ok(CallToolResult::success(vec![ContentBlock::text(payload)]))
        }
        Err(error) => Err(ErrorData::invalid_params(error, None)),
    }
}
