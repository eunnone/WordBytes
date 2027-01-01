use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use crate::config::Config;
use crate::db::Pool;
use crate::i18n::Lang;
use crate::services::dictionary::DictionarySettings;
use crate::services::lemmas::{Lemmatizer, SpaCyLemmatizer};
use crate::shortcuts::Shortcuts;

/// Shared state of all HTTP handlers.
#[derive(Clone)]
pub struct AppState {
    pub pool: Pool,
    pub config: Config,
    /// Lemmatizer provider built from the configuration; shared by handlers.
    pub lemmatizer: Arc<dyn Lemmatizer>,
    lang: Arc<RwLock<Lang>>,
    shortcuts: Arc<RwLock<Shortcuts>>,
    hover_meaning: Arc<AtomicBool>,
    stretch_multiplier_tenths: Arc<RwLock<u32>>,
    dictionary_settings: Arc<RwLock<DictionarySettings>>,
    scan_running: Arc<AtomicBool>,
    library_refresh_running: Arc<AtomicBool>,
}

/// Clears the running-scan flag when dropped, including on error returns
/// and panics, so a failed scan never blocks later scans.
pub struct ScanGuard {
    running: Arc<AtomicBool>,
}

impl Drop for ScanGuard {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

/// Clears the background library-refresh flag when the worker finishes.
pub struct LibraryRefreshGuard {
    running: Arc<AtomicBool>,
}

impl Drop for LibraryRefreshGuard {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

impl AppState {
    /// Builds the state with the initial language and shortcuts; handlers
    /// update them via [`AppState::set_lang`] and
    /// [`AppState::set_shortcuts`].
    pub fn new(pool: Pool, config: Config, lang: Lang, shortcuts: Shortcuts) -> Self {
        let lemmatizer: Arc<dyn Lemmatizer> = Arc::new(SpaCyLemmatizer::from_config(&config));
        Self {
            pool,
            config,
            lemmatizer,
            lang: Arc::new(RwLock::new(lang)),
            shortcuts: Arc::new(RwLock::new(shortcuts)),
            // Plain-hover meanings are on unless the stored setting says otherwise.
            hover_meaning: Arc::new(AtomicBool::new(true)),
            stretch_multiplier_tenths: Arc::new(RwLock::new(
                crate::repo::settings::DEFAULT_STRETCH_MULTIPLIER_TENTHS,
            )),
            dictionary_settings: Arc::new(RwLock::new(DictionarySettings::default())),
            scan_running: Arc::new(AtomicBool::new(false)),
            library_refresh_running: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Replaces the lemmatizer provider (used by tests with fixtures). Pending
    /// requests keep the previous provider via their `Arc` clone.
    pub fn with_lemmatizer(mut self, lemmatizer: Arc<dyn Lemmatizer>) -> Self {
        self.lemmatizer = lemmatizer;
        self
    }

    /// Starts with the stored plain-hover meaning toggle instead of the default.
    pub fn with_hover_meaning(self, enabled: bool) -> Self {
        self.hover_meaning.store(enabled, Ordering::SeqCst);
        self
    }

    /// Whether reader words show their meaning on plain hover (no key pressed).
    pub fn hover_meaning(&self) -> bool {
        self.hover_meaning.load(Ordering::SeqCst)
    }

    /// Sets the plain-hover meaning toggle for subsequent requests.
    pub fn set_hover_meaning(&self, enabled: bool) {
        self.hover_meaning.store(enabled, Ordering::SeqCst);
    }

    /// Starts with the stored violet next-words multiplier (in tenths) instead
    /// of the default.
    pub fn with_stretch_multiplier_tenths(self, tenths: u32) -> Self {
        self.set_stretch_multiplier_tenths(tenths);
        self
    }

    /// Multiplier for the violet next-words reader underline in tenths
    /// (20 = 2, 15 = 1.5; 0 = off).
    pub fn stretch_multiplier_tenths(&self) -> u32 {
        *self
            .stretch_multiplier_tenths
            .read()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Sets the violet next-words multiplier (in tenths) for later requests.
    pub fn set_stretch_multiplier_tenths(&self, tenths: u32) {
        *self
            .stretch_multiplier_tenths
            .write()
            .unwrap_or_else(|error| error.into_inner()) = tenths;
    }

    /// Starts with the stored dictionary templates and active link instead of
    /// the default.
    pub fn with_dictionary_settings(self, settings: DictionarySettings) -> Self {
        self.set_dictionary_settings(settings);
        self
    }

    /// Starts with one dictionary URL template instead of the default.
    pub fn with_dictionary_template(self, template: String) -> Self {
        self.with_dictionary_settings(DictionarySettings::single(template))
    }

    /// Configured dictionary templates and active lookup link.
    pub fn dictionary_settings(&self) -> DictionarySettings {
        self.dictionary_settings
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Active URL template used by the external dictionary lookup buttons.
    pub fn dictionary_template(&self) -> String {
        self.dictionary_settings().active_template().to_string()
    }

    /// Replaces the dictionary templates and active link for later requests.
    pub fn set_dictionary_settings(&self, settings: DictionarySettings) {
        *self
            .dictionary_settings
            .write()
            .unwrap_or_else(|error| error.into_inner()) = settings;
    }

    /// Replaces the dictionary configuration with a single active template.
    pub fn set_dictionary_template(&self, template: String) {
        self.set_dictionary_settings(DictionarySettings::single(template));
    }

    /// Current interface language.
    pub fn lang(&self) -> Lang {
        *self.lang.read().unwrap_or_else(|error| error.into_inner())
    }

    /// Sets the interface language for subsequent requests.
    pub fn set_lang(&self, lang: Lang) {
        *self.lang.write().unwrap_or_else(|error| error.into_inner()) = lang;
    }

    /// Current status keyboard shortcuts.
    pub fn shortcuts(&self) -> Shortcuts {
        *self
            .shortcuts
            .read()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Marks a lemmatize scan as running, or returns `None` when one is
    /// already in progress. Hold the guard until the scan finishes.
    pub fn try_begin_scan(&self) -> Option<ScanGuard> {
        self.scan_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| ScanGuard {
                running: self.scan_running.clone(),
            })
    }

    /// Marks a library refresh as running, or returns `None` when a
    /// background worker is already active. Hold the guard until it finishes.
    pub fn try_begin_library_refresh(&self) -> Option<LibraryRefreshGuard> {
        self.library_refresh_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| LibraryRefreshGuard {
                running: self.library_refresh_running.clone(),
            })
    }

    /// Sets the status keyboard shortcuts for subsequent requests.
    pub fn set_shortcuts(&self, shortcuts: Shortcuts) {
        *self
            .shortcuts
            .write()
            .unwrap_or_else(|error| error.into_inner()) = shortcuts;
    }
}
