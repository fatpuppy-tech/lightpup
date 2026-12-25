//! What a Compose file may do without an admin's permission.
//!
//! Compose can mount host folders, share the host's network, run privileged containers and read
//! files on the server. Each of these amounts to control over the server, so only known harmless
//! settings pass. A setting that is missing here is refused, not overlooked.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{AppResult, Error};

/// These read files on the server while Compose loads the file, and leave no trace in the resolved
/// model. They are refused wherever they appear.
const READS_FILES: [&str; 4] = ["env_file", "label_file", "extends", "include"];

const SERVICE_SETTINGS: [&str; 50] = [
    "annotations",
    "attach",
    "cap_drop",
    "command",
    "configs",
    "container_name",
    "cpu_count",
    "cpu_percent",
    "cpu_shares",
    "cpus",
    "cpuset",
    "depends_on",
    "deploy",
    "dns",
    "dns_opt",
    "dns_search",
    "domainname",
    "entrypoint",
    "environment",
    "expose",
    "extra_hosts",
    "healthcheck",
    "hostname",
    "image",
    "init",
    "labels",
    "links",
    "mem_limit",
    "mem_reservation",
    "mem_swappiness",
    "memswap_limit",
    "networks",
    "pids_limit",
    "platform",
    "ports",
    "profiles",
    "pull_policy",
    "read_only",
    "restart",
    "scale",
    "secrets",
    "shm_size",
    "stdin_open",
    "stop_grace_period",
    "stop_signal",
    "tmpfs",
    "tty",
    "ulimits",
    "user",
    "working_dir",
];

/// Variables of LightPup itself that the `docker` command needs. Everything else stays private:
/// a Compose file can print any variable it is given, such as `GITHUB_TOKEN`.
const SYSTEM_VARIABLES: [&str; 14] = [
    "PATH",
    "HOME",
    "XDG_RUNTIME_DIR",
    "SSH_AUTH_SOCK",
    "DOCKER_HOST",
    "DOCKER_CONFIG",
    "DOCKER_CONTEXT",
    "DOCKER_CERT_PATH",
    "DOCKER_TLS_VERIFY",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
];

/// The complete environment for `docker compose`: the application's variables, except those that
/// would change how the command itself works.
pub(super) fn environment(app: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let steers_docker = |name: &str| {
        name != "COMPOSE_PROFILES"
            && ["COMPOSE_", "DOCKER_", "BUILDKIT_", "BUILDX_", "LD_"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
    };
    let system = SYSTEM_VARIABLES
        .iter()
        .filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?)));
    app.into_iter()
        .filter(|(name, _)| !steers_docker(name))
        .chain(system)
        .collect()
}

/// Check the text, before Compose opens any file it refers to.
pub(super) fn check_source(content: &str) -> AppResult<()> {
    let yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(content)
        .map_err(|e| Error::Failed(format!("The Compose file is not valid: {e}")))?;
    match find_key(&yaml, &READS_FILES) {
        Some(key) => refuse(vec![format!("\"{key}\" reads files on the server")]),
        None => Ok(()),
    }
}

fn find_key<'a>(yaml: &serde_yaml_ng::Value, keys: &[&'a str]) -> Option<&'a str> {
    use serde_yaml_ng::Value;
    match yaml {
        Value::Mapping(map) => map.iter().find_map(|(name, value)| {
            let found = keys.iter().find(|key| name.as_str() == Some(key));
            found.copied().or_else(|| find_key(value, keys))
        }),
        Value::Sequence(items) => items.iter().find_map(|item| find_key(item, keys)),
        Value::Tagged(tagged) => find_key(&tagged.value, keys),
        _ => None,
    }
}

/// Check the model as Compose understands it (`docker compose config --format json`).
/// `network` is the project's own network, the only outside one that may be joined.
pub(super) fn check_model(model: &str, project: &str, network: &str) -> AppResult<()> {
    let model: Value = serde_json::from_str(model)
        .map_err(|e| Error::Internal(format!("docker compose config: {e}")))?;
    let mut problems = Vec::new();
    for (name, value) in entries(&model) {
        match name.as_str() {
            "name" | "services" | "volumes" | "networks" | "configs" | "secrets" => {}
            other if other.starts_with("x-") || is_empty(value) => {}
            other => problems.push(format!("\"{other}\" is not allowed")),
        }
    }
    for (name, service) in entries(&model["services"]) {
        for (key, value) in entries(service) {
            if let Some(problem) = check_service(key, value) {
                problems.push(format!("service {name}: {problem}"));
            }
        }
    }
    let own_name = |v: &Value| {
        v["name"]
            .as_str()
            .is_some_and(|n| n.starts_with(&format!("{project}_")))
    };
    let plain_driver =
        |v: &Value, driver: &str| is_empty(&v["driver"]) || v["driver"].as_str() == Some(driver);
    for (name, volume) in entries(&model["volumes"]) {
        let plain = plain_driver(volume, "local") && is_empty(&volume["driver_opts"]);
        if !plain || !own_name(volume) || !is_empty(&volume["external"]) {
            problems.push(format!(
                "volume {name}: only plain volumes of this application are allowed"
            ));
        }
    }
    for (name, item) in entries(&model["networks"]) {
        let plain = plain_driver(item, "bridge") && is_empty(&item["driver_opts"]);
        let own = own_name(item) && is_empty(&item["external"]);
        if !plain || !(own || item["name"].as_str() == Some(network)) {
            problems.push(format!(
                "network {name}: only bridge networks of this application are allowed"
            ));
        }
    }
    for kind in ["configs", "secrets"] {
        for (name, item) in entries(&model[kind]) {
            let known = |key: &str| ["name", "content", "environment"].contains(&key);
            if entries(item).any(|(key, value)| !known(key) && !is_empty(value)) {
                problems.push(format!(
                    "{kind} {name}: only \"content\" and \"environment\" are allowed"
                ));
            }
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    refuse(problems)
}

fn check_service(key: &str, value: &Value) -> Option<String> {
    let text = value.as_str().unwrap_or_default();
    let allowed = match key {
        _ if is_empty(value) => true,
        "volumes" => {
            let plain = |v: &Value| matches!(v["type"].as_str(), Some("volume" | "tmpfs"));
            if !value.as_array().is_some_and(|all| all.iter().all(plain)) {
                return Some("folders of the server cannot be mounted, only named volumes".into());
            }
            true
        }
        "network_mode" => matches!(text, "none" | "bridge") || text.starts_with("service:"),
        "security_opt" => {
            let plain = |v: &Value| v.as_str() == Some("no-new-privileges:true");
            value.as_array().is_some_and(|all| all.iter().all(plain))
        }
        "logging" => {
            let driver = value["driver"].as_str().unwrap_or("json-file");
            ["json-file", "local", "none"].contains(&driver)
        }
        "deploy" => is_empty(&value["resources"]["reservations"]["devices"]),
        _ => SERVICE_SETTINGS.contains(&key),
    };
    (!allowed).then(|| match value {
        Value::String(text) => format!("\"{key}: {text}\" is not allowed"),
        _ => format!("\"{key}\" is not allowed"),
    })
}

fn refuse(problems: Vec<String>) -> AppResult<()> {
    Err(Error::Failed(format!(
        "This Compose file needs access to the server:\n- {}\n\
         Remove this, or ask an admin to turn on \"Allow access to the server\" in the \
         application's settings.",
        problems.join("\n- ")
    )))
}

fn entries(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flatten()
}

/// Not set, or set to what it is by default.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(model: Value) -> Result<(), String> {
        check_model(&model.to_string(), "lightpup-a", "lightpup-p").map_err(|e| e.to_string())
    }

    #[test]
    fn ordinary_files_pass() {
        let model = json!({
            "name": "lightpup-a",
            "x-note": { "anything": 1 },
            "services": { "web": {
                "image": "nginx", "command": null, "privileged": false,
                "environment": { "A": "1" },
                "ports": [{ "target": 80, "published": "8080" }],
                "volumes": [{ "type": "volume", "source": "data", "target": "/d" }],
                "security_opt": ["no-new-privileges:true"],
                "logging": { "driver": "json-file", "options": { "max-size": "10m" } },
                "deploy": { "resources": { "limits": { "memory": "1" } }, "placement": {} },
                "networks": { "default": null }, "user": "1000",
            }},
            "volumes": { "data": { "name": "lightpup-a_data" } },
            "networks": {
                "default": { "name": "lightpup-a_default", "ipam": {} },
                "apps": { "name": "lightpup-p", "external": true },
            },
            "configs": { "c": { "name": "lightpup-a_c", "content": "x" } },
        });
        assert_eq!(check(model), Ok(()));
        check_source("services: {web: {image: nginx, environment: {A: env_file}}}").unwrap();
    }

    #[test]
    fn settings_that_reach_the_server_are_refused() {
        for setting in [
            json!({ "privileged": true }),
            json!({ "network_mode": "host" }),
            json!({ "network_mode": "container:lightpup-db-b" }),
            json!({ "pid": "host" }),
            json!({ "ipc": "host" }),
            json!({ "userns_mode": "host" }),
            json!({ "devices": [{ "source": "/dev/sda" }] }),
            json!({ "cap_add": ["SYS_ADMIN"] }),
            json!({ "security_opt": ["apparmor:unconfined"] }),
            json!({ "volumes_from": ["container:other"] }),
            json!({ "build": { "context": "/" } }),
            json!({ "post_start": [{ "command": ["id"], "privileged": true }] }),
            json!({ "use_api_socket": true }),
            json!({ "something_new": "x" }),
            json!({ "volumes": [{ "type": "bind", "source": "/", "target": "/host" }] }),
            json!({ "volumes": [{ "type": "image", "source": "x", "target": "/x" }] }),
        ] {
            let model = json!({ "services": { "web": setting } });
            assert!(check(model.clone()).is_err(), "{model}");
        }
        for (kind, item) in [
            // A bind mount in disguise.
            (
                "volumes",
                json!({ "name": "lightpup-a_v", "driver_opts": { "o": "bind", "device": "/" } }),
            ),
            // Data of another application.
            ("volumes", json!({ "name": "lightpup-b-data" })),
            (
                "volumes",
                json!({ "name": "lightpup-a_v", "external": true }),
            ),
            (
                "networks",
                json!({ "name": "lightpup-other", "external": true }),
            ),
            (
                "networks",
                json!({ "name": "lightpup-a_n", "driver": "macvlan" }),
            ),
            (
                "configs",
                json!({ "name": "lightpup-a_c", "file": "/etc/shadow" }),
            ),
            ("secrets", json!({ "name": "s", "external": true })),
        ] {
            let model = json!({ kind: { "it": item } });
            assert!(check(model.clone()).is_err(), "{model}");
        }
    }

    #[test]
    fn files_cannot_be_read_while_loading() {
        for source in [
            "include: [/etc/x.yml]",
            "services: {web: {env_file: /root/.env}}",
            "services: {web: {extends: {file: /x.yml, service: a}}}",
            "x-a: &a {env_file: /root/.env}\nservices: {web: {<<: *a}}",
            "services: {web: {\"\\x65nv_file\": /root/.env}}",
            "services: {web: {? env_file : /root/.env}}",
            "services: {web: !override {label_file: /x}}",
            "services: {}\n---\ninclude: [/etc/x.yml]",
        ] {
            assert!(check_source(source).is_err(), "{source}");
        }
    }

    #[test]
    fn docker_gets_only_the_variables_it_should() {
        let app = [
            ("GREETING", "hi"),
            ("PATH", "/evil"),
            ("DOCKER_HOST_X", "x"),
            ("COMPOSE_ENV_FILES", "/root/.env"),
            ("COMPOSE_PROFILES", "extra"),
            ("LD_PRELOAD", "/x.so"),
        ];
        let env = environment(app.map(|(k, v)| (k.into(), v.into())).into());
        assert_eq!(env["GREETING"], "hi");
        assert_eq!(env["COMPOSE_PROFILES"], "extra");
        assert_eq!(env["PATH"], std::env::var("PATH").unwrap());
        for name in ["DOCKER_HOST_X", "COMPOSE_ENV_FILES", "LD_PRELOAD"] {
            assert!(!env.contains_key(name), "{name}");
        }
        // Nothing else of LightPup's own environment.
        let known = |name: &String| {
            SYSTEM_VARIABLES.contains(&name.as_str()) || app.iter().any(|(k, _)| k == name)
        };
        assert!(env.keys().all(known), "{env:?}");
    }
}
