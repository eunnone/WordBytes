//! spaCy provider: runs the Python lemmatizer script as a subprocess
//! with the JSONL wire protocol from `jsonl.rs`. All process config
//! (interpreter, model, script, temp dir, timeout) is construction-time
//! state from `Config` — no environment is read here.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;

use super::jsonl::parse_text_output_jsonl;
use super::provider::{Lemmatizer, LemmatizerOutput, Result};
use crate::config::{Config, LARGE_SPACY_MODEL};

pub(crate) const EMBEDDED_SCRIPT: &str = include_str!("../../../scripts/lemmatize.py");

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Removes temporary input/script files on every exit path, including
/// timeout, spawn errors and parse errors.
struct TempFiles(Vec<PathBuf>);

impl TempFiles {
    fn track(&mut self, path: PathBuf) {
        self.0.push(path);
    }
}

impl Drop for TempFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Default ceiling for one lemmatizer subprocess run.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);

/// Lemmatizes via the external Python/spaCy script over JSONL files.
#[derive(Debug, Clone)]
pub struct SpaCyLemmatizer {
    python: String,
    model: String,
    script: Option<PathBuf>,
    tmp_dir: PathBuf,
    timeout: Duration,
    jobs: usize,
    model_cache: Arc<Mutex<HashMap<String, bool>>>,
}

impl SpaCyLemmatizer {
    /// Builds the provider from the application configuration.
    pub fn from_config(config: &Config) -> Self {
        Self {
            python: config.python.clone(),
            model: config.spacy_model.clone(),
            script: config.lemmatizer_script.clone(),
            tmp_dir: config.tmp_dir.clone(),
            timeout: DEFAULT_TIMEOUT,
            jobs: config.lemma_jobs,
            model_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Builds the provider with explicit options (used by tests).
    pub fn new(
        python: impl Into<String>,
        model: impl Into<String>,
        script: Option<PathBuf>,
        tmp_dir: impl Into<PathBuf>,
        timeout: Duration,
    ) -> Self {
        Self {
            python: python.into(),
            model: model.into(),
            script,
            tmp_dir: tmp_dir.into(),
            timeout,
            jobs: 0,
            model_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn unique_run_id() -> String {
        format!(
            "{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            RUN_COUNTER.fetch_add(1, Ordering::Relaxed)
        )
    }

    fn script_path(&self, unique: &str, cleanup: &mut TempFiles) -> Result<PathBuf> {
        match &self.script {
            Some(path) => Ok(path.clone()),
            None => {
                let embedded_script = self.tmp_dir.join(format!("lemmatize-{unique}.py"));
                cleanup.track(embedded_script.clone());
                std::fs::write(&embedded_script, EMBEDDED_SCRIPT)
                    .with_context(|| "Lemma-Skript konnte nicht geschrieben werden")?;
                Ok(embedded_script)
            }
        }
    }

    /// Asks the embedded script whether a spaCy model package is installed.
    /// Missing Python, spaCy, timeout or script errors all report `false` so
    /// the UI quietly keeps the small default model.
    fn is_model_installed(&self, model: &str) -> bool {
        if std::fs::create_dir_all(&self.tmp_dir).is_err() {
            return false;
        }
        let mut command = Command::new(&self.python);
        if let Some(script) = &self.script {
            command.arg(script).arg("--check-model").arg(model);
        } else {
            // The embedded script's --check-model mode only inspects the
            // package, so run that check inline without writing a temp file.
            command
                .arg("-c")
                .arg("import importlib.util, sys; sys.exit(0 if importlib.util.find_spec(sys.argv[1]) is not None else 3)")
                .arg(model);
        }
        let child = command
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(_) => return false,
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => return false,
            }
        }
    }

    fn lemmatize_with_model(
        &self,
        model: &str,
        records: &[(i64, String)],
    ) -> Result<LemmatizerOutput> {
        std::fs::create_dir_all(&self.tmp_dir)
            .with_context(|| "Temporäres Lemma-Verzeichnis konnte nicht angelegt werden")?;
        let unique = Self::unique_run_id();
        let mut cleanup = TempFiles(Vec::new());
        let script_path = self.script_path(&unique, &mut cleanup)?;
        let input_path = self.tmp_dir.join(format!("lemmatize-{unique}.jsonl"));
        cleanup.track(input_path.clone());
        {
            let mut input = String::new();
            for (text_id, page) in records {
                input.push_str(
                    &serde_json::json!({ "text_id": text_id, "content": page }).to_string(),
                );
                input.push('\n');
            }
            std::fs::write(&input_path, input).with_context(|| {
                "Lemma-Eingabe konnte nicht geschrieben werden"
            })?;
        }

        let child = Command::new(&self.python)
            .arg(&script_path)
            .arg("--model")
            .arg(model)
            .arg("--input")
            .arg(&input_path)
            .arg("--jobs")
            .arg(self.jobs.to_string())
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("Python {} konnte nicht gestartet werden", self.python));
        let mut child = child?;

        // Drain both pipes concurrently so a chatty script cannot deadlock
        // on a full pipe buffer while we poll for exit.
        let stdout_thread = child.stdout.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                bytes
            })
        });
        let stderr_thread = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                bytes
            })
        });

        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child
                .try_wait()
                .context("Lemmatizer-Prozess konnte nicht geprüft werden")?
            {
                Some(status) => break status,
                None => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(anyhow::anyhow!(
                            "Lemmatizer hat das Zeitlimit von {:?} überschritten",
                            self.timeout
                        )
                        .into());
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        };
        let stdout = stdout_thread
            .map(|thread| thread.join().unwrap_or_default())
            .unwrap_or_default();
        let stderr = stderr_thread
            .map(|thread| thread.join().unwrap_or_default())
            .unwrap_or_default();
        // Explicit cleanup before parsing so success does not depend on drop order.
        drop(cleanup);

        if !status.success() {
            let stderr = String::from_utf8_lossy(&stderr);
            let stderr = stderr.trim();
            return Err(anyhow::anyhow!(
                "Lemmatizer fehlgeschlagen: {}",
                if stderr.is_empty() {
                    "unbekannter Fehler"
                } else {
                    stderr
                }
            )
            .into());
        }
        let stdout = String::from_utf8(stdout)
            .map_err(|error| anyhow::anyhow!("Lemmatizer-Ausgabe ist kein gültiges UTF-8: {error}"))?;
        let (entries, entities) = parse_text_output_jsonl(&stdout)?;
        Ok(LemmatizerOutput { entries, entities })
    }
}

impl Lemmatizer for SpaCyLemmatizer {
    fn model_name(&self) -> &str {
        &self.model
    }

    fn large_model_available(&self) -> bool {
        if let Ok(cache) = self.model_cache.lock() {
            if let Some(&available) = cache.get(LARGE_SPACY_MODEL) {
                return available;
            }
        }
        let available = self.is_model_installed(LARGE_SPACY_MODEL);
        if let Ok(mut cache) = self.model_cache.lock() {
            cache.insert(LARGE_SPACY_MODEL.to_string(), available);
        }
        available
    }

    fn lemmatize(&self, records: &[(i64, String)]) -> Result<LemmatizerOutput> {
        self.lemmatize_with_model(&self.model, records)
    }

    fn lemmatize_with(&self, model: &str, records: &[(i64, String)]) -> Result<LemmatizerOutput> {
        self.lemmatize_with_model(model, records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Interpreter used by the subprocess fixtures. Windows installs expose
    /// `python`; most macOS/Linux installs expose `python3`.
    fn test_python() -> &'static str {
        if cfg!(windows) {
            "python"
        } else {
            "python3"
        }
    }

    #[test]
    fn runs_a_fixture_script_through_the_jsonl_protocol() {
        // Skip when python is unavailable (CI without Python).
        let python_ok = Command::new(test_python())
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !python_ok {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fixture.py");
        std::fs::write(
            &script,
            concat!(
                "import json,sys\n",
                "inp=sys.argv[sys.argv.index('--input')+1]\n",
                "for line in open(inp,encoding='utf-8'):\n",
                "    r=json.loads(line)\n",
                "    print(json.dumps({'protocol_version':'2','text_id':r['text_id'],'surface':'häuser','lemma':'Haus','lemma_key':'haus','pos':'NOUN','ent_type':None,'hits':3}))\n",
            ),
        )
        .unwrap();
        let lemmatizer = SpaCyLemmatizer::new(
            test_python(),
            "test-model",
            Some(script),
            dir.path().join("tmp"),
            Duration::from_secs(30),
        );
        let output = lemmatizer.lemmatize(&[(7, "Häuser".to_string())]).unwrap();
        assert_eq!(output.entries.len(), 1);
        assert_eq!(output.entries[0].text_id, 7);
        assert_eq!(output.entries[0].entry.lemma_key, "haus");
    }

    #[test]
    fn temporary_files_are_removed_on_timeout_and_spawn_errors() {
        let dir = tempfile::tempdir().unwrap();
        let missing_python = SpaCyLemmatizer::new(
            "definitely-not-a-python-interpreter",
            "test-model",
            None,
            dir.path().join("tmp-spawn"),
            Duration::from_secs(1),
        );
        assert!(missing_python
            .lemmatize(&[(1, "Haus".to_string())])
            .is_err());
        let leftover = std::fs::read_dir(dir.path().join("tmp-spawn"))
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(leftover, 0, "spawn error must clean script and input");

        let python_ok = Command::new(test_python())
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !python_ok {
            return;
        }
        let script = dir.path().join("sleep.py");
        std::fs::write(&script, "import time\ntime.sleep(5)\n").unwrap();
        let tmp = dir.path().join("tmp-timeout");
        let lemmatizer = SpaCyLemmatizer::new(
            test_python(),
            "test-model",
            Some(script),
            &tmp,
            Duration::from_millis(150),
        );
        assert!(lemmatizer.lemmatize(&[(1, "Haus".to_string())]).is_err());
        let leftover = std::fs::read_dir(&tmp)
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(leftover, 0, "timeout must clean the input file");
    }

    #[test]
    fn detects_the_large_model_through_the_script_check_flag() {
        let python_ok = Command::new(test_python())
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !python_ok {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("check.py");
        std::fs::write(
            &script,
            concat!(
                "import sys\n",
                "if '--check-model' not in sys.argv:\n",
                "    sys.exit(1)\n",
                "model = sys.argv[sys.argv.index('--check-model') + 1]\n",
                "sys.exit(0 if model == 'de_core_news_lg' else 1)\n",
            ),
        )
        .unwrap();
        let lemmatizer = SpaCyLemmatizer::new(
            test_python(),
            "de_core_news_sm",
            Some(script),
            dir.path(),
            Duration::from_secs(5),
        );
        assert!(lemmatizer.large_model_available());

        let missing = SpaCyLemmatizer::new(
            "definitely-not-a-python-interpreter",
            "de_core_news_sm",
            None,
            dir.path().join("tmp-missing"),
            Duration::from_secs(1),
        );
        assert!(!missing.large_model_available());
        let leftover = std::fs::read_dir(dir.path().join("tmp-missing"))
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(leftover, 0, "model check must clean up its temp script");
    }

    #[test]
    fn lemmatize_with_uses_the_selected_model() {
        let python_ok = Command::new(test_python())
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !python_ok {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fixture.py");
        std::fs::write(
            &script,
            concat!(
                "import json,sys\n",
                "inp=sys.argv[sys.argv.index('--input')+1]\n",
                "model=sys.argv[sys.argv.index('--model')+1]\n",
                "for line in open(inp,encoding='utf-8'):\n",
                "    r=json.loads(line)\n",
                "    print(json.dumps({'protocol_version':'2','text_id':r['text_id'],'surface':'häuser','lemma':'Haus','lemma_key':model,'pos':'NOUN','ent_type':None,'hits':3}))\n",
            ),
        )
        .unwrap();
        let lemmatizer = SpaCyLemmatizer::new(
            test_python(),
            "de_core_news_sm",
            Some(script),
            dir.path().join("tmp"),
            Duration::from_secs(30),
        );
        let output = lemmatizer
            .lemmatize_with("de_core_news_lg", &[(7, "Häuser".to_string())])
            .unwrap();
        assert_eq!(output.entries[0].entry.lemma_key, "de_core_news_lg");
    }
    #[test]
    fn large_model_check_is_cached_per_provider() {
        let python_ok = Command::new(test_python())
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !python_ok {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let counter = dir.path().join("checks.txt");
        let script = dir.path().join("check_count.py");
        let counter_literal = serde_json::to_string(&counter.to_string_lossy()).unwrap();
        std::fs::write(
            &script,
            format!(
                "import pathlib, sys\npathlib.Path({counter_literal}).write_text('x')\nsys.exit(0)\n"
            ),
        )
        .unwrap();
        let lemmatizer = SpaCyLemmatizer::new(
            test_python(),
            "de_core_news_sm",
            Some(script),
            dir.path(),
            Duration::from_secs(5),
        );
        assert!(lemmatizer.large_model_available());
        assert!(lemmatizer.large_model_available());
        let count = std::fs::read_to_string(&counter).unwrap();
        assert_eq!(count.matches('x').count(), 1, "model check must be cached");
    }

}
