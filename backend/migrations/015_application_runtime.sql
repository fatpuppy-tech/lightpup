-- Application foreign keys, host ports, volumes, and the exact image of each deployment.
--
-- 014 rebuilt `applications` without foreign keys, so deleting a project left its
-- applications (and their deployments, env vars, ...) behind. Restore the constraints.
-- Migrations run with foreign_keys=OFF (see Database::connect), so DROP TABLE does not cascade.

CREATE TABLE applications_new (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    domain TEXT,
    image TEXT NOT NULL,
    port INTEGER NOT NULL DEFAULT 80, -- port the app listens on inside its container
    port_primary INTEGER NOT NULL,    -- host port of the "primary" slot
    port_staging INTEGER NOT NULL,    -- host port of the "secondary" slot
    live_slot TEXT NOT NULL DEFAULT 'primary',
    status TEXT NOT NULL DEFAULT 'stopped',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    repo_url TEXT,
    repo_branch TEXT,
    dockerfile_path TEXT,
    dockerfile_content TEXT,
    docker_compose_content TEXT,
    build_type TEXT NOT NULL DEFAULT 'static',
    node_id TEXT REFERENCES nodes(id) ON DELETE SET NULL,
    live_deployment_id TEXT,
    health_path TEXT,
    health_timeout_secs INTEGER,
    volumes TEXT,      -- one `name:/path/in/container` per line
    database_kind TEXT -- managed database: postgres, mysql or mariadb
);

INSERT INTO applications_new
SELECT id, project_id, name, domain, image, COALESCE(port, 80), COALESCE(port, 80),
    COALESCE(port_staging, COALESCE(port, 80) + 1),
    COALESCE(live_slot, 'primary'), COALESCE(status, 'stopped'), created_at, updated_at,
    repo_url, repo_branch, dockerfile_path, dockerfile_content, docker_compose_content,
    COALESCE(build_type, 'static'),
    CASE WHEN node_id IN (SELECT id FROM nodes) THEN node_id END,
    live_deployment_id, health_path, health_timeout_secs, NULL, NULL
FROM applications;

DROP TABLE applications;
ALTER TABLE applications_new RENAME TO applications;

CREATE INDEX idx_applications_project ON applications(project_id);
CREATE INDEX idx_applications_node ON applications(node_id);
CREATE INDEX idx_applications_domain ON applications(domain);

-- Lets "release" run exactly what an earlier deployment ran.
ALTER TABLE deployments ADD COLUMN image TEXT;
