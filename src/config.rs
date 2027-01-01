use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Parser;

/// Default port when neither the CLI nor the environment specifies otherwise.
pub const DEFAULT_PORT: u16 = 8787;
/// Default path of the SQLite database.
pub const DEFAULT_DB_PATH: &str = "./data/wordbytes.db";
/// Default directory for temporary upload/lemmatizer files.
pub const DEFAULT_TMP_DIR: &str = "data/tmp";
/// Default Python interpreter for the spaCy lemmatizer.
#[cfg(windows)]
pub const DEFAULT_PYTHON: &str = "python";
/// Default Python interpreter for the spaCy lemmatizer.
#[cfg(not(windows))]
pub const DEFAULT_PYTHON: &str = "python3";
/// Default (medium) spaCy model for German.
pub const MEDIUM_SPACY_MODEL: &str = "de_core_news_md";
/// Default spaCy model for German.
pub const DEFAULT_SPACY_MODEL: &str = MEDIUM_SPACY_MODEL;
/// Optional larger spaCy model for German, offered when installed.
pub const LARGE_SPACY_MODEL: &str = "de_core_news_lg";

/// Runtime configuration of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub port: u16,
    pub db_path: PathBuf,
    /// Location of a shipped seed database to copy when the default database
    /// does not exist yet. `None` means "look next to the database file".
    pub seed_db_path: Option<PathBuf>,
    pub open_browser: bool,
    /// Directory for temporary files (lemmatizer input, CSV uploads).
    pub tmp_dir: PathBuf,
    /// Python interpreter used for the spaCy lemmatizer subprocess.
    pub python: String,
    /// spaCy model name passed to the lemmatizer script.
    pub spacy_model: String,
    /// Optional external lemmatizer script; `None` uses the embedded one.
    pub lemmatizer_script: Option<PathBuf>,
    /// Parallel spaCy worker processes; 0 lets the script choose.
    pub lemma_jobs: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            db_path: PathBuf::from(DEFAULT_DB_PATH),
            seed_db_path: None,
            open_browser: true,
            tmp_dir: PathBuf::from(DEFAULT_TMP_DIR),
            python: DEFAULT_PYTHON.to_string(),
            spacy_model: DEFAULT_SPACY_MODEL.to_string(),
            lemmatizer_script: None,
            lemma_jobs: 0,
        }
    }
}

/// Path of the bundled Python interpreter inside a packaged WordBytes folder.
///
/// Windows releases ship the embeddable Python distribution (`python.exe`),
/// while macOS and Linux bundles use a relocatable Python (`bin/python3`).
fn bundled_python_path(dir: &Path, windows: bool) -> PathBuf {
    if windows {
        dir.join("lemmatizer").join("python").join("python.exe")
    } else {
        dir.join("lemmatizer")
            .join("python")
            .join("bin")
            .join("python3")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostOs {
    Windows,
    Linux,
    MacOs,
    Other,
}

impl HostOs {
    fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}

/// Default database and temporary paths before CLI/environment overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DefaultDataPaths {
    db_path: PathBuf,
    tmp_dir: PathBuf,
    seed_db_path: Option<PathBuf>,
}

impl DefaultDataPaths {
    fn working_directory() -> Self {
        Self {
            db_path: PathBuf::from(DEFAULT_DB_PATH),
            tmp_dir: PathBuf::from(DEFAULT_TMP_DIR),
            seed_db_path: None,
        }
    }

    fn for_app_dir(dir: &Path) -> Self {
        let data_dir = dir.join("data");
        Self {
            db_path: data_dir.join("wordbytes.db"),
            tmp_dir: data_dir.join("tmp"),
            seed_db_path: Some(data_dir.join("wordbytes.seed.db")),
        }
    }

    fn for_external_data_dir(data_dir: PathBuf, portable_seed: &Path) -> Self {
        Self {
            db_path: data_dir.join("wordbytes.db"),
            tmp_dir: data_dir.join("tmp"),
            seed_db_path: portable_seed.exists().then(|| portable_seed.to_path_buf()),
        }
    }
}

fn is_portable_app_dir(dir: &Path) -> bool {
    bundled_python_path(dir, cfg!(windows)).exists()
        || dir.join("data").join("wordbytes.seed.db").exists()
        || dir.join("data").join("wordbytes.db").exists()
}

/// Probes whether `dir` can be created and written by the current user. A
/// simple metadata check is not enough on Unix because ownership and ACLs can
/// deny writes even when permission bits look writable.
fn directory_is_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(
        ".wordbytes-write-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// `$XDG_DATA_HOME/wordbytes`, or `~/.local/share/wordbytes` when the
/// variable is unset, empty, or relative (per the XDG Base Directory spec).
fn xdg_data_dir(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(value) = env("XDG_DATA_HOME") {
        if !value.is_empty() {
            let path = PathBuf::from(&value);
            if path.is_absolute() {
                return Some(path.join("wordbytes"));
            }
        }
    }
    let home = env("HOME").filter(|value| !value.is_empty())?;
    let home = PathBuf::from(home);
    if !home.is_absolute() {
        return None;
    }
    Some(home.join(".local").join("share").join("wordbytes"))
}

fn platform_data_dir(host_os: HostOs, env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    match host_os {
        HostOs::Linux => xdg_data_dir(env),
        HostOs::MacOs => {
            let home = env("HOME").filter(|value| !value.is_empty())?;
            let home = PathBuf::from(home);
            if !home.is_absolute() {
                return None;
            }
            Some(
                home.join("Library")
                    .join("Application Support")
                    .join("WordBytes"),
            )
        }
        HostOs::Windows | HostOs::Other => None,
    }
}

/// Chooses the default data paths. A packaged app folder keeps its data next
/// to the executable when that directory is writable. On Linux and macOS a
/// read-only app folder (for example an installation under `/opt` or an
/// `.app` bundle) falls back to the platform user-data directory, while the
/// shipped seed database is still copied from the app folder on first launch.
/// Windows keeps the original portable behavior unconditionally.
fn default_data_paths_for(
    exe_dir: Option<&Path>,
    env: &impl Fn(&str) -> Option<String>,
    host_os: HostOs,
    is_writable: impl Fn(&Path) -> bool,
) -> DefaultDataPaths {
    let Some(dir) = exe_dir.filter(|dir| is_portable_app_dir(dir)) else {
        return DefaultDataPaths::working_directory();
    };
    let portable = DefaultDataPaths::for_app_dir(dir);
    let portable_data = dir.join("data");
    let portable_writable = host_os == HostOs::Windows || is_writable(&portable_data);
    if portable_writable {
        return portable;
    }
    match platform_data_dir(host_os, env) {
        Some(data_dir) => DefaultDataPaths::for_external_data_dir(
            data_dir,
            &portable_data.join("wordbytes.seed.db"),
        ),
        None => portable,
    }
}

#[derive(Debug, clap::Parser)]
#[command(name = "wordbytes", version, about = "WordBytes – German reading app")]
struct Args {
    /// Port of the local server
    #[arg(long, value_name = "PORT")]
    port: Option<u16>,

    /// Path to the SQLite database
    #[arg(long, value_name = "PATH")]
    db: Option<PathBuf>,

    /// Do not open the browser on startup
    #[arg(long)]
    no_open: bool,
}

impl Config {
    /// Resolves the configuration with the precedence CLI > environment > default.
    pub fn from_args_and_env(
        args: Vec<String>,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<Config> {
        Self::from_args_env_and_paths(args, env, None, DefaultDataPaths::working_directory())
    }

    /// Resolves the configuration for a packaged release: when a bundled
    /// lemmatizer or `data/` folder sits next to the executable, defaults are
    /// anchored to the executable's directory instead of the working directory,
    /// and the bundled Python interpreter is preferred over system `python`.
    /// On Linux and macOS, a read-only app folder falls back to the platform
    /// user-data directory.
    pub fn from_args_and_env_for_exe(
        args: Vec<String>,
        env: impl Fn(&str) -> Option<String>,
        exe_dir: Option<&Path>,
    ) -> Result<Config> {
        let paths = default_data_paths_for(exe_dir, &env, HostOs::current(), directory_is_writable);
        Self::from_args_env_and_paths(args, env, exe_dir, paths)
    }

    fn from_args_env_and_paths(
        args: Vec<String>,
        env: impl Fn(&str) -> Option<String>,
        exe_dir: Option<&Path>,
        paths: DefaultDataPaths,
    ) -> Result<Config> {
        let args = Args::try_parse_from(args)?;

        let port = match args.port {
            Some(port) => port,
            None => match env("WORDBYTES_PORT") {
                Some(value) => value
                    .parse::<u16>()
                    .with_context(|| format!("WORDBYTES_PORT ist kein gültiger Port: {value}"))?,
                None => DEFAULT_PORT,
            },
        };

        let db_overridden = args.db.is_some() || env("WORDBYTES_DB").is_some();
        let db_path = args
            .db
            .or_else(|| env("WORDBYTES_DB").map(PathBuf::from))
            .unwrap_or(paths.db_path);
        let tmp_dir = env("WORDBYTES_TMP_DIR")
            .map(PathBuf::from)
            .unwrap_or(paths.tmp_dir);
        let seed_db_path = if db_overridden {
            None
        } else {
            paths.seed_db_path
        };
        let bundled_python = exe_dir.map(|dir| bundled_python_path(dir, cfg!(windows)));
        let default_python = match bundled_python.filter(|path| path.exists()) {
            Some(path) => path.to_string_lossy().into_owned(),
            None => DEFAULT_PYTHON.to_string(),
        };
        let python = env("WORDBYTES_PYTHON").unwrap_or(default_python);
        let spacy_model =
            env("WORDBYTES_SPACY_MODEL").unwrap_or_else(|| DEFAULT_SPACY_MODEL.to_string());
        let lemmatizer_script = env("WORDBYTES_LEMMATIZER_SCRIPT").map(PathBuf::from);
        let lemma_jobs = match env("WORDBYTES_LEMMA_JOBS") {
            Some(value) => value
                .trim()
                .parse::<usize>()
                .with_context(|| format!("WORDBYTES_LEMMA_JOBS ist keine g?ltige Zahl: {value}"))?,
            None => 0,
        };

        Ok(Config {
            port,
            db_path,
            seed_db_path,
            open_browser: !args.no_open,
            tmp_dir,
            python,
            spacy_model,
            lemmatizer_script,
            lemma_jobs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn defaults_are_port_8787_local_db_and_open_browser() {
        let c = Config::from_args_and_env(vec!["wordbytes".into()], |_| None).unwrap();
        assert_eq!(c.port, 8787);
        assert_eq!(c.db_path, PathBuf::from("./data/wordbytes.db"));
        assert!(c.open_browser);
    }

    #[test]
    fn cli_overrides_env_and_env_overrides_defaults() {
        let env = |k: &str| match k {
            "WORDBYTES_PORT" => Some("9000".into()),
            "WORDBYTES_DB" => Some("env.db".into()),
            _ => None,
        };
        let c = Config::from_args_and_env(
            vec![
                "wordbytes".into(),
                "--port".into(),
                "9100".into(),
                "--no-open".into(),
            ],
            env,
        )
        .unwrap();
        assert_eq!(c.port, 9100);
        assert_eq!(c.db_path, PathBuf::from("env.db"));
        assert!(!c.open_browser);
    }

    #[test]
    fn lemma_jobs_env_is_parsed_and_invalid_values_are_rejected() {
        let c = Config::from_args_and_env(vec!["wordbytes".into()], |key| {
            (key == "WORDBYTES_LEMMA_JOBS").then(|| "3".to_string())
        })
        .unwrap();
        assert_eq!(c.lemma_jobs, 3);
        let bad = Config::from_args_and_env(vec!["wordbytes".into()], |key| {
            (key == "WORDBYTES_LEMMA_JOBS").then(|| "many".to_string())
        });
        assert!(bad.is_err());
    }

    #[test]
    fn invalid_port_is_an_error() {
        let r = Config::from_args_and_env(
            vec!["wordbytes".into(), "--port".into(), "notaport".into()],
            |_| None,
        );
        assert!(r.is_err());
    }

    #[test]
    fn default_spacy_model_is_medium() {
        let c = Config::from_args_and_env(vec!["wordbytes".into()], |_| None).unwrap();
        assert_eq!(c.spacy_model, "de_core_news_md");
    }

    #[test]
    fn bundled_python_path_uses_the_platform_layout() {
        let root = Path::new("wordbytes");
        assert_eq!(
            bundled_python_path(root, true),
            root.join("lemmatizer").join("python").join("python.exe")
        );
        assert_eq!(
            bundled_python_path(root, false),
            root.join("lemmatizer")
                .join("python")
                .join("bin")
                .join("python3")
        );
    }

    #[test]
    fn portable_folder_anchors_defaults_to_exe_dir_and_bundled_python() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let bundled_python = bundled_python_path(root, cfg!(windows));
        std::fs::create_dir_all(bundled_python.parent().unwrap()).unwrap();
        std::fs::write(&bundled_python, b"").unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("data").join("wordbytes.seed.db"), b"").unwrap();

        let c = Config::from_args_and_env_for_exe(
            vec!["wordbytes".into()],
            |_| None,
            Some(root),
        )
        .unwrap();
        assert_eq!(c.db_path, root.join("data").join("wordbytes.db"));
        assert_eq!(c.tmp_dir, root.join("data").join("tmp"));
        assert_eq!(
            c.seed_db_path,
            Some(root.join("data").join("wordbytes.seed.db"))
        );
        assert_eq!(PathBuf::from(&c.python), bundled_python);
    }

    #[test]
    fn read_only_app_folder_falls_back_to_xdg_data_on_linux() {
        let app = tempfile::tempdir().unwrap();
        let xdg = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(app.path().join("data")).unwrap();
        let seed = app.path().join("data").join("wordbytes.seed.db");
        std::fs::write(&seed, b"").unwrap();

        let xdg_value = xdg.path().to_string_lossy().into_owned();
        let home_value = home.path().to_string_lossy().into_owned();
        let env = |key: &str| match key {
            "XDG_DATA_HOME" => Some(xdg_value.clone()),
            "HOME" => Some(home_value.clone()),
            _ => None,
        };
        let paths = default_data_paths_for(Some(app.path()), &env, HostOs::Linux, |_| false);

        let data_dir = xdg.path().join("wordbytes");
        assert_eq!(paths.db_path, data_dir.join("wordbytes.db"));
        assert_eq!(paths.tmp_dir, data_dir.join("tmp"));
        assert_eq!(paths.seed_db_path, Some(seed));
    }

    #[test]
    fn writable_portable_folder_stays_next_to_the_app_on_linux() {
        let app = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(app.path().join("data")).unwrap();
        std::fs::write(app.path().join("data").join("wordbytes.seed.db"), b"").unwrap();
        let env = |key: &str| match key {
            "XDG_DATA_HOME" | "HOME" => Some("/should-not-be-used".into()),
            _ => None,
        };

        let paths = default_data_paths_for(Some(app.path()), &env, HostOs::Linux, |_| true);

        assert_eq!(paths.db_path, app.path().join("data").join("wordbytes.db"));
        assert_eq!(
            paths.seed_db_path,
            Some(app.path().join("data").join("wordbytes.seed.db"))
        );
    }

    #[test]
    fn windows_portable_mode_does_not_use_xdg_fallback() {
        let app = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(app.path().join("data")).unwrap();
        std::fs::write(app.path().join("data").join("wordbytes.seed.db"), b"").unwrap();
        let env = |key: &str| match key {
            "XDG_DATA_HOME" | "HOME" => Some("/should-not-be-used".into()),
            _ => None,
        };

        let paths = default_data_paths_for(Some(app.path()), &env, HostOs::Windows, |_| false);

        assert_eq!(paths.db_path, app.path().join("data").join("wordbytes.db"));
    }

    #[test]
    fn xdg_data_home_requires_an_absolute_path_and_falls_back_to_home() {
        let home = tempfile::tempdir().unwrap();
        let xdg = tempfile::tempdir().unwrap();

        let absolute = xdg.path().to_string_lossy().into_owned();
        let env = |key: &str| match key {
            "XDG_DATA_HOME" => Some(absolute.clone()),
            _ => None,
        };
        assert_eq!(xdg_data_dir(&env), Some(xdg.path().join("wordbytes")));

        let home_value = home.path().to_string_lossy().into_owned();
        for xdg_value in [None, Some(""), Some("relative/data")] {
            let env = |key: &str| match key {
                "XDG_DATA_HOME" => xdg_value.map(str::to_string),
                "HOME" => Some(home_value.clone()),
                _ => None,
            };
            assert_eq!(
                xdg_data_dir(&env),
                Some(home.path().join(".local").join("share").join("wordbytes"))
            );
        }

        assert_eq!(
            xdg_data_dir(&|key: &str| (key == "XDG_DATA_HOME").then(|| "relative".into())),
            None
        );
    }

    #[test]
    fn macos_fallback_uses_application_support() {
        let home = tempfile::tempdir().unwrap();
        let home_value = home.path().to_string_lossy().into_owned();
        let env = |key: &str| match key {
            "HOME" => Some(home_value.clone()),
            _ => None,
        };
        assert_eq!(
            platform_data_dir(HostOs::MacOs, &env),
            Some(
                home.path()
                    .join("Library")
                    .join("Application Support")
                    .join("WordBytes")
            )
        );
    }

    #[test]
    fn explicit_env_overrides_still_win_in_portable_mode() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("data").join("wordbytes.seed.db"), b"").unwrap();
        let env = |key: &str| match key {
            "WORDBYTES_PYTHON" => Some("custom-python".into()),
            "WORDBYTES_DB" => Some("custom.db".into()),
            "WORDBYTES_SPACY_MODEL" => Some("de_core_news_lg".into()),
            _ => None,
        };
        let c = Config::from_args_and_env_for_exe(vec!["wordbytes".into()], env, Some(root))
            .unwrap();
        assert_eq!(c.db_path, PathBuf::from("custom.db"));
        assert_eq!(c.python, "custom-python");
        assert_eq!(c.spacy_model, "de_core_news_lg");
    }
}
