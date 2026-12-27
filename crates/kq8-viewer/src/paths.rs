//! Resolves game assets (`MASK/` or standalone install folder) and writable
//! user directories (portable `kq8r/` in standalone mode, `kq8-artifacts/` in dev).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use kq8_core::kq8r_settings::GameMode;
use kq8_data::GameDir;

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub game_dir: PathBuf,
    pub user_dir: PathBuf,
    pub config_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub standalone: bool,
    pub game_mode: GameMode,
}

static APP_PATHS: OnceLock<AppPaths> = OnceLock::new();

/// Locates the KQ8 install folder and decides whether the executable is running
/// standalone (dropped directly into a game install folder) or from a dev repo:
/// 1. Explicit `--game <dir>` or `KQ8_GAME_DIR` -> `(explicit, false)`
/// 2. Folder containing this executable (`current_exe().parent()`), if it has `Mask.exe` + `data/` -> `(exe_dir, true)`
/// 3. Current working directory, if it has `Mask.exe` + `data/` -> `(cwd, true)`
/// 4. `./MASK` (development workspace default) -> `(MASK, false)`
pub fn detect_game_dir(explicit: Option<&Path>, exe_dir: Option<&Path>, cwd: &Path) -> (PathBuf, bool) {
    if let Some(p) = explicit {
        return (p.to_path_buf(), false);
    }
    if let Some(dir) = exe_dir {
        if GameDir::open(dir).is_ok() {
            return (dir.to_path_buf(), true);
        }
    }
    if GameDir::open(cwd).is_ok() {
        return (cwd.to_path_buf(), true);
    }
    (PathBuf::from("MASK"), false)
}

fn dir_is_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".kq8r_write_test");
    match std::fs::File::create(&probe) {
        Ok(f) => {
            drop(f);
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn os_fallback_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(base) = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA")) {
            return PathBuf::from(base).join("KQ8R");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|s| !s.is_empty()) {
            return PathBuf::from(xdg).join("kq8r");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|s| !s.is_empty()) {
            return PathBuf::from(home).join(".local").join("share").join("kq8r");
        }
    }
    PathBuf::from("kq8r")
}

/// Resolves `(user_dir, logs_dir)`:
/// - Dev mode: `("kq8-artifacts/user", "kq8-artifacts/logs")`
/// - Standalone mode: portable `<exe_or_game_dir>/kq8r/` (+ `logs/`), falling
///   back to an OS per-user folder if the install directory is read-only.
pub fn resolve_data_dirs(standalone: bool, game_dir: &Path, exe_dir: Option<&Path>) -> (PathBuf, PathBuf) {
    if !standalone {
        return (
            PathBuf::from("kq8-artifacts").join("user"),
            PathBuf::from("kq8-artifacts").join("logs"),
        );
    }
    let portable = exe_dir.unwrap_or(game_dir).join("kq8r");
    let user_dir = if dir_is_writable(&portable) {
        portable
    } else {
        os_fallback_data_dir()
    };
    let logs_dir = user_dir.join("logs");
    (user_dir, logs_dir)
}

/// Resolves the active config directory for the chosen launch mode:
/// - `GameMode::Enhanced`: `<user_dir>` (`Options.cs`, `movekeys.kq`, `kq8r.cfg`)
/// - `GameMode::Original`: `<user_dir>/original` (`Options.cs`, `movekeys.kq` only)
pub fn resolve_config_dir(user_dir: &Path, mode: GameMode) -> PathBuf {
    match mode {
        GameMode::Enhanced => user_dir.to_path_buf(),
        GameMode::Original => user_dir.join("original"),
    }
}

/// Initializes global application paths once at startup.
pub fn init(explicit_game: Option<&Path>, game_mode: GameMode) -> &'static AppPaths {
    APP_PATHS.get_or_init(|| {
        let exe_path = std::env::current_exe().ok();
        let exe_dir = exe_path.as_deref().and_then(Path::parent);
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let (game_dir, standalone) = detect_game_dir(explicit_game, exe_dir, &cwd);
        let (user_dir, logs_dir) = resolve_data_dirs(standalone, &game_dir, exe_dir);
        let config_dir = resolve_config_dir(&user_dir, game_mode);
        AppPaths {
            game_dir,
            user_dir,
            config_dir,
            logs_dir,
            standalone,
            game_mode,
        }
    })
}

pub fn game_mode() -> GameMode {
    APP_PATHS.get().map_or(GameMode::Enhanced, |p| p.game_mode)
}

pub fn user_dir() -> PathBuf {
    APP_PATHS
        .get()
        .map_or_else(|| PathBuf::from("kq8-artifacts").join("user"), |p| p.user_dir.clone())
}

pub fn config_dir() -> PathBuf {
    APP_PATHS
        .get()
        .map_or_else(|| PathBuf::from("kq8-artifacts").join("user"), |p| p.config_dir.clone())
}

pub fn config_file(filename: &str) -> PathBuf {
    config_dir().join(filename)
}

pub fn user_save_dir() -> PathBuf {
    user_dir().join("save")
}

pub fn logs_dir() -> PathBuf {
    APP_PATHS
        .get()
        .map_or_else(|| PathBuf::from("kq8-artifacts").join("logs"), |p| p.logs_dir.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_fake_install(dir: &Path) {
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("Mask.exe"), b"").unwrap();
    }

    #[test]
    fn detect_game_dir_prefers_explicit_then_exe_dir_then_cwd_then_mask() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let base = std::env::temp_dir().join(format!("kq8r_paths_test_{uniq}"));
        let exe_game = base.join("exe_game");
        let cwd_game = base.join("cwd_game");
        let non_game = base.join("empty");
        make_fake_install(&exe_game);
        make_fake_install(&cwd_game);
        std::fs::create_dir_all(&non_game).unwrap();

        let explicit = PathBuf::from("D:\\ExplicitKQ8");
        assert_eq!(
            detect_game_dir(Some(&explicit), Some(&exe_game), &cwd_game),
            (explicit, false)
        );
        assert_eq!(
            detect_game_dir(None, Some(&exe_game), &cwd_game),
            (exe_game.clone(), true)
        );
        assert_eq!(
            detect_game_dir(None, Some(&non_game), &cwd_game),
            (cwd_game.clone(), true)
        );
        assert_eq!(
            detect_game_dir(None, Some(&non_game), &non_game),
            (PathBuf::from("MASK"), false)
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_data_dirs_uses_portable_kq8r_in_standalone_and_artifacts_in_dev() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let base = std::env::temp_dir().join(format!("kq8r_data_dirs_test_{uniq}"));
        std::fs::create_dir_all(&base).unwrap();

        assert_eq!(
            resolve_data_dirs(false, Path::new("MASK"), Some(&base)),
            (
                PathBuf::from("kq8-artifacts").join("user"),
                PathBuf::from("kq8-artifacts").join("logs"),
            )
        );

        let (u, l) = resolve_data_dirs(true, &base, Some(&base));
        assert_eq!(u, base.join("kq8r"));
        assert_eq!(l, base.join("kq8r").join("logs"));
        assert!(base.join("kq8r").is_dir());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_config_dir_separates_original_from_enhanced() {
        let base = Path::new("kq8-artifacts").join("user");
        assert_eq!(resolve_config_dir(&base, GameMode::Enhanced), base);
        assert_eq!(resolve_config_dir(&base, GameMode::Original), base.join("original"));
    }
}
