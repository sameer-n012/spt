use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const APP: &str = "spt.app"; // macos bundle
const PROGRAM: &str = "spt-gui"; // linux, and builds from source

// None if the arguments don't ask for the desktop app
pub fn gui_line(args: &[String]) -> Option<Result<String, String>> {
    if !matches!(args.first()?.as_str(), "-g" | "--gui") {
        return None;
    }
    if args.len() > 1 {
        return Some(Err(format!(
            "Error: {} can't be used with a command",
            args[0]
        )));
    }
    return Some(launch());
}

fn launch() -> Result<String, String> {
    let dirs = search_dirs();
    let Some(path) = find(&dirs) else {
        let places: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
        return Err(format!(
            "Error: the desktop app is not installed (looked in {}). It is in the -gui archives \
                of a release",
            places.join(", ")
        ));
    };
    start(&path).map_err(|e| format!("Error: couldn't start {}: {}", path.display(), e))?;
    return Ok("Started the desktop app.".to_string());
}

// next to this program (also if it was started through a link), then where macos keeps apps
fn search_dirs() -> Vec<PathBuf> {
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).ok();
    let mut dirs: Vec<PathBuf> = exe
        .iter()
        .filter_map(|p| p.parent())
        .map(Path::to_path_buf)
        .collect();
    if cfg!(target_os = "macos") {
        dirs.push(PathBuf::from("/Applications"));
        dirs.extend(std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications")));
    }
    return dirs;
}

fn find(dirs: &[PathBuf]) -> Option<PathBuf> {
    return dirs.iter().find_map(|dir| {
        let app = dir.join(APP);
        if cfg!(target_os = "macos") && app.is_dir() {
            return Some(app);
        }
        return Some(dir.join(PROGRAM)).filter(|p| p.is_file());
    });
}

// the app keeps running after this program and its terminal are closed
fn start(path: &Path) -> std::io::Result<()> {
    if path.extension().is_some_and(|e| e == "app") {
        let status = Command::new("open").arg(path).status()?;
        if !status.success() {
            return Err(std::io::Error::other(format!("open gave {}", status)));
        }
        return Ok(());
    }
    let mut command = Command::new(path);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0); // no ctrl-c from here
    command.spawn()?;
    return Ok(());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_flag_alone() {
        let line = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            return gui_line(&args);
        };
        assert!(line(&[]).is_none());
        assert!(line(&["now"]).is_none());
        assert!(line(&["list", "-g"]).is_none());
        assert!(line(&["--gui", "now"]).unwrap().is_err());
    }

    #[test]
    fn finds_the_first_one() {
        let root = std::env::temp_dir().join(format!("spt-gui-find-{}", std::process::id()));
        let dirs = [root.join("a"), root.join("b")];
        for dir in &dirs {
            std::fs::create_dir_all(dir).unwrap();
        }
        assert_eq!(find(&dirs), None);
        std::fs::write(dirs[1].join(PROGRAM), "").unwrap();
        assert_eq!(find(&dirs), Some(dirs[1].join(PROGRAM)));
        if cfg!(target_os = "macos") {
            std::fs::create_dir(dirs[1].join(APP)).unwrap();
            assert_eq!(find(&dirs), Some(dirs[1].join(APP)));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
