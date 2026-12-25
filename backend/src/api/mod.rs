//! API routes: each domain in its own module for readability and maintainability.

mod app_environments;
mod applications;
pub mod attempts;
mod auth;
mod cron_jobs;
mod dashboard;
mod deployments;
pub(crate) mod github;
mod invites;
mod permissions;
mod previews;
mod projects;
mod servers;
mod ssl;
mod types;
mod users;
mod validate;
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
        .merge(deployments::routes())
        .merge(previews::routes())
        .merge(dashboard::routes())
        .merge(auth::protected_routes())
        .merge(ssl::routes())
        .merge(github::routes())
        .merge(servers::routes())
        .merge(users::routes())
        .merge(invites::protected_routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));
    public.merge(protected)
}
