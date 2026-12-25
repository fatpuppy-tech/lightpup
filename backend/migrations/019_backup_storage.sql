-- The copy of a backup in S3-compatible storage. NULL = none, else uploading, stored or failed.
ALTER TABLE backups ADD COLUMN remote_status TEXT;
ALTER TABLE backups ADD COLUMN remote_error TEXT;
