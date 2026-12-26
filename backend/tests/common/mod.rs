//! Drives the real router in-process, on a temporary data directory and without Docker.
#![allow(dead_code)]

use axum::body::{to_bytes, Body};
use axum::http::{header, Method, Request, StatusCode};
use lightpup::{router, AppState, Config};
use serde_json::{json, Value};
use tower::ServiceExt;

pub struct TestApp {
    pub state: AppState,
    pub dir: tempfile::TempDir,
}

pub type Reply = (StatusCode, Value);

impl TestApp {
    pub async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            https_listen: Some("127.0.0.1:443".parse().unwrap()),
            acme_directory: "http://127.0.0.1:1".into(),
            acme_root: None,
            data_dir: dir.path().join("data"),
            backup_dir: dir.path().join("backups"),
            ui_dir: dir.path().join("ui"),
            app_url: "http://ui.test".into(),
            preview_domain: "preview.test".into(),
        };
        let state = AppState::with_docker(config, None).await.unwrap();
        Self { state, dir }
    }

    pub async fn send(&self, req: Request<Body>) -> axum::response::Response {
        router(self.state.clone()).oneshot(req).await.unwrap()
    }

    /// `session` is a cookie value from [`TestApp::login`], or "" for an anonymous request.
    pub async fn call(&self, session: &str, method: Method, path: &str, body: Value) -> Reply {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::COOKIE, session)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = self.send(req).await;
        let status = res.status();
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    pub async fn get(&self, session: &str, path: &str) -> Reply {
        self.call(session, Method::GET, path, Value::Null).await
    }

    pub async fn post(&self, session: &str, path: &str, body: Value) -> Reply {
        self.call(session, Method::POST, path, body).await
    }

    pub async fn login(&self, username: &str) -> String {
        let req = Request::post("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "username": username, "password": "password123" }).to_string(),
            ))
            .unwrap();
        let res = self.send(req).await;
        assert_eq!(res.status(), StatusCode::OK);
        let cookie = res.headers()[header::SET_COOKIE].to_str().unwrap();
        cookie.split(';').next().unwrap().to_string()
    }

    /// First-run setup; returns the admin session.
    pub async fn admin(&self) -> String {
        let body = json!({ "username": "admin", "password": "password123" });
        let (status, _) = self.post("", "/api/auth/setup", body).await;
        assert_eq!(status, StatusCode::CREATED);
        self.login("admin").await
    }

    pub async fn user(&self, admin: &str, name: &str, role: &str) -> String {
        let body = json!({ "username": name, "password": "password123", "role": role });
        let (status, _) = self.post(admin, "/api/users", body).await;
        assert_eq!(status, StatusCode::CREATED);
        self.login(name).await
    }

    pub async fn project(&self, session: &str, name: &str) -> String {
        let (status, body) = self
            .post(session, "/api/projects", json!({ "name": name }))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["id"].as_str().unwrap().to_string()
    }

    pub async fn application(&self, session: &str, project_id: &str, extra: Value) -> Value {
        let mut body = json!({ "name": "web", "image": "nginx", "port": 8080 });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let path = format!("/api/projects/{project_id}/applications");
        let (status, body) = self.post(session, &path, body).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }
}

/// Serve on a free local port, for tests that need real connections.
pub async fn serve(router: axum::Router) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let service = router.into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    address
}
