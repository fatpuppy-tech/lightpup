-- An admin has to allow Compose files that reach outside their containers.
ALTER TABLE applications ADD COLUMN compose_host_access INTEGER NOT NULL DEFAULT 0;
