//! Requests over real sockets: client -> LightPup -> application.

mod common;

use std::net::SocketAddr;

use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::http::{HeaderMap, Uri};
use axum::routing::{any, get};
use axum::Router;
use common::TestApp;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn serve(router: Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    address
}

/// An application that reports what it was asked, and echoes WebSocket messages.
fn upstream() -> Router {
    let report = |uri: Uri, headers: HeaderMap| async move {
        let header = |name: &str| {
            headers
                .get(name)
                .map_or("-", |v| v.to_str().unwrap())
                .to_string()
        };
        format!(
            "{uri} host={} for={} proto={} te={}",
            header("host"),
            header("x-forwarded-for"),
            header("x-forwarded-proto"),
            header("te"),
        )
    };
    let echo = |ws: WebSocketUpgrade| async {
        ws.on_upgrade(|mut socket| async move {
            while let Some(Ok(message)) = socket.recv().await {
                if let Message::Text(text) = message {
                    socket.send(Message::Text(text)).await.unwrap();
                }
            }
        })
    };
    Router::new().route("/ws", get(echo)).fallback(any(report))
}

/// LightPup with an application `app.test` that is served by [`upstream`].
async fn setup() -> (TestApp, SocketAddr) {
    let app = TestApp::new().await;
    std::fs::create_dir_all(app.dir.path().join("ui")).unwrap();
    std::fs::write(app.dir.path().join("ui/index.html"), "dashboard").unwrap();
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let created = app
        .application(&admin, &project, json!({ "domain": "app.test" }))
        .await;
    let port = serve(upstream()).await.port();
    sqlx::query("UPDATE applications SET port_primary = ?1 WHERE id = ?2")
        .bind(port)
        .bind(created["id"].as_str().unwrap())
        .execute(&app.state.db.pool)
        .await
        .unwrap();
    let address = serve(lightpup::router(app.state.clone())).await;
    (app, address)
}

async fn get_text(address: SocketAddr, host: &str, path: &str) -> (u16, String) {
    let res = reqwest::Client::new()
        .get(format!("http://{address}{path}"))
        .header("Host", host)
        .header("Connection", "te")
        .header("TE", "trailers")
        .send()
        .await
        .unwrap();
    (res.status().as_u16(), res.text().await.unwrap())
}

#[tokio::test]
async fn the_host_decides_between_app_and_dashboard() {
    let (_app, address) = setup().await;
    // Paths LightPup uses itself still belong to the application on its own domain.
    for path in ["/", "/api/projects?x=1", "/health", "/ui/"] {
        let expected = format!("{path} host=app.test for=127.0.0.1 proto=http te=-");
        assert_eq!(get_text(address, "app.test", path).await, (200, expected));
    }
    let (_, body) = get_text(address, "APP.test:3000", "/").await;
    assert!(body.contains("host=APP.test:3000"), "{body}");

    for path in ["/", "/ui/", "/ui/projects/1"] {
        let dashboard = (200, "dashboard".to_string());
        assert_eq!(get_text(address, "localhost", path).await, dashboard);
    }
    assert_eq!(get_text(address, "localhost", "/health").await.1, "OK");
    assert_eq!(get_text(address, "localhost", "/nope").await.0, 404);
}

#[tokio::test]
async fn an_app_that_is_down_gives_a_502() {
    let (app, address) = setup().await;
    sqlx::query("UPDATE applications SET port_primary = 1")
        .execute(&app.state.db.pool)
        .await
        .unwrap();
    assert_eq!(get_text(address, "app.test", "/").await.0, 502);
}

#[tokio::test]
async fn websockets_reach_the_app() {
    let (_app, address) = setup().await;
    let mut stream = TcpStream::connect(address).await.unwrap();
    let request = "GET /ws HTTP/1.1\r\nHost: app.test\r\nConnection: Upgrade\r\n\
                   Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                   Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    while !buf.ends_with(b"\r\n\r\n") {
        buf.push(stream.read_u8().await.unwrap());
    }
    assert!(buf.starts_with(b"HTTP/1.1 101"));

    // A masked text frame "hi" (mask 0), answered by an unmasked one.
    stream
        .write_all(&[0x81, 0x82, 0, 0, 0, 0, b'h', b'i'])
        .await
        .unwrap();
    let mut reply = [0; 4];
    stream.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, &[0x81, 2, b'h', b'i']);
}
