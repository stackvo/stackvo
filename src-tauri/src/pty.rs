//! Interactive terminals.
//!
//! `TerminalService.js` spawned `docker exec -it <container> bash` through
//! node-pty — from inside a container. That worked for reaching sibling
//! containers and nothing else: opening a shell on the *host* was impossible,
//! so `POST /api/terminal/:name/open` returned HTTP 400 with "Terminal cannot
//! be opened from containerized environment" in every shipped configuration.
//!
//! On the host both targets are ordinary child processes.

use crate::error::{Code, Error, Result};
use crate::events;
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PtyTarget {
    /// A shell inside a running container.
    Container {
        name: String,
        #[serde(default)]
        shell: Option<String>,
    },
    /// A shell on the host, typically in a project directory. New in v1 — the
    /// containerised UI had no way to offer this.
    Host {
        #[serde(default)]
        cwd: Option<String>,
    },
}

pub struct Session {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

#[derive(Default)]
pub struct Registry {
    sessions: Mutex<HashMap<String, Session>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Build the command for a target.
///
/// Container shells try bash and fall back to sh: alpine-based images (which
/// StackVo uses for several services) have no bash, and the old code hardcoded
/// `bash -l`, so those terminals simply failed to open.
fn command_for(target: &PtyTarget) -> Result<CommandBuilder> {
    match target {
        PtyTarget::Container { name, shell } => {
            let container = crate::engine::container_name(name);
            let shell = shell.clone().unwrap_or_else(|| "bash".into());

            let mut cmd = CommandBuilder::new("docker");
            cmd.args([
                "exec",
                "-it",
                &container,
                "sh",
                "-c",
                // The inner string is passed to `sh -c` inside the container,
                // and `shell` is the only variable part — validated below.
                &format!("command -v {shell} >/dev/null 2>&1 && exec {shell} -l || exec sh"),
            ]);
            Ok(cmd)
        }
        PtyTarget::Host { cwd } => {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| {
                if cfg!(target_os = "windows") {
                    "powershell".into()
                } else {
                    "/bin/sh".into()
                }
            });
            let mut cmd = CommandBuilder::new(shell);
            if let Some(dir) = cwd {
                cmd.cwd(dir);
            }
            Ok(cmd)
        }
    }
}

/// A shell name goes into a `sh -c` string, so it must not be able to carry
/// anything but a command name.
fn validate(target: &PtyTarget) -> Result<()> {
    if let PtyTarget::Container {
        shell: Some(shell), ..
    } = target
    {
        let plain = shell
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_'));
        if !plain || shell.is_empty() {
            return Err(Error::new(
                Code::InvalidInput,
                format!("invalid shell: {shell}"),
            ));
        }
    }
    Ok(())
}

/// Open a PTY and stream its output as `terminal:output` events.
pub fn open(
    sink: Arc<dyn crate::progress::ProgressSink>,
    registry: &Registry,
    target: PtyTarget,
    cols: u16,
    rows: u16,
) -> Result<String> {
    validate(&target)?;

    let session_id = events::next_operation_id("pty");
    let size = PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    };

    let pair = native_pty_system()
        .openpty(size)
        .map_err(|e| Error::new(Code::IoError, format!("could not allocate a terminal: {e}")))?;

    let child = pair
        .slave
        .spawn_command(command_for(&target)?)
        .map_err(|e| Error::new(Code::IoError, format!("could not start the shell: {e}")))?;

    // Drop the slave handle: while it is open the master never sees EOF, so the
    // reader thread below would hang forever after the shell exits.
    drop(pair.slave);

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| Error::new(Code::IoError, format!("could not read the terminal: {e}")))?;
    let writer = pair.master.take_writer().map_err(|e| {
        Error::new(
            Code::IoError,
            format!("could not write to the terminal: {e}"),
        )
    })?;

    // The PTY reader blocks, so it gets a thread rather than a tokio task.
    {
        let sink = Arc::clone(&sink);
        let session_id = session_id.clone();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        // Lossy: a read can split a multi-byte character, and
                        // xterm.js reassembles the pieces on its side.
                        let chunk = String::from_utf8_lossy(&buffer[..n]).to_string();
                        crate::progress::emit(
                            sink.as_ref(),
                            "terminal:output",
                            serde_json::json!({ "sessionId": session_id, "data": chunk }),
                        );
                    }
                }
            }
            crate::progress::emit(
                sink.as_ref(),
                "terminal:closed",
                serde_json::json!({ "sessionId": session_id, "exitCode": 0 }),
            );
        });
    }

    registry
        .sessions
        .lock()
        .map_err(|_| Error::new(Code::IoError, "terminal registry lock poisoned"))?
        .insert(
            session_id.clone(),
            Session {
                master: pair.master,
                writer,
                child,
            },
        );

    crate::progress::emit(
        sink.as_ref(),
        "terminal:ready",
        serde_json::json!({ "sessionId": session_id }),
    );
    Ok(session_id)
}

pub fn write(registry: &Registry, session_id: &str, data: &str) -> Result<()> {
    let mut sessions = registry
        .sessions
        .lock()
        .map_err(|_| Error::new(Code::IoError, "terminal registry lock poisoned"))?;

    let session = sessions
        .get_mut(session_id)
        .ok_or_else(|| Error::not_found(format!("terminal session {session_id}")))?;

    session
        .writer
        .write_all(data.as_bytes())
        .and_then(|_| session.writer.flush())
        .map_err(|e| Error::io("writing to the terminal", e))
}

pub fn resize(registry: &Registry, session_id: &str, cols: u16, rows: u16) -> Result<()> {
    let sessions = registry
        .sessions
        .lock()
        .map_err(|_| Error::new(Code::IoError, "terminal registry lock poisoned"))?;

    let session = sessions
        .get(session_id)
        .ok_or_else(|| Error::not_found(format!("terminal session {session_id}")))?;

    session
        .master
        .resize(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| Error::new(Code::IoError, format!("could not resize the terminal: {e}")))
}

pub fn close(registry: &Registry, session_id: &str) -> Result<()> {
    let mut sessions = registry
        .sessions
        .lock()
        .map_err(|_| Error::new(Code::IoError, "terminal registry lock poisoned"))?;

    if let Some(mut session) = sessions.remove(session_id) {
        // Killing the child closes the master, which ends the reader thread.
        let _ = session.child.kill();
        let _ = session.child.wait();
    }
    Ok(())
}

/// Kill every session. Called on window close so shells do not outlive the app.
pub fn close_all(registry: &Registry) {
    if let Ok(mut sessions) = registry.sessions.lock() {
        for (_, mut session) in sessions.drain() {
            let _ = session.child.kill();
        }
    }
}

/// Open the user's own terminal application at a target.
///
/// The HTTP version of this returned 400 unconditionally in the shipped
/// container configuration. The first desktop version worked, but only on
/// macOS and only in Terminal.app — on Windows and Linux the button was there
/// and the command answered `Unsupported`.
pub fn open_external(
    target: &PtyTarget,
    preferred: Option<&str>,
    custom: Option<&str>,
) -> Result<()> {
    validate(target)?;

    let command = match target {
        PtyTarget::Container { name, shell } => {
            let container = crate::engine::container_name(name);
            let shell = shell.clone().unwrap_or_else(|| "bash".into());
            format!("docker exec -it {container} {shell}")
        }
        PtyTarget::Host { cwd } => match cwd {
            Some(dir) => format!("cd {dir}"),
            None => String::new(),
        },
    };

    let terminal = crate::apps::resolve_terminal(preferred, custom)?;
    spawn_terminal(&terminal, &command)
}

/// Open the user's terminal running a command this app assembled.
///
/// For the one job macOS will not let a windowed app do: adding a certificate
/// authority to the trust store. `security add-trusted-cert` needs an
/// authorization it can only obtain interactively, and from a background child
/// process it exits 0 and changes nothing — measured, twice, with the trust
/// dump unchanged either side of it. `mkcert -install` asks `sudo` for a
/// password instead, which works perfectly well in a terminal somebody is
/// looking at and not at all anywhere else.
///
/// The command is built by the caller from compiled-in words and paths this app
/// owns; nothing the frontend typed reaches it.
pub fn open_external_shell(
    command: &str,
    preferred: Option<&str>,
    custom: Option<&str>,
) -> Result<()> {
    let terminal = crate::apps::resolve_terminal(preferred, custom)?;
    spawn_terminal(&terminal, command)
}

/// Open the user's terminal running one of the catalog's commands.
///
/// Separate from [`open_external`] because the command is not a shell here: it
/// comes from [`crate::quickcmd::CATALOG`] by id, so the string assembled below
/// is built from compiled-in words plus a container name the workspace helper
/// has already validated. Nothing the frontend typed reaches it.
///
/// A string rather than argv only because that is what a terminal emulator
/// takes — every one of them is handed a command line, which is why
/// `spawn_terminal` exists in three platform flavours.
pub fn open_external_command(
    container: &str,
    command: &crate::quickcmd::Resolved,
    preferred: Option<&str>,
    custom: Option<&str>,
) -> Result<()> {
    let argv = crate::quickcmd::exec_argv(container, command);
    let command = format!("docker {}", argv.join(" "));

    let terminal = crate::apps::resolve_terminal(preferred, custom)?;
    spawn_terminal(&terminal, &command)
}

/// The argv a custom terminal is started with.
///
/// One rule on all three platforms: **the user's own words first, the command
/// appended as a single trailing argument.** Nothing here guesses a flag,
/// because the flag is the part that differs — `-e` for Alacritty and kitty,
/// `--` for GNOME Terminal, `start --` for WezTerm, `/K` for cmd — and a guess
/// that is wrong opens a terminal running the wrong thing, which is worse than
/// one that opens running nothing.
///
/// So the flag goes in the box beside the launcher, and the three that people
/// will actually type come out as:
///
/// ```text
///   alacritty -e sh -c   →  alacritty -e sh -c "<command>"
///   wezterm start --     →  wezterm start -- "<command>"
///   wt.exe cmd.exe /K    →  wt.exe cmd.exe /K "<command>"
/// ```
///
/// Trailing, not interpolated, and one argument: the command text is data to
/// the emulator rather than something it re-parses — the same property the
/// three built-in arms keep, and the reason none of this needs a shell.
fn custom_argv(argv: &[String], command: &str) -> Vec<String> {
    let mut words = argv.to_vec();
    words.push(command.to_string());
    words
}

/// Start a terminal nothing here has a dialect for.
fn spawn_custom(argv: &[String], command: &str) -> Result<()> {
    let words = custom_argv(argv, command);
    let (program, rest) = words.split_first().ok_or_else(|| {
        Error::new(Code::NotFound, "No terminal application was found.")
            .with_hint(crate::hints::INSTALL_A_TERMINAL)
    })?;
    std::process::Command::new(program)
        .args(rest)
        .spawn()
        .map_err(|e| Error::io("opening the terminal", e))?;
    Ok(())
}

/// Launch `id` running `command`.
///
/// Each terminal wants the command a different way, and none of them takes it
/// the way the others do — this is the whole reason the first version only
/// supported one.
#[cfg(target_os = "macos")]
fn spawn_terminal(terminal: &crate::apps::Terminal, command: &str) -> Result<()> {
    let id = match terminal {
        crate::apps::Terminal::Known(id) => *id,
        crate::apps::Terminal::Custom(argv) => return spawn_custom(argv, command),
    };

    // AppleScript string literal: backslashes first, then quotes, or the
    // escaping of the first would be re-escaped by the second.
    let escaped = command.replace('\\', r"\\").replace('"', r#"\""#);

    let script = match id {
        "iterm2" => format!(
            r#"tell application "iTerm"
                activate
                set w to (create window with default profile)
                tell current session of w to write text "{escaped}"
            end tell"#
        ),
        // Terminal.app's dialect, which Warp, Ghostty, Alacritty and kitty do
        // not speak; for those, open the app and let the user paste. Better
        // than launching the wrong terminal silently.
        "terminal" => format!(
            r#"tell application "Terminal"
                activate
                do script "{escaped}"
            end tell"#
        ),
        other => {
            let app = match other {
                "warp" => "Warp",
                "ghostty" => "Ghostty",
                "alacritty" => "Alacritty",
                "kitty" => "kitty",
                _ => "Terminal",
            };
            format!(r#"tell application "{app}" to activate"#)
        }
    };

    std::process::Command::new("osascript")
        .args(["-e", &script])
        .spawn()
        .map_err(|e| Error::io("opening the terminal", e))?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn spawn_terminal(terminal: &crate::apps::Terminal, command: &str) -> Result<()> {
    let id = match terminal {
        crate::apps::Terminal::Known(id) => *id,
        crate::apps::Terminal::Custom(argv) => return spawn_custom(argv, command),
    };

    // No shell here either: every argument is passed as its own element, so the
    // command text is data to the terminal rather than something cmd re-parses.
    let mut cmd = match id {
        "wt" => {
            let mut c = std::process::Command::new("wt.exe");
            c.args(["powershell", "-NoExit", "-Command", command]);
            c
        }
        "pwsh" => {
            let mut c = std::process::Command::new("pwsh.exe");
            c.args(["-NoExit", "-Command", command]);
            c
        }
        "powershell" => {
            let mut c = std::process::Command::new("powershell.exe");
            c.args(["-NoExit", "-Command", command]);
            c
        }
        _ => {
            let mut c = std::process::Command::new("cmd.exe");
            c.args(["/K", command]);
            c
        }
    };

    cmd.spawn()
        .map_err(|e| Error::io("opening the terminal", e))?;
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn spawn_terminal(terminal: &crate::apps::Terminal, command: &str) -> Result<()> {
    let id = match terminal {
        crate::apps::Terminal::Known(id) => *id,
        crate::apps::Terminal::Custom(argv) => return spawn_custom(argv, command),
    };

    // `-e` is not universal: GNOME Terminal wants `--`, Konsole wants `-e` with
    // the rest as separate arguments, and the sh -c wrapper is what keeps the
    // window open long enough to matter.
    let shell_arg = format!("{command}; exec $SHELL");

    let mut cmd = match id {
        "gnome-terminal" => {
            let mut c = std::process::Command::new("gnome-terminal");
            c.args(["--", "sh", "-c", &shell_arg]);
            c
        }
        "konsole" => {
            let mut c = std::process::Command::new("konsole");
            c.args(["-e", "sh", "-c", &shell_arg]);
            c
        }
        "xfce4-terminal" => {
            let mut c = std::process::Command::new("xfce4-terminal");
            c.args(["--command", &format!("sh -c '{shell_arg}'")]);
            c
        }
        other => {
            let mut c = std::process::Command::new(other);
            c.args(["-e", "sh", "-c", &shell_arg]);
            c
        }
    };

    cmd.spawn()
        .map_err(|e| Error::io("opening the terminal", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one rule a custom terminal follows, on all three platforms: the
    /// user's words, then the command, as one trailing argument.
    ///
    /// One argument and not several, because that is what keeps the command
    /// *data*. `alacritty -e sh -c` takes the script as a single word, and a
    /// version of this that split it would hand `sh` a program of `cd` and an
    /// argument of `/tmp`, which is a different thing that happens to look
    /// similar until a path contains a space.
    #[test]
    fn a_custom_terminal_gets_the_command_as_one_trailing_argument() {
        let argv = [
            "alacritty".to_string(),
            "-e".into(),
            "sh".into(),
            "-c".into(),
        ];
        assert_eq!(
            custom_argv(&argv, "docker exec -it stackvo-x bash"),
            vec![
                "alacritty",
                "-e",
                "sh",
                "-c",
                "docker exec -it stackvo-x bash"
            ]
        );

        // Nothing but a launcher is a launcher plus the command, not an error.
        assert_eq!(
            custom_argv(&["wezterm".to_string()], "cd /tmp"),
            vec!["wezterm", "cd /tmp"]
        );
    }

    #[test]
    fn rejects_a_shell_carrying_shell_metacharacters() {
        let bad = PtyTarget::Container {
            name: "mysql".into(),
            shell: Some("bash; rm -rf /".into()),
        };
        assert!(validate(&bad).is_err());

        let ok = PtyTarget::Container {
            name: "mysql".into(),
            shell: Some("/bin/bash".into()),
        };
        assert!(validate(&ok).is_ok());
    }

    /// The argument vector, and only that.
    ///
    /// `format!("{cmd:?}")` was the obvious way to read a `CommandBuilder` and
    /// it is the wrong one: `CommandBuilder::new` calls `get_base_env()`, which
    /// captures **the whole process environment**, and the `Debug` impl is
    /// derived — so the rendered string is every variable on the machine with
    /// the command somewhere inside it. An assertion over that text is an
    /// assertion about whoever's shell happens to be running the suite.
    ///
    /// It was not theoretical. `host_target_is_a_plain_shell` asserted the
    /// rendering does not contain "docker", passed under `cargo test`, and
    /// failed under `cargo llvm-cov` in the same run of the same script —
    /// because the two are invoked with different environments and one of them
    /// had the word in it somewhere. Any variable does it: an unrelated
    /// `SOME_VAR=/opt/docker/bin` reproduces the failure exactly.
    fn argv(cmd: &CommandBuilder) -> String {
        cmd.get_argv()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn container_command_falls_back_to_sh() {
        // Several StackVo service images are alpine-based and have no bash;
        // the old hardcoded `bash -l` simply failed on those.
        let cmd = command_for(&PtyTarget::Container {
            name: "redis".into(),
            shell: None,
        })
        .unwrap();
        let rendered = argv(&cmd);
        assert!(rendered.contains("stackvo-redis"), "in: {rendered}");
        assert!(rendered.contains("exec sh"), "no fallback in: {rendered}");
    }

    #[test]
    fn host_target_is_a_plain_shell() {
        let cmd = command_for(&PtyTarget::Host {
            cwd: Some("/tmp".into()),
        })
        .unwrap();
        let rendered = argv(&cmd);
        assert!(
            !rendered.contains("docker"),
            "host shells must not go through docker: {rendered}"
        );
        // The positive half, which the negative one alone does not give: a
        // command that is empty also contains no "docker".
        assert!(!rendered.is_empty(), "no shell was chosen at all");
        assert_eq!(
            cmd.get_cwd().map(|c| c.to_string_lossy().into_owned()),
            Some("/tmp".to_string()),
            "the working directory the caller asked for was dropped"
        );
    }

    #[test]
    fn target_deserialises_from_the_contract_shape() {
        let container: PtyTarget =
            serde_json::from_str(r#"{"kind":"container","name":"mysql"}"#).unwrap();
        assert!(matches!(container, PtyTarget::Container { .. }));

        let host: PtyTarget = serde_json::from_str(r#"{"kind":"host","cwd":"/w/p"}"#).unwrap();
        assert!(matches!(host, PtyTarget::Host { .. }));
    }
}
