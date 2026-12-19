use crate::error::StudioError;
use crate::paths;
use rusqlite::Connection;
use std::sync::OnceLock;

static DB_POOL: OnceLock<parking_lot::Mutex<Connection>> = OnceLock::new();

static INIT: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

pub fn get_connection() -> Result<&'static parking_lot::Mutex<Connection>, StudioError> {
    if let Some(pool) = DB_POOL.get() {
        return Ok(pool);
    }
    // one opener at a time: two threads opening at once would run the schema DDL on two connections and one
    // would fail with "database is locked"
    let _guard = INIT.lock();
    if let Some(pool) = DB_POOL.get() {
        return Ok(pool);
    }

    let path = paths::db_path();
    let conn = Connection::open(&path).map_err(|e| StudioError::Db(e.to_string()))?;

    // Enable WAL mode & foreign keys
    conn.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        "#,
    )?;

    init_schema(&conn)?;

    let mutex = parking_lot::Mutex::new(conn);
    let _ = DB_POOL.set(mutex);
    Ok(DB_POOL.get().expect("DB pool initialized"))
}

fn init_schema(conn: &Connection) -> Result<(), StudioError> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS jobs (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            lane TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            ref_id TEXT,
            args TEXT NOT NULL DEFAULT '{}',
            state TEXT NOT NULL,
            priority INTEGER NOT NULL DEFAULT 0,
            progress REAL NOT NULL DEFAULT 0,
            message TEXT NOT NULL DEFAULT '',
            result TEXT,
            detail TEXT,
            created_at INTEGER NOT NULL,
            started_at INTEGER NOT NULL DEFAULT 0,
            finished_at INTEGER NOT NULL DEFAULT 0,
            heartbeat INTEGER NOT NULL DEFAULT 0,
            worker TEXT NOT NULL DEFAULT '',
            attempts INTEGER NOT NULL DEFAULT 0,
            cancel_requested INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_jobs_state_lane ON jobs(state, lane, priority, created_at);
        CREATE INDEX IF NOT EXISTS idx_jobs_ref ON jobs(ref_id);
        CREATE INDEX IF NOT EXISTS idx_jobs_created ON jobs(created_at);

        CREATE TABLE IF NOT EXISTS asset_uses (
            id TEXT PRIMARY KEY,
            asset_ref TEXT NOT NULL,
            sha256 TEXT NOT NULL DEFAULT '',
            source TEXT NOT NULL DEFAULT '',
            used_in TEXT NOT NULL,
            target_id TEXT NOT NULL DEFAULT '',
            path TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_asset_uses_ref ON asset_uses(asset_ref);
        CREATE INDEX IF NOT EXISTS idx_asset_uses_target ON asset_uses(target_id);

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS projects (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            target_audience TEXT NOT NULL DEFAULT '',
            output_language TEXT NOT NULL DEFAULT 'id',
            default_tone TEXT NOT NULL DEFAULT 'professional',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS project_bibles (
            project_id TEXT PRIMARY KEY,
            voice_sample TEXT NOT NULL DEFAULT '',
            core_facts TEXT NOT NULL DEFAULT '',
            key_terms TEXT NOT NULL DEFAULT '',
            stories TEXT NOT NULL DEFAULT '',
            guidelines TEXT NOT NULL DEFAULT '',
            updated_at INTEGER NOT NULL,
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS documents (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            parent_id TEXT,
            title TEXT NOT NULL,
            doc_type TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'draft',
            word_count INTEGER NOT NULL DEFAULT 0,
            meta TEXT NOT NULL DEFAULT '{}',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS blocks (
            id TEXT PRIMARY KEY,
            document_id TEXT NOT NULL,
            parent_id TEXT,
            block_type TEXT NOT NULL,
            position INTEGER NOT NULL,
            content TEXT NOT NULL,
            meta TEXT NOT NULL DEFAULT '{}',
            updated_at INTEGER NOT NULL,
            FOREIGN KEY (document_id) REFERENCES documents(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS prompt_templates (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            category TEXT NOT NULL,
            system_prompt TEXT NOT NULL,
            user_prompt TEXT NOT NULL,
            variables TEXT NOT NULL DEFAULT '[]',
            is_favorite INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS ai_runs (
            id TEXT PRIMARY KEY,
            project_id TEXT,
            document_id TEXT,
            model TEXT NOT NULL,
            prompt_tokens INTEGER NOT NULL DEFAULT 0,
            completion_tokens INTEGER NOT NULL DEFAULT 0,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'done',
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS content_campaigns (
            id TEXT PRIMARY KEY,
            project_id TEXT,
            title TEXT NOT NULL,
            source_type TEXT NOT NULL,
            source_content TEXT NOT NULL,
            source_url TEXT,
            status TEXT NOT NULL DEFAULT 'draft',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE SET NULL
        );

        CREATE TABLE IF NOT EXISTS content_assets (
            id TEXT PRIMARY KEY,
            campaign_id TEXT NOT NULL,
            channel TEXT NOT NULL,
            title TEXT NOT NULL,
            content TEXT NOT NULL,
            meta TEXT NOT NULL DEFAULT '{}',
            status TEXT NOT NULL DEFAULT 'draft',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            FOREIGN KEY (campaign_id) REFERENCES content_campaigns(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_documents_project ON documents(project_id);
        CREATE INDEX IF NOT EXISTS idx_blocks_document ON blocks(document_id, position);
        CREATE INDEX IF NOT EXISTS idx_campaigns_project ON content_campaigns(project_id);
        CREATE INDEX IF NOT EXISTS idx_assets_campaign ON content_assets(campaign_id);

        CREATE TABLE IF NOT EXISTS publishing_channels (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            channel_type TEXT NOT NULL,
            is_active INTEGER NOT NULL DEFAULT 1,
            endpoint_url TEXT,
            credentials_json TEXT NOT NULL DEFAULT '{}',
            config_json TEXT NOT NULL DEFAULT '{}',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS content_schedules (
            id TEXT PRIMARY KEY,
            campaign_id TEXT NOT NULL,
            asset_id TEXT NOT NULL,
            channel TEXT NOT NULL,
            target_platform TEXT NOT NULL,
            scheduled_at INTEGER NOT NULL,
            status TEXT NOT NULL DEFAULT 'queued',
            retry_count INTEGER NOT NULL DEFAULT 0,
            max_retries INTEGER NOT NULL DEFAULT 3,
            last_error TEXT,
            published_url TEXT,
            tracking_token TEXT UNIQUE NOT NULL,
            channel_config_json TEXT NOT NULL DEFAULT '{}',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            FOREIGN KEY (campaign_id) REFERENCES content_campaigns(id) ON DELETE CASCADE,
            FOREIGN KEY (asset_id) REFERENCES content_assets(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_schedules_poll ON content_schedules(status, scheduled_at);
        CREATE INDEX IF NOT EXISTS idx_schedules_campaign ON content_schedules(campaign_id);
        "#,
    )?;

    // Insert default settings if absent
    conn.execute(
        r#"INSERT OR IGNORE INTO settings (key, value) VALUES ('ai_base_url', 'http://localhost:20128/v1')"#,
        [],
    )?;
    conn.execute(
        r#"INSERT OR IGNORE INTO settings (key, value) VALUES ('ai_model', 'gpt-4o')"#,
        [],
    )?;
    conn.execute(
        r#"INSERT OR IGNORE INTO settings (key, value) VALUES ('ai_api_key', '')"#,
        [],
    )?;
    conn.execute(
        r#"INSERT OR IGNORE INTO settings (key, value) VALUES ('theme', 'dark')"#,
        [],
    )?;

    Ok(())
}
