-- Previews: build log, and the GitHub pull request that created them.
ALTER TABLE preview_environments ADD COLUMN logs TEXT;
ALTER TABLE preview_environments ADD COLUMN pull_request INTEGER;

-- Create a preview for every pull request of the application's repository.
ALTER TABLE applications ADD COLUMN preview_pull_requests INTEGER NOT NULL DEFAULT 0;

-- Variables that only previews get. They win over those of the application and project.
CREATE TABLE preview_env (
    application_id TEXT NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (application_id, key)
);
