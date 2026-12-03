# DevHub 2.3.2

This update fixes the blank window on NVIDIA under Wayland. The 2.3.1 and 2.3.0 notes follow.

## Highlights

### 2.3.2

- On Linux with NVIDIA under Wayland, the window no longer stays blank and unclickable after opening: GPUI 0.2.2 presented only its first frame there until the window was resized, so the app maximizes and restores its window once, right after it opens. Set `DEVHUB_RESIZE_NUDGE=0` to turn this off, or `1` to use it on other GPUs.

### 2.3.1

- Todos shared across machines: set `todo_host` in `config.toml` to an SSH host (for example `"datacenter"`) and the app reads and saves its todos there, through that host's `devhub-mcp`. Loads and saves run in the background; an open panel re-checks every 10 seconds. Deleting stays possible from the app only, never through the MCP tools.
- Todos for folders without a git remote are keyed by machine name and path, so every machine names the same folder the same way.
- `DEVHUB_GUI_BACKEND=x11` starts the app on X11 (XWayland) instead of Wayland.

### 2.3.0

### Copies compared like GitHub branches

- Each copy that is not a repository's main copy is measured against it: `1 commit ahead of, 3 commits behind` the main copy, or `same commit as` it. Git counts in a repository that holds both commits (the main copy's first, then the copy's own), locally or in one SSH call per host. When neither holds the other's commit, the copy is reported as different without a count.
- Every git line says when the copy last fetched: `in sync with origin/main (fetched 14 days ago)`, so an old "in sync" is visible as old.
- The overview's copies panel shows the comparison first and marks copies that differ.

### Compact `list_projects`

- `list_projects` is compact by default: one entry per repository with id, name, source, type, one git line, copy count, copies with local work, pinned and open todos. About 27,000 characters for 92 repositories instead of about 70,000.
- `detail: "full"` returns every field and every copy, with each copy's comparison to the main copy (`vs_main`). `query` filters by text in any copy's name, path, host, type or remote; `changed_only` keeps repositories where some copy has uncommitted changes, unpushed commits, stashes or an unfinished merge or rebase.

### Todos from agents

- New MCP tools `add_todo` and `update_todo` (change text, mark done or open). There is no delete through MCP: finished items stay, marked done, as a history of the work.
- Todos have ids and keep when they were added and finished. A repository's todos are shared by all its copies.
- The todo panel picks up items added by agents while it is open, and saving from the panel never drops them.

### Fixes

- The terminal test runs a plain `/bin/sh`, so it no longer depends on the machine's shell and prompt.
- Saving settings, the catalog or todos waits briefly for a busy lock instead of failing at once when two writers meet.

### DevHub MCP Server (`devhub-mcp`)

An MCP server exposes your DevHub catalog as AI-editor tools. Every tool is read-only except `add_todo` and `update_todo`, which only change DevHub's todo list. The in-app server listens on `127.0.0.1:47821`, requires bearer authentication, and provides 11 tools:

| Tool               | Description                                                |
| ------------------ | ---------------------------------------------------------- |
| `list_projects`    | Catalog, one entry per repository; compact, full, filtered |
| `project_overview` | README, layout, git state, recent commit, todos            |
| `list_tree`        | Gitignore-aware file tree (depth/hidden controls)          |
| `read_file`        | Read line ranges of text files with editor-navigable paths |
| `search_content`   | Full-text search across project files                      |
| `git_status`       | Live branch, upstream, ahead/behind, changed-file stats    |
| `git_diff`         | Unified diffs, optionally filtered by path                 |
| `git_log`          | Commit history pages                                       |
| `list_todos`       | Per-project DevHub todo items with ids and dates           |
| `add_todo`         | Add a todo to a project's list                             |
| `update_todo`      | Change a todo's text or mark it done or open, by id        |

#### How to Use

There are two ways to connect DevHub to your editor:

**Option A: Standalone (stdio)**: use the installed MCP executable, or build it with `cargo build --release -p devhub-mcp`, and add it to Zed's `context_servers` settings:

```json
{
  "context_servers": {
    "devhub-mcp": {
      "command": "/path/to/devhub-mcp",
      "args": [],
      "env": {}
    }
  }
}
```

Packaged stdio commands are:

- Windows: `C:\Users\<you>\AppData\Local\Programs\DevHub\devhub-mcp.exe`
- Linux: `/path/to/DevHub-2.3.2-x86_64.AppImage` with
  `"args": ["--mcp-stdio"]`
- macOS: `/Applications/DevHub MCP.app/Contents/MacOS/devhub-mcp`

**Option B: DevHub HTTP (Streamable HTTP)**: toggle the MCP switch inside the DevHub desktop app, then point your editor to the running server:

```json
{
  "context_servers": {
    "devhub-mcp": {
      "url": "http://127.0.0.1:47821/mcp",
      "headers": {
        "Authorization": "Bearer <token-from-devhub-settings>"
      }
    }
  }
}
```

**Option C: Headless HTTP (service)**: run the same server without the window, for example as a systemd user service:

```ini
[Unit]
Description=DevHub MCP over HTTP
After=network-online.target

[Service]
ExecStart=/path/to/DevHub-2.3.2-x86_64.AppImage --mcp-http
Restart=on-failure
RestartSec=10

[Install]
WantedBy=default.target
```

It uses the port and token from DevHub's settings, so clients configured for Option B keep working. Leave the in-app switch off while the service runs.

DevHub generates a 256-bit HTTP token on first start. Copy or regenerate it from Settings. For tailnet access, run `tailscale serve --bg http://127.0.0.1:47821`, use the resulting HTTPS URL ending in `/mcp`, and send the same bearer header. Reverse-proxy Host headers are accepted; direct LAN binding is intentionally disabled. HTTP tool calls use stateless Streamable HTTP JSON responses, avoiding long-lived MCP sessions through the proxy.

### Todo List

Per-repository todos in the todo panel and through MCP (`list_todos`, `add_todo`, `update_todo`). Items are never deleted through MCP; finished ones are marked done with the time.

## Artifacts

- Windows x64: `DevHub-Setup-2.3.2-x64.exe`
- Linux x64: `DevHub-2.3.2-x86_64.AppImage`
- macOS Apple Silicon: `DevHub-2.3.2-arm64.dmg`

Every package contains both executable identities, `README.md`, `RELEASE.md`, and `LICENSE`. Platform integration remains native and small:

- The Windows installer installs both `.exe` files, each with the DevHub PE icon, plus Start menu and optional desktop shortcuts for the GUI.
- The Linux AppImage is the visible branded file and includes both ELF executables, XDG desktop metadata, and `.DirIcon`. Pass `--mcp-stdio` to dispatch directly to the companion server.
- The macOS disk image contains `DevHub.app` and `DevHub MCP.app`, both with matching ICNS resources. The latter exposes the stdio executable inside its normal app-bundle path.

Raw Linux ELF and macOS Mach-O files do not embed file-manager icon resources. Branding belongs to the AppImage, desktop entry, and `.app` bundle rather than to an extracted internal command file.

SHA-256 hashes are published in `checksums.txt`.

## Requirements

- Git for repository workflows.
- OpenSSH configuration and key-based authentication for SSH projects.
- A POSIX remote environment with standard command-line tools, or a Windows SSH host with Git for Windows installed.
- Linux requires a glibc-based system and a Vulkan-capable desktop stack.
- Release automation supports Authenticode signing on Windows and Developer ID signing plus notarization on macOS when maintainer credentials are configured. Otherwise Windows artifacts are unsigned and macOS bundles use ad hoc signing.

Maintainers configure Windows signing with the `WINDOWS_CERTIFICATE_BASE64` and
`WINDOWS_CERTIFICATE_PASSWORD` repository secrets. macOS uses
`MACOS_CERTIFICATE_BASE64`, `MACOS_CERTIFICATE_PASSWORD`, `APPLE_ID`,
`APPLE_TEAM_ID`, and `APPLE_APP_PASSWORD`.

Before running a package, compare its SHA-256 hash with `checksums.txt`.
