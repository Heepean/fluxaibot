CREATE TABLE IF NOT EXISTS project_memory (
    id TEXT PRIMARY KEY,
    project_key TEXT NOT NULL,
    content TEXT NOT NULL,
    tags TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_project_memory_project_updated
    ON project_memory(project_key, updated_at DESC);
