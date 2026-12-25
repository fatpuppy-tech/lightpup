CREATE TABLE backups (
    id TEXT PRIMARY KEY,
    application_id TEXT NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,             -- manual, scheduled or before_restore
    status TEXT NOT NULL,           -- running, success or failed
    error TEXT,
    size INTEGER NOT NULL DEFAULT 0, -- bytes
    created_at TEXT NOT NULL,
    finished_at TEXT,
    restore_status TEXT,            -- of the last restore: running, success or failed
    restore_error TEXT,
    restored_at TEXT
);
CREATE INDEX idx_backups_application ON backups(application_id, created_at);

ALTER TABLE applications ADD COLUMN backup_schedule TEXT; -- cron expression, NULL = off
ALTER TABLE applications ADD COLUMN backup_keep INTEGER NOT NULL DEFAULT 7;
