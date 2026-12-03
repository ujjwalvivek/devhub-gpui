//! Open a project in hx (Helix) in a new terminal window. Local projects start
//! hx in the project folder; SSH projects run it on the host through
//! `ssh -t`, in a login shell so the host's PATH applies.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use devhub_core::{
    is_windows_remote_path, shell_quote, validate_remote_path, validate_ssh_host, Project,
    ProjectSource,
};

/// Terminals DevHub knows how to start with a working folder and a command,
/// tried in this order when none is configured.
const KNOWN_TERMINALS: &[&str] = &[
    "ghostty",
    "kitty",
    "wezterm",
    "foot",
    "alacritty",
    "konsole",
    "gnome-terminal",
    "xfce4-terminal",
    "xterm",
    "wt",
];

/// A program and its arguments, ready to spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HxLaunch {
    pub program: String,
    pub args: Vec<String>,
    /// Working folder for the terminal process itself (local projects).
    pub cwd: Option<PathBuf>,
}

/// Picks the terminal: `preferred` (config), then `$TERMINAL`, then the first
/// known terminal on PATH. Only terminals DevHub knows the arguments of count.
pub fn find_terminal(preferred: Option<&str>) -> Result<String, String> {
    let from_env = std::env::var("TERMINAL").ok();
    let candidates = preferred
        .into_iter()
        .chain(from_env.as_deref())
        .map(terminal_name)
        .chain(KNOWN_TERMINALS.iter().copied().map(str::to_string));
    for name in candidates {
        if KNOWN_TERMINALS.contains(&name.as_str()) && on_path(&name) {
            return Ok(name);
        }
    }
    Err(format!(
        "No supported terminal found; install one of {} or set `terminal` in config.toml",
        KNOWN_TERMINALS.join(", ")
    ))
}

/// The command line that opens `project` in hx inside `terminal`.
pub fn hx_launch(project: &Project, terminal: &str) -> Result<HxLaunch, String> {
    let (command, cwd) = match &project.source {
        ProjectSource::Local => (
            vec!["hx".to_string(), ".".to_string()],
            Some(project.path.clone()),
        ),
        ProjectSource::Remote { host, .. } => {
            let host = validate_ssh_host(host)?;
            let path = validate_remote_path(&project.path.to_string_lossy())?;
            if is_windows_remote_path(&path) {
                return Err("hx over SSH needs a POSIX host".into());
            }
            let script = format!(
                "cd -- {} && exec \"${{SHELL:-/bin/sh}}\" -lc 'hx .'",
                shell_quote(&path)
            );
            (vec!["ssh".into(), "-t".into(), host, script], None)
        }
    };
    let dir = cwd.as_ref().map(|path| path.to_string_lossy().into_owned());
    let mut args: Vec<String> = Vec::new();
    match terminal {
        "ghostty" => {
            args.extend(dir.map(|dir| format!("--working-directory={dir}")));
            args.push("-e".into());
        }
        "kitty" => {
            if let Some(dir) = dir {
                args.extend(["--directory".into(), dir]);
            }
        }
        "wezterm" => {
            args.push("start".into());
            if let Some(dir) = dir {
                args.extend(["--cwd".into(), dir]);
            }
            args.push("--".into());
        }
        "foot" => {
            if let Some(dir) = dir {
                args.extend(["-D".into(), dir]);
            }
        }
        "alacritty" => {
            if let Some(dir) = dir {
                args.extend(["--working-directory".into(), dir]);
            }
            args.push("-e".into());
        }
        "konsole" => {
            if let Some(dir) = dir {
                args.extend(["--workdir".into(), dir]);
            }
            args.push("-e".into());
        }
        "gnome-terminal" => {
            args.extend(dir.map(|dir| format!("--working-directory={dir}")));
            args.push("--".into());
        }
        "xfce4-terminal" => {
            args.extend(dir.map(|dir| format!("--working-directory={dir}")));
            args.push("-x".into());
        }
        "xterm" => args.push("-e".into()),
        "wt" => {
            if let Some(dir) = dir {
                args.extend(["-d".into(), dir]);
            }
        }
        other => return Err(format!("DevHub does not know how to start {other}")),
    }
    args.extend(command);
    Ok(HxLaunch {
        program: terminal.to_string(),
        args,
        cwd,
    })
}

/// Opens `project` in hx in a new window of the chosen terminal.
pub fn open_in_hx(project: &Project, preferred_terminal: Option<&str>) -> Result<(), String> {
    let terminal = find_terminal(preferred_terminal)?;
    let launch = hx_launch(project, &terminal)?;
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(cwd) = &launch.cwd {
        command.current_dir(cwd);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Unable to start {terminal}: {error}"))
}

fn terminal_name(value: &str) -> String {
    Path::new(value.trim())
        .file_name()
        .map(|name| name.to_string_lossy().trim_end_matches(".exe").to_string())
        .unwrap_or_default()
}

fn on_path(program: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| {
        let candidate = dir.join(program);
        candidate.is_file() || (cfg!(windows) && dir.join(format!("{program}.exe")).is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use devhub_core::ProjectType;

    fn project(path: &str, host: Option<&str>) -> Project {
        Project {
            name: "demo".into(),
            path: PathBuf::from(path),
            source: host.map_or(ProjectSource::Local, |host| ProjectSource::Remote {
                name: host.into(),
                host: host.into(),
            }),
            project_type: ProjectType::Rust,
            has_git: true,
            git_remote: None,
            markers_found: Vec::new(),
            last_modified: None,
            search_key: String::new(),
            git_state: None,
        }
    }

    #[test]
    fn local_projects_start_hx_in_the_project_folder() {
        let launch = hx_launch(&project("/code/demo", None), "ghostty").unwrap();
        assert_eq!(
            launch.args,
            ["--working-directory=/code/demo", "-e", "hx", "."]
        );
        assert_eq!(launch.cwd.as_deref(), Some(Path::new("/code/demo")));

        let konsole = hx_launch(&project("/code/demo", None), "konsole").unwrap();
        assert_eq!(konsole.args, ["--workdir", "/code/demo", "-e", "hx", "."]);
    }

    #[test]
    fn ssh_projects_run_hx_on_the_host_in_a_login_shell() {
        let launch = hx_launch(&project("/srv/it's here", Some("box")), "kitty").unwrap();
        assert_eq!(launch.cwd, None);
        assert_eq!(&launch.args[..3], ["ssh", "-t", "box"]);
        assert_eq!(
            launch.args[3],
            format!(
                "cd -- {} && exec \"${{SHELL:-/bin/sh}}\" -lc 'hx .'",
                shell_quote("/srv/it's here")
            )
        );
    }

    #[test]
    fn unknown_terminals_are_refused() {
        assert!(hx_launch(&project("/code/demo", None), "mystery").is_err());
        assert_eq!(terminal_name("/usr/bin/ghostty"), "ghostty");
    }
}
