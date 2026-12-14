//! Moves that need admin rights.
//!
//! On macOS, plugins in admin-owned folders (e.g. `/Library/Audio/Plug-Ins`)
//! cannot be moved by a normal user. Like trashing through Finder, these moves
//! go through a system authorization dialog: the whole batch runs as one
//! `do shell script ... with administrator privileges` request, so the user is
//! asked for their password once. shush itself never runs `sudo`.

use std::path::Path;

use anyhow::Result;

/// Whether this platform can ask the user for permission to move files.
pub fn available() -> bool {
    cfg!(all(target_os = "macos", not(test)))
}

/// Move each `(from, to)` with admin rights after a single password prompt.
/// Stops at the first failure; callers check which moves happened.
#[cfg(target_os = "macos")]
pub fn move_all(moves: &[(&Path, &Path)]) -> Result<()> {
    use anyhow::{Context, bail};
    use std::process::Command;

    if moves.is_empty() {
        return Ok(());
    }
    let mut script = String::new();
    for (from, to) in moves {
        if !script.is_empty() {
            script.push_str(" && ");
        }
        if let Some(parent) = to.parent() {
            // Create parents as the user first, so new folders are not root-owned.
            let _ = std::fs::create_dir_all(parent);
            script.push_str(&format!("/bin/mkdir -p -- {} && ", sh_quote(parent)));
        }
        script.push_str(&format!(
            "/bin/mv -n -- {} {}",
            sh_quote(from),
            sh_quote(to)
        ));
    }
    let out = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "do shell script (item 1 of argv) with administrator privileges",
            "-e",
            "end run",
            "--",
            &script,
        ])
        .output()
        .context("cannot run osascript")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("-128") {
            bail!("authorization was cancelled");
        }
        bail!("authorized move failed: {}", err.trim());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn move_all(_moves: &[(&Path, &Path)]) -> Result<()> {
    anyhow::bail!("authorized moves are only supported on macOS")
}

/// Quote for /bin/sh: wrap in single quotes, escaping embedded ones.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn sh_quote(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_paths_for_the_shell() {
        assert_eq!(sh_quote(Path::new("/a b/c")), "'/a b/c'");
        assert_eq!(sh_quote(Path::new("/it's")), r"'/it'\''s'");
    }
}
