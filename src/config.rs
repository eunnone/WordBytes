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
pub const DEFAULT_PYTHON: &str = "python";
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
            open_browser: true,
            tmp_dir: PathBuf::from(DEFAULT_TMP_DIR),
            python: DEFAULT_PYTHON.to_string(),
            spacy_model: DEFAULT_SPACY_MODEL.to_string(),
            lemmatizer_script: None,
            lemma_jobs: 0,
        }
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
        Self::from_args_env_and_exe_dir(args, env, None)
    }

    /// Resolves the configuration for a packaged release: when a bundled
    /// lemmatizer or `data/` folder sits next to the executable, defaults are
    /// anchored to the executable's directory instead of the working directory,
    /// and the bundled Python interpreter is preferred over system `python`.
    pub fn from_args_and_env_for_exe(
        args: Vec<String>,
        env: impl Fn(&str) -> Option<String>,
        exe_dir: Option<&Path>,
    ) -> Result<Config> {
        let portable = exe_dir.filter(|dir| {
            dir.join("lemmatizer").join("python").join("python.exe").exists()
                || dir.join("data").join("wordbytes.seed.db").exists()
                || dir.join("data").join("wordbytes.db").exists()
        });
        Self::from_args_env_and_exe_dir(args, env, portable)
    }

    fn from_args_env_and_exe_dir(
        args: Vec<String>,
        env: impl Fn(&str) -> Option<String>,
        base_dir: Option<&Path>,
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

        let default_db = match base_dir {
            Some(dir) => dir.join("data").join("wordbytes.db"),
            None => PathBuf::from(DEFAULT_DB_PATH),
        };
        let default_tmp = match base_dir {
            Some(dir) => dir.join("data").join("tmp"),
            None => PathBuf::from(DEFAULT_TMP_DIR),
        };
        let db_path = args
            .db
            .or_else(|| env("WORDBYTES_DB").map(PathBuf::from))
            .unwrap_or(default_db);
        let tmp_dir = env("WORDBYTES_TMP_DIR")
            .map(PathBuf::from)
            .unwrap_or(default_tmp);
        let bundled_python = base_dir.map(|dir| dir.join("lemmatizer").join("python").join("python.exe"));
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
    fn portable_folder_anchors_defaults_to_exe_dir_and_bundled_python() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("lemmatizer").join("python")).unwrap();
        std::fs::write(root.join("lemmatizer").join("python").join("python.exe"), b"").unwrap();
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
            PathBuf::from(&c.python),
            root.join("lemmatizer").join("python").join("python.exe")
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
