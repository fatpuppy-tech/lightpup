-- Variables now live in two places only: the project and the application.
-- An application's default environment used to win over its own variables, so its values are kept.
-- Other environments were never used by a deployment.

INSERT OR REPLACE INTO application_env (application_id, key, value)
SELECT e.application_id, v.key,
       CASE v.type WHEN 'true' THEN 'true' WHEN 'false' THEN 'false' ELSE CAST(v.value AS TEXT) END
FROM application_environments e,
     json_each(CASE WHEN json_valid(e.env_vars) THEN e.env_vars ELSE '{}' END) v
WHERE e.is_default = 1
  AND e.application_id IN (SELECT id FROM applications)
  AND v.type IN ('text', 'integer', 'real', 'true', 'false');

DROP TABLE application_environments;
DROP TABLE environments;
