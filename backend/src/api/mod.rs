//! API routes: each domain in its own module for readability and maintainability.

mod app_environments;
mod applications;
mod auth;
mod cron_jobs;
mod dashboard;
pub mod deploy;
mod deployments;
mod error;
mod github;
mod instance;
mod invites;
mod permissions;
mod previews;
mod projects;
mod proxy;
mod servers;
mod ssl;
mod types;
mod users;
mod webhooks;

use crate::AppState;
use axum::{middleware, Router};

pub fn routes(state: AppState) -> Router<AppState> {
    let public = auth::public_routes()
        .merge(invites::public_routes())
        .merge(webhooks::routes());
    let protected = Router::new()
        .merge(projects::routes())
        .merge(applications::routes())
        .merge(app_environments::routes())
        .merge(cron_jobs::routes())
        .merge(deploy::routes())
        .merge(deployments::routes())
        .merge(previews::routes())
        .merge(dashboard::routes())
        .merge(proxy::routes())
        .merge(instance::routes())
        .merge(auth::protected_routes())
        .merge(ssl::routes())
        .merge(github::routes())
        .merge(servers::routes())
        .merge(users::routes())
        .merge(invites::protected_routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth_middleware,
        ));
    public.merge(protected)
}
