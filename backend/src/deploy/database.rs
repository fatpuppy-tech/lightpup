//! A database container that belongs to one application.

use std::collections::BTreeMap;
use std::time::Duration;

use rand::distributions::{Alphanumeric, DistString};

use super::log::DeployLog;
use super::network_name;
use crate::db::Application;
use crate::docker::{ContainerSpec, ContainerState};
use crate::{AppResult, AppState, Error};

struct Engine {
    image: &'static str,
    port: u16,
    scheme: &'static str,
    data_dir: &'static str,
    /// Names of the image's database, user and password variables.
    env: [&'static str; 3],
    health_command: &'static str,
}

fn engine(kind: &str) -> AppResult<Engine> {
    Ok(match kind {
        "postgres" => Engine {
            image: "postgres:16-alpine",
            port: 5432,
            scheme: "postgres",
            data_dir: "/var/lib/postgresql/data",
            env: ["POSTGRES_DB", "POSTGRES_USER", "POSTGRES_PASSWORD"],
            health_command: "pg_isready -h 127.0.0.1 -U \"$POSTGRES_USER\"",
        },
        // The first start runs a temporary server without networking, so check over TCP.
        "mysql" => Engine {
            image: "mysql:8",
            port: 3306,
            scheme: "mysql",
            data_dir: "/var/lib/mysql",
            env: ["MYSQL_DATABASE", "MYSQL_USER", "MYSQL_PASSWORD"],
            health_command: "mysqladmin ping -h 127.0.0.1 -u\"$MYSQL_USER\" -p\"$MYSQL_PASSWORD\"",
        },
        "mariadb" => Engine {
            image: "mariadb:11",
            port: 3306,
            scheme: "mysql",
            data_dir: "/var/lib/mysql",
            env: ["MARIADB_DATABASE", "MARIADB_USER", "MARIADB_PASSWORD"],
            health_command: "healthcheck.sh --connect --innodb_initialized",
        },
        other => {
            return Err(Error::InvalidInput(format!(
                "Unknown database \"{other}\": use postgres, mysql or mariadb"
            )))
        }
    })
}

/// Also the host name under which the application reaches it.
pub fn container_name(app_id: &str) -> String {
    format!("lightpup-db-{app_id}")
}

/// Connection settings for a new database. They are stored as ordinary environment variables of
/// the application, where the user can see them.
pub fn connection_env(
    kind: &str,
    app_id: &str,
    database: &str,
) -> AppResult<BTreeMap<String, String>> {
    let engine = engine(kind)?;
    let host = container_name(app_id);
    let password = Alphanumeric.sample_string(&mut rand::rngs::OsRng, 24);
    let database: String = database
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(48)
        .collect();
    let database = match database.trim_matches('_') {
        "" => "app",
        // These exist already and belong to the database server.
        "mysql" | "sys" | "information_schema" | "performance_schema" | "postgres"
        | "template0" | "template1" => "app",
        name => name,
    };
    let url = format!(
        "{}://app:{password}@{host}:{}/{database}",
        engine.scheme, engine.port
    );
    Ok([
        ("DATABASE_URL", url),
        ("DB_HOST", host),
        ("DB_PORT", engine.port.to_string()),
        ("DB_NAME", database.to_string()),
        ("DB_USER", "app".to_string()),
        ("DB_PASSWORD", password),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect())
}

/// Shell script for the database's container that writes a dump to its output.
pub fn dump_script(kind: &str) -> AppResult<&'static str> {
    Ok(match kind {
        "postgres" => "exec pg_dump -U \"$POSTGRES_USER\" --no-owner \"$POSTGRES_DB\"",
        "mysql" => {
            "MYSQL_PWD=\"$MYSQL_PASSWORD\" exec mysqldump -h 127.0.0.1 -u\"$MYSQL_USER\" \
             --single-transaction --no-tablespaces --set-gtid-purged=OFF --routines --events \
             \"$MYSQL_DATABASE\""
        }
        "mariadb" => {
            "MYSQL_PWD=\"$MARIADB_PASSWORD\" exec mariadb-dump -h 127.0.0.1 -u\"$MARIADB_USER\" \
             --single-transaction --routines --events \"$MARIADB_DATABASE\""
        }
        other => return Err(Error::InvalidInput(format!("Unknown database \"{other}\""))),
    })
}

/// Shell script that replaces the database with a dump read from its input.
pub fn load_script(kind: &str) -> AppResult<&'static str> {
    Ok(match kind {
        "postgres" => {
            "set -e; export PGUSER=\"$POSTGRES_USER\"; \
             dropdb --if-exists --force \"$POSTGRES_DB\"; createdb \"$POSTGRES_DB\"; \
             exec psql -q -v ON_ERROR_STOP=1 -d \"$POSTGRES_DB\""
        }
        "mysql" => {
            "set -e; export MYSQL_PWD=\"$MYSQL_PASSWORD\"; db=\"$MYSQL_DATABASE\"; \
             mysql -h 127.0.0.1 -u\"$MYSQL_USER\" \
             -e \"DROP DATABASE IF EXISTS \\`$db\\`; CREATE DATABASE \\`$db\\`\" </dev/null; \
             exec mysql -h 127.0.0.1 -u\"$MYSQL_USER\" \"$db\""
        }
        "mariadb" => {
            "set -e; export MYSQL_PWD=\"$MARIADB_PASSWORD\"; db=\"$MARIADB_DATABASE\"; \
             mariadb -h 127.0.0.1 -u\"$MARIADB_USER\" \
             -e \"DROP DATABASE IF EXISTS \\`$db\\`; CREATE DATABASE \\`$db\\`\" </dev/null; \
             exec mariadb -h 127.0.0.1 -u\"$MARIADB_USER\" \"$db\""
        }
        other => return Err(Error::InvalidInput(format!("Unknown database \"{other}\""))),
    })
}

/// Start the database if needed and wait until it accepts connections.
pub async fn ensure_running(state: &AppState, app: &Application) -> AppResult<()> {
    let mut log = DeployLog::new(state.db.clone(), None);
    start(state, app, &app.id, &mut log).await
}

/// Like [`ensure_running`], and tell the deployment log about it. `owner_id` is the application, or
/// a preview of it that has its own database.
pub(super) async fn start(
    state: &AppState,
    app: &Application,
    owner_id: &str,
    log: &mut DeployLog,
) -> AppResult<()> {
    let docker = state.docker()?;
    let engine = engine(app.database_kind.as_deref().unwrap_or_default())?;
    let name = container_name(owner_id);
    match docker.container_state(&name).await? {
        ContainerState::Healthy => return Ok(()),
        ContainerState::Running => {}
        ContainerState::Stopped => {
            log.line("Starting the database").await;
            docker.start_container(&name).await?;
        }
        ContainerState::Missing => {
            log.line(&format!("Creating the database ({})", engine.image))
                .await;
            if !docker.image_exists(engine.image).await {
                docker
                    .pull_image(engine.image)
                    .await
                    .map_err(|e| Error::Failed(format!("Could not pull {}: {e}", engine.image)))?;
            }
            let app_env = state.db.get_deploy_env(app).await?;
            let mut env = BTreeMap::new();
            for (target, source) in engine.env.iter().zip(["DB_NAME", "DB_USER", "DB_PASSWORD"]) {
                let value = app_env.get(source).ok_or_else(|| {
                    Error::Failed(format!("{source} is missing from the environment"))
                })?;
                env.insert(target.to_string(), value.clone());
            }
            match engine.image {
                "mysql:8" => env.insert("MYSQL_RANDOM_ROOT_PASSWORD".into(), "yes".into()),
                "mariadb:11" => env.insert("MARIADB_RANDOM_ROOT_PASSWORD".into(), "yes".into()),
                _ => None,
            };
            docker
                .run(&ContainerSpec {
                    name: name.clone(),
                    image: engine.image.to_string(),
                    env,
                    volumes: vec![(name.clone(), engine.data_dir.to_string())],
                    network: network_name(app),
                    health_command: Some(engine.health_command.to_string()),
                    ..Default::default()
                })
                .await?;
        }
    }
    log.line("Waiting for the database").await;
    for _ in 0..90 {
        if docker.container_state(&name).await? == ContainerState::Healthy {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Err(Error::Failed(format!(
        "The database did not become ready. Its last output:\n{}",
        docker.container_logs(&name, 20).await?
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_names_are_safe() {
        for (app, expected) in [
            ("My Blog", "my_blog"),
            ("--", "app"),
            ("MySQL", "app"),
            ("postgres", "app"),
        ] {
            let env = connection_env("mysql", "id", app).unwrap();
            assert_eq!(env["DB_NAME"], expected);
            assert!(env["DATABASE_URL"].ends_with(&format!(":3306/{expected}")));
        }
    }

    #[test]
    fn connection_settings() {
        let env = connection_env("mariadb", "abc", "My Shop!").unwrap();
        assert_eq!(env["DB_NAME"], "my_shop");
        assert_eq!(env["DB_HOST"], "lightpup-db-abc");
        assert_eq!(env["DB_PORT"], "3306");
        let password = &env["DB_PASSWORD"];
        assert_eq!(
            env["DATABASE_URL"],
            format!("mysql://app:{password}@lightpup-db-abc:3306/my_shop")
        );
        assert_eq!(
            connection_env("postgres", "a", "??").unwrap()["DB_NAME"],
            "app"
        );
        assert!(connection_env("oracle", "a", "x").is_err());
    }
}
