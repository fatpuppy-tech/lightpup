-- Migration 014: Add project_id to applications and create app_environments table

-- Step 1: Create application_environments table
CREATE TABLE IF NOT EXISTS application_environments (
    id TEXT PRIMARY KEY,
    application_id TEXT NOT NULL,
    name TEXT NOT NULL,
    env_vars TEXT DEFAULT '{}',
    is_default INTEGER DEFAULT 0,
    created_at TEXT NOT NULL,
    FOREIGN KEY (application_id) REFERENCES applications(id) ON DELETE CASCADE
);

-- Step 2: Add project_id column
ALTER TABLE applications ADD COLUMN project_id TEXT;

-- Step 3: Create temp table with app->env->project mapping BEFORE dropping environment_id
CREATE TEMP TABLE app_env_map AS 
SELECT a.id as app_id, e.project_id, e.id as env_id, e.name as env_name, e.created_at as env_created_at
FROM applications a 
JOIN environments e ON a.environment_id = e.id;

-- Step 4: Update applications with project_id
UPDATE applications SET project_id = (
    SELECT project_id FROM app_env_map WHERE app_id = applications.id
) WHERE id IN (SELECT app_id FROM app_env_map);

-- Step 5: Create default app environments BEFORE dropping environment_id
INSERT INTO application_environments (id, application_id, name, env_vars, is_default, created_at)
SELECT env_id || '-' || app_id, app_id, env_name, '{}', 1, env_created_at
FROM app_env_map;

-- Step 6: Drop temp table
DROP TABLE app_env_map;

-- Step 7: Create new table without environment_id
CREATE TABLE applications_new (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    name TEXT NOT NULL,
    domain TEXT,
    image TEXT NOT NULL,
    port INTEGER DEFAULT 80,
    port_staging INTEGER,
    live_slot TEXT DEFAULT 'primary',
    status TEXT DEFAULT 'stopped',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    repo_url TEXT,
    repo_branch TEXT,
    dockerfile_path TEXT,
    dockerfile_content TEXT,
    docker_compose_content TEXT,
    build_type TEXT DEFAULT 'static',
    node_id TEXT,
    live_deployment_id TEXT,
    health_path TEXT,
    health_timeout_secs INTEGER
);

-- Step 8: Copy data
INSERT INTO applications_new SELECT id, project_id, name, domain, image, port, 
    port_staging, live_slot, status, created_at, updated_at, repo_url, repo_branch,
    dockerfile_path, dockerfile_content, docker_compose_content, build_type, node_id,
    live_deployment_id, health_path, health_timeout_secs FROM applications;

-- Step 9: Swap tables
DROP TABLE applications;
ALTER TABLE applications_new RENAME TO applications;

-- Step 10: Indexes
CREATE INDEX idx_app_environments_application ON application_environments(application_id);
CREATE INDEX idx_applications_project ON applications(project_id);
