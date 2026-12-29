use std::path::PathBuf;

use rusqlite::Connection;

use super::*;

pub(crate) const DB_FILE: &str = "optimization_telemetry.sqlite";

pub(crate) fn db_path() -> PathBuf {
    crate::storage::app_data_dir().join(DB_FILE)
}

pub(crate) fn open_connection() -> rusqlite::Result<Connection> {
    let path = db_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS prompt_cache_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            prompt_tokens INTEGER NOT NULL,
            completion_tokens INTEGER NOT NULL,
            cache_read_tokens INTEGER NOT NULL,
            cache_creation_tokens INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS compaction_decisions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            should_compact INTEGER NOT NULL,
            context_used_percent INTEGER NOT NULL,
            threshold_percent INTEGER NOT NULL,
            reason TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS routing_decisions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            task TEXT NOT NULL,
            current_model TEXT NOT NULL,
            selected_model TEXT NOT NULL,
            fallback_model TEXT NOT NULL,
            reason TEXT NOT NULL,
            estimated_savings_percent INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS token_xray_bucket_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            bucket TEXT NOT NULL,
            tokens INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS redundancy_hash_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            source_id TEXT NOT NULL,
            content_sha256 TEXT NOT NULL,
            estimated_tokens INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS rtk_preset_metadata_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            preset_id TEXT NOT NULL,
            label TEXT NOT NULL,
            command TEXT NOT NULL,
            focus TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS model_routing_evidence_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            run_id TEXT NOT NULL,
            captured_at TEXT NOT NULL,
            task_class TEXT NOT NULL,
            arm TEXT NOT NULL,
            baseline_model TEXT NOT NULL,
            candidate_model TEXT NOT NULL,
            succeeded INTEGER NOT NULL,
            successful_task_cost_microunits INTEGER,
            quality_score_bps INTEGER NOT NULL,
            latency_ms INTEGER NOT NULL,
            follow_up_rework INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS model_routing_decision_references (
            decision_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL UNIQUE,
            captured_at TEXT NOT NULL,
            task_class TEXT NOT NULL,
            arm TEXT NOT NULL,
            decision_stage TEXT NOT NULL,
            routing_mode TEXT NOT NULL,
            evidence_digest TEXT NOT NULL
        );",
    )?;
    scrub_legacy_routing_tasks(&conn)?;
    Ok(conn)
}

/// Older local databases stored free-form task text in the `task` column.
/// Keep that column for on-disk compatibility, but rewrite every value to its
/// bounded class before any legacy row can be returned or retained.
pub(crate) fn scrub_legacy_routing_tasks(conn: &Connection) -> rusqlite::Result<()> {
    let legacy_rows: Vec<(i64, String)> = {
        let mut statement = conn.prepare("SELECT id, task FROM routing_decisions")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, task) in legacy_rows {
        conn.execute(
            "UPDATE routing_decisions SET task = ?1 WHERE id = ?2",
            params![super::super::model_routing::bounded_task_class(&task), id],
        )?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn open_connection_for_tests() -> rusqlite::Result<Connection> {
    open_connection()
}
