use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::Context;

use crate::config::Config;

pub mod config;
pub mod db;
pub mod domain;
pub mod grammar;
pub mod i18n;
pub mod models;
pub mod repo;
pub mod services;
pub mod shortcuts;
pub mod text;
pub mod web;

#[cfg(test)]
pub(crate) mod test_support;

#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod test_fixtures;

/// Starts the local HTTP server and blocks until it is shut down.
pub async fn run(config: Config) -> anyhow::Result<()> {
    ensure_seed_database(&config.db_path, config.seed_db_path.as_deref())?;
    let pool = db::init_pool(&config.db_path)?;
    let (lang, shortcuts, hover_meaning, stretch_multiplier_tenths, dictionary_settings) = {
        let mut conn = pool
            .get()
            .context("database connection could not be acquired")?;
        db::run_migrations(&mut conn)?;
        crate::services::sync_term_positions(&mut conn)?;
        let changed = crate::services::families::normalize_families(&conn)
            .context("vocabulary family statuses could not be repaired")?;
        if changed > 0 {
            tracing::info!("{changed} vocabulary rows repaired to their family status");
        }
        if crate::repo::SettingsRepo::new(&conn).likely_names_backfill_pending()? {
            match crate::services::library_stats::mark_all_texts_dirty(&conn, true, false) {
                Ok(()) => {
                    crate::repo::SettingsRepo::new(&conn).clear_likely_names_backfill()?;
                    tracing::info!(
                        "Library status bars will refresh on the next Library visit"
                    );
                }
                Err(error) => {
                    tracing::warn!("library status bar backfill failed: {error:#}");
                }
            }
        }
        let settings = crate::repo::SettingsRepo::new(&conn);
        let lang = settings.get_language().unwrap_or_default();
        let shortcuts = settings.get_shortcuts().unwrap_or_default();
        let hover_meaning = settings.get_reader_hover_meaning().unwrap_or(true);
        let stretch_multiplier_tenths = settings
            .get_reader_stretch_multiplier_tenths()
            .unwrap_or(crate::repo::settings::DEFAULT_STRETCH_MULTIPLIER_TENTHS);
        let dictionary_settings = settings.get_dictionary_settings().unwrap_or_default();
        (
            lang,
            shortcuts,
            hover_meaning,
            stretch_multiplier_tenths,
            dictionary_settings,
        )
    };
    tracing::info!("database ready: {}", config.db_path.display());

    let removed =
        cleanup_abandoned_uploads(config.tmp_dir.as_path(), Duration::from_secs(24 * 60 * 60));
    if removed > 0 {
        tracing::info!("{removed} abandoned uploads cleaned up");
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("port {addr} could not be bound"))?;

    tracing::info!("WordBytes is running at http://localhost:{}", config.port);

    if config.open_browser {
        let url = format!("http://localhost:{}/", config.port);
        if let Err(error) = open::that(&url) {
            tracing::warn!("browser could not be opened: {error}");
        }
    }

    let state = web::state::AppState::new(pool, config, lang, shortcuts)
        .with_hover_meaning(hover_meaning)
        .with_stretch_multiplier_tenths(stretch_multiplier_tenths)
        .with_dictionary_settings(dictionary_settings);

    axum::serve(listener, web::router(state))
        .await
        .context("HTTP server failed")?;

    Ok(())
}

/// Copies a shipped `wordbytes.seed.db` to the live DB path on first launch
/// (only when the live DB does not exist yet). Existing databases are never
/// touched, so upgrades keep user vocabulary and progress. When
/// `seed_db_path` is `Some`, the seed is read from that location (used when
/// the live DB lives in a separate user-data directory); otherwise it is
/// looked up beside the live DB.
pub fn ensure_seed_database(db_path: &Path, seed_db_path: Option<&Path>) -> anyhow::Result<bool> {
    if db_path.exists() {
        return Ok(false);
    }
    let dir = match db_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let seed = match seed_db_path {
        Some(path) => path.to_path_buf(),
        None => dir.join("wordbytes.seed.db"),
    };
    if seed == db_path || !seed.exists() {
        return Ok(false);
    }
    std::fs::create_dir_all(dir)
        .with_context(|| format!("Datenverzeichnis {} konnte nicht angelegt werden", dir.display()))?;
    let temp = dir.join("wordbytes.db.copying");
    let _ = std::fs::remove_file(&temp);
    std::fs::copy(&seed, &temp)
        .with_context(|| format!("Seed-Datenbank {} konnte nicht kopiert werden", seed.display()))?;
    // `fs::copy` also copies permission bits. A seed shipped inside a
    // read-only app folder (for example /opt or a macOS .app bundle) is
    // therefore read-only itself; the live database must still be writable.
    let mut permissions = std::fs::metadata(&temp)
        .with_context(|| format!("Seed-Datenbank {} konnte nicht gelesen werden", temp.display()))?
        .permissions();
    permissions.set_readonly(false);
    std::fs::set_permissions(&temp, permissions)
        .with_context(|| format!("Seed-Datenbank {} konnte nicht beschreibbar gemacht werden", temp.display()))?;
    std::fs::rename(&temp, db_path)
        .with_context(|| format!("Seed-Datenbank konnte nicht nach {} kopiert werden", db_path.display()))?;
    Ok(true)
}

/// Removes temporary files from an upload directory that are older than
/// `max_age`. Errors are deliberately ignored: an old upload that cannot be
/// cleaned up must not prevent startup.
pub fn cleanup_abandoned_uploads(dir: impl AsRef<Path>, max_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0;
    for entry in entries.flatten() {
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if !metadata.is_file() {
            continue;
        }
        let modified = match metadata.modified() {
            Ok(modified) => modified,
            Err(_) => continue,
        };
        let age = now.duration_since(modified).unwrap_or_default();
        if age > max_age && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, FileTimes};

    #[test]
    fn abandoned_uploads_are_removed_and_fresh_ones_kept() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("alt.csv");
        let fresh = dir.path().join("neu.csv");
        let old_file = File::create(&old).unwrap();
        old_file
            .set_times(
                FileTimes::new()
                    .set_modified(SystemTime::now() - Duration::from_secs(25 * 60 * 60)),
            )
            .unwrap();
        File::create(&fresh).unwrap();

        let removed = cleanup_abandoned_uploads(dir.path(), Duration::from_secs(24 * 60 * 60));
        assert_eq!(removed, 1);
        assert!(!old.exists());
        assert!(fresh.exists());
    }

    #[test]
    fn missing_upload_directory_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("fehlt");
        assert_eq!(
            cleanup_abandoned_uploads(&missing, Duration::from_secs(24 * 60 * 60)),
            0
        );
    }

    #[test]
    fn seed_database_is_copied_only_when_live_db_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let seed = dir.path().join("wordbytes.seed.db");
        let live = dir.path().join("wordbytes.db");
        std::fs::write(&seed, b"seed-content").unwrap();

        assert!(ensure_seed_database(&live, None).unwrap());
        assert_eq!(std::fs::read(&live).unwrap(), b"seed-content");

        std::fs::write(&live, b"user-content").unwrap();
        assert!(!ensure_seed_database(&live, None).unwrap());
        assert_eq!(std::fs::read(&live).unwrap(), b"user-content");
    }

    #[test]
    fn missing_seed_database_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("wordbytes.db");
        assert!(!ensure_seed_database(&live, None).unwrap());
        assert!(!live.exists());
    }

    #[test]
    fn seed_database_can_live_outside_the_target_data_directory() {
        let app = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let seed = app.path().join("wordbytes.seed.db");
        let live = data.path().join("nested").join("wordbytes.db");
        std::fs::write(&seed, b"portable-seed").unwrap();

        assert!(ensure_seed_database(&live, Some(&seed)).unwrap());
        assert_eq!(std::fs::read(&live).unwrap(), b"portable-seed");
        assert!(!ensure_seed_database(&live, Some(&seed)).unwrap());
    }

    #[test]
    fn read_only_seed_creates_a_writable_live_database() {
        let dir = tempfile::tempdir().unwrap();
        let seed = dir.path().join("wordbytes.seed.db");
        let live = dir.path().join("data").join("wordbytes.db");
        std::fs::write(&seed, b"readonly-seed").unwrap();
        let mut seed_permissions = std::fs::metadata(&seed).unwrap().permissions();
        seed_permissions.set_readonly(true);
        std::fs::set_permissions(&seed, seed_permissions).unwrap();

        assert!(ensure_seed_database(&live, Some(&seed)).unwrap());
        assert_eq!(std::fs::read(&live).unwrap(), b"readonly-seed");
        let live_permissions = std::fs::metadata(&live).unwrap().permissions();
        assert!(
            !live_permissions.readonly(),
            "the live database must be writable even when the seed is read-only"
        );

        let mut seed_permissions = std::fs::metadata(&seed).unwrap().permissions();
        seed_permissions.set_readonly(false);
        std::fs::set_permissions(&seed, seed_permissions).unwrap();
    }
}
