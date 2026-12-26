//! Reverse proxy: requests for the domain of an application or preview go to its container.

use std::net::SocketAddr;
use std::sync::LazyLock;

use axum::{
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{header, uri::Uri, HeaderMap, HeaderValue, StatusCode, Version},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use hyper_util::client::legacy::{connect::HttpConnector, Client};
use hyper_util::rt::{TokioExecutor, TokioIo};

use crate::tls::IsHttps;
use crate::{AppResult, AppState, Error};

/// Shared, so connections to containers are reused.
static CLIENT: LazyLock<Client<HttpConnector, Body>> =
    LazyLock::new(|| Client::builder(TokioExecutor::new()).build_http());

/// Middleware in front of everything else.
pub async fn route_by_host(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    if req.headers().get(header::HOST).is_none() {
        // HTTP/2 sends the host as part of the URI instead.
        let authority = req.uri().authority().map(|a| a.as_str().to_string());
        if let Some(Ok(host)) = authority.map(HeaderValue::try_from) {
            req.headers_mut().insert(header::HOST, host);
        }
    }
    if let Some(answer) = state.tls.challenge_answer(req.uri().path()) {
        return answer.into_response();
    }
    let Some(host) = hostname(&req) else {
        return next.run(req).await;
    };
    if let Some(redirect) = redirect_to_https(&state, &host, &req) {
        return redirect;
    }
    match target_port(&state, &host).await {
        Ok(Some(port)) => forward(req, port).await,
        Ok(None) => next.run(req).await,
        Err(e) => e.into_response(),
    }
}

/// The requested host name in lowercase, without port.
fn hostname(req: &Request) -> Option<String> {
    let host = req.headers().get(header::HOST)?.to_str().ok()?;
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    Some(name.trim_end_matches('.').to_ascii_lowercase())
}

/// Domains with a certificate are only served over HTTPS. The redirect is temporary, because browsers
/// would remember a permanent one even after HTTPS is turned off.
fn redirect_to_https(state: &AppState, host: &str, req: &Request) -> Option<Response> {
    let port = state.config.https_listen?.port();
    let IsHttps(https) = IsHttps::of(req.extensions(), req.headers());
    if https || !state.tls.is_secured(host) {
        return None;
    }
    let path = req.uri().path_and_query().map_or("/", |p| p.as_str());
    let port = match port {
        443 => String::new(),
        port => format!(":{port}"),
    };
    Some(Redirect::temporary(&format!("https://{host}{port}{path}")).into_response())
}

/// The local port serving `host`, or `None` if it is not one of ours.
async fn target_port(state: &AppState, host: &str) -> AppResult<Option<u16>> {
    if let Some(app) = state.db.get_application_by_domain(host).await? {
        return Ok(Some(app.live_port()));
    }
    if let Some(port) = state.db.get_preview_port(host).await? {
        return Ok(Some(port));
    }
    let name = host.strip_suffix(state.config.preview_domain.as_str());
    let is_preview = name.is_some_and(|n| n.ends_with('.'));
    if is_preview && state.config.app_host().as_deref() != Some(host) {
        return Err(Error::NotFound(
            "This preview does not exist, or its first build has not finished yet".into(),
        ));
    }
    Ok(None)
}

async fn forward(mut req: Request, port: u16) -> Response {
    let path = req.uri().path_and_query().map_or("/", |p| p.as_str());
    let Ok(uri) = format!("http://127.0.0.1:{port}{path}").parse::<Uri>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let client_ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| address.ip().to_string());
    let over_tls = IsHttps::direct(req.extensions());
    let upgrade = requested_upgrade(req.headers());
    let client_upgrade = upgrade.is_some().then(|| hyper::upgrade::on(&mut req));

    // The Host header stays as the client sent it: apps use it for links and virtual hosts.
    *req.uri_mut() = uri;
    *req.version_mut() = Version::HTTP_11;
    let headers = req.headers_mut();
    remove_hop_by_hop(headers);
    join_cookies(headers);
    add_forwarded(headers, client_ip.as_deref(), over_tls);
    if let Some(protocol) = upgrade {
        headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(header::UPGRADE, protocol);
    }

    let mut res = match CLIENT.request(req).await {
        Ok(res) => res,
        Err(e) => {
            tracing::debug!("Proxy to port {port}: {e}");
            let message = "This application is not responding. It may be stopped or starting.";
            return (StatusCode::BAD_GATEWAY, message).into_response();
        }
    };
    if res.status() == StatusCode::SWITCHING_PROTOCOLS {
        // WebSockets: from here on, copy bytes in both directions.
        if let Some(client_upgrade) = client_upgrade {
            let app_upgrade = hyper::upgrade::on(&mut res);
            tokio::spawn(async move {
                if let Ok((client, app)) = tokio::try_join!(client_upgrade, app_upgrade) {
                    let (mut client, mut app) = (TokioIo::new(client), TokioIo::new(app));
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut app).await;
                }
            });
        }
    } else {
        remove_hop_by_hop(res.headers_mut());
    }
    res.map(Body::new)
}

fn requested_upgrade(headers: &HeaderMap) -> Option<HeaderValue> {
    let connection = headers.get(header::CONNECTION)?.to_str().ok()?;
    let is_upgrade = connection
        .split(',')
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"));
    is_upgrade.then(|| headers.get(header::UPGRADE).cloned())?
}

/// Headers that concern one connection only must not be passed on (RFC 9110, 7.6.1).
fn remove_hop_by_hop(headers: &mut HeaderMap) {
    let named: Vec<String> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(',').map(|name| name.trim().to_ascii_lowercase()))
        .collect();
    for name in named {
        headers.remove(name.as_str());
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

/// HTTP/2 may split cookies over several headers; HTTP/1.1 allows only one (RFC 9113, 8.2.3).
fn join_cookies(headers: &mut HeaderMap) {
    let cookies: Vec<&[u8]> = headers
        .get_all(header::COOKIE)
        .iter()
        .map(HeaderValue::as_bytes)
        .collect();
    if cookies.len() > 1 {
        if let Ok(joined) = HeaderValue::from_bytes(&cookies.join(&b"; "[..])) {
            headers.insert(header::COOKIE, joined);
        }
    }
}

/// Values from a proxy in front of LightPup are kept, so apps learn the original scheme and client.
fn add_forwarded(headers: &mut HeaderMap, client_ip: Option<&str>, over_tls: bool) {
    if let Some(ip) = client_ip {
        let chain = match headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            Some(previous) => format!("{previous}, {ip}"),
            None => ip.to_string(),
        };
        if let Ok(value) = HeaderValue::try_from(chain) {
            headers.insert("x-forwarded-for", value);
        }
    }
    if over_tls {
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    } else if !headers.contains_key("x-forwarded-proto") {
        headers.insert("x-forwarded-proto", HeaderValue::from_static("http"));
    }
    if !headers.contains_key("x-forwarded-host") {
        if let Some(host) = headers.get(header::HOST).cloned() {
            headers.insert("x-forwarded-host", host);
        }
    }
}
