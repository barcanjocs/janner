//! The `janner` command, with the app: Janner.app carries it beside
//! janner-gui (bundle.sh), and the app links it into `~/.local/bin` as it
//! starts, so `janner` works in a terminal without installing it apart.
//!
//! A link there into a Janner.app, or to nothing, is renewed (the app
//! may have moved); anything else (install.sh's copy, a link to a build
//! of your own) is left alone. Run from outside an app bundle (cargo
//! run), nothing's done.

use std::path::{Path, PathBuf};

/// The `janner` inside this app bundle, if this runs from one.
fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let dir = exe.parent()?;
    let in_app = dir.ends_with("Contents/MacOS")
        && dir
            .parent()?
            .parent()?
            .extension()
            .is_some_and(|e| e == "app");
    let cli = dir.join("janner");
    (in_app && cli.is_file()).then_some(cli)
}

/// `~/.local/bin/janner` pointed at the bundled command, unless a file
/// that isn't a link is there. What went wrong, if anything did.
pub fn link() -> Result<(), String> {
    let Some(cli) = bundled() else {
        return Ok(());
    };
    let Some(home) = std::env::var_os("HOME") else {
        return Ok(());
    };
    let bin = Path::new(&home).join(".local/bin");
    let link = bin.join("janner");
    match std::fs::symlink_metadata(&link) {
        // Already ours.
        Ok(meta) if meta.file_type().is_symlink() => {
            let to = std::fs::read_link(&link).unwrap_or_default();
            if to == cli {
                return Ok(());
            }
            let an_apps = to.to_string_lossy().contains("Janner.app/");
            if !an_apps && link.exists() {
                return Ok(());
            }
        }
        // Someone else's janner: theirs to keep.
        Ok(_) => return Ok(()),
        Err(_) => {}
    }
    std::fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    // Made beside it and moved over, so it's never missing.
    let fresh = bin.join(".janner.new");
    let _ = std::fs::remove_file(&fresh);
    std::os::unix::fs::symlink(&cli, &fresh)
        .and_then(|_| std::fs::rename(&fresh, &link))
        .map_err(|e| format!("couldn't link {}: {e}", link.display()))
}
