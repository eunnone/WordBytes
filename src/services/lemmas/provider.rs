//! The lemmatizer provider boundary: the orchestration in `mod` depends
//! only on this trait, never on how a provider runs (subprocess today,
//! in-process tomorrow).

use crate::repo::lemmas::{TextEntityEntry, TextLemmaEntry};

/// The parsed output of one lemmatizer run.
#[derive(Debug, Default)]
pub struct LemmatizerOutput {
    pub entries: Vec<TextLemmaEntry>,
    pub entities: Vec<TextEntityEntry>,
}

/// Errors a lemmatizer provider can return. The spaCy subprocess
/// provider currently reports its internal failures (spawn, timeout,
/// script exit) through the `Anyhow` variant; the type exists so
/// providers have a boundary error of their own instead of a raw string.
#[derive(Debug, thiserror::Error)]
pub enum LemmatizerError {
    #[error("{0:#}")]
    Anyhow(#[from] anyhow::Error),
}

/// Result type of provider calls.
pub type Result<T> = std::result::Result<T, LemmatizerError>;

/// A dictionary/lemmatization provider for page texts.
pub trait Lemmatizer: Send + Sync {
    /// Provider/model name recorded in scan fingerprints.
    fn model_name(&self) -> &str;

    /// True when the optional large German model is installed and can be
    /// selected for a scan.
    fn large_model_available(&self) -> bool {
        false
    }

    /// Lemmatizes `(text_id, page content)` records and returns the
    /// per-text entries and named entities.
    fn lemmatize(&self, records: &[(i64, String)]) -> Result<LemmatizerOutput>;

    /// Lemmatizes using the explicitly selected model. Providers that do
    /// not support model selection only accept their configured model.
    fn lemmatize_with(
        &self,
        model: &str,
        records: &[(i64, String)],
    ) -> Result<LemmatizerOutput> {
        if model == self.model_name() {
            self.lemmatize(records)
        } else {
            Err(anyhow::anyhow!("Das Modell {model:?} wird von diesem Lemmatizer nicht unterstützt").into())
        }
    }
}
