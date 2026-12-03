# DevHub 2.2.0

This update cleans up the project list: each repository appears once, other people's repositories can be left out, and every repository shows its git state.

## Highlights

### One entry per repository

- Copies of the same repository (same git remote, whether cloned over https, http or ssh) are listed once. The copy with the newest commit is the main one; the overview lists every copy with its own git state, and clicking one opens it.
- `preferred_sources` in `config.toml` breaks ties between copies with the same newest commit: `local`, an SSH host's name, or a folder whose copies win, first listed first. Without it local copies come first. After that, a copy without uncommitted changes wins over one with old changes.
- MCP: `list_projects` returns one entry per repository with the other copies under `copies`. A project name resolves to the main copy; a copy's id or path reads that copy.

### Git state in the list

- Every scan records each repository's branch, upstream, commits ahead and behind, changed files (staged, unstaged, untracked, conflicted), stashes, a merge, rebase, cherry-pick, revert or bisect in progress, and the last commit time. SSH hosts are read in the same scan, without one connection per repository.
- The project list marks changed files, ahead and behind, conflicts and detached HEADs; the overview shows a one-line summary. `list_projects` carries the same line as `git`. Ahead and behind compare with each copy's last fetch.

### Open in hx

- A titlebar button opens the project in hx (Helix) in a new terminal window. Local projects start in the project folder; SSH projects run `ssh -t` to the host and start hx there in a login shell. The terminal is `terminal` from `config.toml`, else `$TERMINAL`, else the first of Ghostty, kitty, WezTerm, foot, Alacritty, Konsole, GNOME Terminal, Xfce Terminal or xterm on PATH.

### List, pickers and badges

- Project rows show the name, then badges for git state, copies and type in fixed columns. The project picker shows the same badges with each repository's host and path; the branch picker lists the current branch first, then by latest commit, with upstream state (ahead, behind, gone, local), commit age and the last commit's subject.
- Long names and paths end in an ellipsis instead of being cut off.

### Only your repositories

- `remote_owners` in `config.toml` lists the remote owners to show; clones of other people's projects are left out, and folders without a remote always stay.

### Scanner fixes

- A repository above a scan root no longer hides it: a root inside a parent repository's ignored folder (for example `~/Projects/_Engine` when `~/Projects` ignores `_Engine/`) used to lose every repository in it while their subfolders were listed.
- SSH scans stop at the first project folder, as local scans do, so a workspace no longer turns into one entry per crate or package.
- A root that is only a git repository is listed and searched inside; overlapping roots no longer list a folder twice.
- New markers: `pubspec.yaml` (Dart and Flutter) and `*.csproj` (.NET). A repository whose build file sits one folder down takes its type from it.

### DevHub MCP Server (`devhub-mcp`)

A read-only MCP server exposes your DevHub catalog as AI-editor tools. The in-app server listens on `127.0.0.1:47821`, requires bearer authentication, and provides 9 tools:

| Tool               | Description                                                |
| ------------------ | ---------------------------------------------------------- |
| `list_projects`    | Catalog of all projects with metadata                      |
| `project_overview` | README, layout, git state, recent commit, todos            |
| `list_tree`        | Gitignore-aware file tree (depth/hidden controls)          |
| `read_file`        | Read line ranges of text files with editor-navigable paths |
| `search_content`   | Full-text search across project files                      |
| `git_status`       | Live branch, upstream, ahead/behind, changed-file stats    |
| `git_diff`         | Unified diffs, optionally filtered by path                 |
| `git_log`          | Commit history pages                                       |
| `list_todos`       | Per-project DevHub todo items                              |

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
- Linux: `/path/to/DevHub-2.2.0-x86_64.AppImage` with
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
ExecStart=/path/to/DevHub-2.2.0-x86_64.AppImage --mcp-http
Restart=on-failure
RestartSec=10

[Install]
WantedBy=default.target
```

It uses the port and token from DevHub's settings, so clients configured for Option B keep working. Leave the in-app switch off while the service runs.

DevHub generates a 256-bit HTTP token on first start. Copy or regenerate it from Settings. For tailnet access, run `tailscale serve --bg http://127.0.0.1:47821`, use the resulting HTTPS URL ending in `/mcp`, and send the same bearer header. Reverse-proxy Host headers are accepted; direct LAN binding is intentionally disabled. HTTP tool calls use stateless Streamable HTTP JSON responses, avoiding long-lived MCP sessions through the proxy.

### Todo List

Lightweight per-project todo tracking accessible via `devhub-mcp list_todos` and the in-editor todo panel.

## Artifacts

- Windows x64: `DevHub-Setup-2.2.0-x64.exe`
- Linux x64: `DevHub-2.2.0-x86_64.AppImage`
- macOS Apple Silicon: `DevHub-2.2.0-arm64.dmg`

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
