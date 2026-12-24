//! Application Environments API - manage environment configs per application.
use crate::api::auth::CurrentUser;
use crate::api::error::{self, error_response, validate_name};
use crate::api::permissions::{require_can_mutate_project, require_can_view_project};
use crate::db::ApplicationEnvironment;
use crate::AppState;
use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/applications/:id/environments",
            get(list_app_environments).post(create_app_environment),
        )
        .route(
            "/api/applications/:id/environments/:env_id",
            get(get_app_environment)
                .put(update_app_environment)
                .delete(delete_app_environment),
        )
        .route(
            "/api/applications/:id/environments/:env_id/set-default",
            post(set_default_app_environment),
        )
}

async fn list_app_environments(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path(app_id): Path<String>,
) -> Response {
    let project_id = match state.db.get_project_id_for_application(&app_id).await {
        Ok(Some(pid)) => pid,
        Ok(None) => {
            return error_response(&crate::Error::NotFound(format!(
                "Application {} not found",
                app_id
            )))
            .into_response()
        }
        Err(e) => return error_response(&e).into_response(),
    };
    if let Err(resp) = require_can_view_project(&state, &current_user, &project_id).await {
        return resp;
    }
    match state.db.list_app_environments(&app_id).await {
        Ok(envs) => Json(envs).into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

async fn get_app_environment(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path((app_id, env_id)): Path<(String, String)>,
) -> Response {
    let project_id = match state.db.get_project_id_for_application(&app_id).await {
        Ok(Some(pid)) => pid,
        Ok(None) => {
            return error_response(&crate::Error::NotFound(format!(
                "Application {} not found",
                app_id
            )))
            .into_response()
        }
        Err(e) => return error_response(&e).into_response(),
    };
    if let Err(resp) = require_can_view_project(&state, &current_user, &project_id).await {
        return resp;
    }
    match state.db.get_app_environment(&app_id, &env_id).await {
        Ok(env) => Json(env).into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct CreateAppEnvironmentRequest {
    pub name: String,
    pub env_vars: Option<String>,
}

async fn create_app_environment(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path(app_id): Path<String>,
    Json(payload): Json<CreateAppEnvironmentRequest>,
) -> Response {
    let project_id = match state.db.get_project_id_for_application(&app_id).await {
        Ok(Some(pid)) => pid,
        Ok(None) => {
            return error_response(&crate::Error::NotFound(format!(
                "Application {} not found",
                app_id
            )))
            .into_response()
        }
        Err(e) => return error_response(&e).into_response(),
    };
    if let Err(resp) = require_can_mutate_project(&state, &current_user, &project_id).await {
        return resp;
    }
    if let Err(msg) = validate_name(&payload.name, 64) {
        return error::bad_request("Invalid environment name", Some(msg)).into_response();
    }
    let id = Uuid::new_v4().to_string();
    let env_vars = payload.env_vars.unwrap_or_else(|| "{}".to_string());
    match state
        .db
        .create_app_environment(&id, &app_id, payload.name.trim(), &env_vars, false)
        .await
    {
        Ok(_) => match state.db.get_app_environment(&app_id, &id).await {
            Ok(env) => (axum::http::StatusCode::CREATED, Json(env)).into_response(),
            Err(e) => error_response(&e).into_response(),
        },
        Err(e) => error_response(&e).into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct UpdateAppEnvironmentRequest {
    pub name: Option<String>,
    pub env_vars: Option<String>,
}

async fn update_app_environment(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path((app_id, env_id)): Path<(String, String)>,
    Json(payload): Json<UpdateAppEnvironmentRequest>,
) -> Response {
    let project_id = match state.db.get_project_id_for_application(&app_id).await {
        Ok(Some(pid)) => pid,
        Ok(None) => {
            return error_response(&crate::Error::NotFound(format!(
                "Application {} not found",
                app_id
            )))
            .into_response()
        }
        Err(e) => return error_response(&e).into_response(),
    };
    if let Err(resp) = require_can_mutate_project(&state, &current_user, &project_id).await {
        return resp;
    }
    let name = payload
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());
    if let Some(ref n) = name {
        if let Err(msg) = validate_name(n, 64) {
            return error::bad_request("Invalid environment name", Some(msg)).into_response();
        }
    }
    let env = match state.db.get_app_environment(&app_id, &env_id).await {
        Ok(e) => e,
        Err(e) => return error_response(&e).into_response(),
    };
    let new_name = name.unwrap_or(env.name);
    let new_vars = payload.env_vars.unwrap_or(env.env_vars);
    match state
        .db
        .update_app_environment(&env_id, &new_name, &new_vars)
        .await
    {
        Ok(_) => match state.db.get_app_environment(&app_id, &env_id).await {
            Ok(env) => Json(env).into_response(),
            Err(e) => error_response(&e).into_response(),
        },
        Err(e) => error_response(&e).into_response(),
    }
}

async fn delete_app_environment(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path((app_id, env_id)): Path<(String, String)>,
) -> Response {
    let project_id = match state.db.get_project_id_for_application(&app_id).await {
        Ok(Some(pid)) => pid,
        Ok(None) => {
            return error_response(&crate::Error::NotFound(format!(
                "Application {} not found",
                app_id
            )))
            .into_response()
        }
        Err(e) => return error_response(&e).into_response(),
    };
    if let Err(resp) = require_can_mutate_project(&state, &current_user, &project_id).await {
        return resp;
    }
    let env = match state.db.get_app_environment(&app_id, &env_id).await {
        Ok(e) => e,
        Err(e) => return error_response(&e).into_response(),
    };
    if env.is_default {
        return error::bad_request(
            "Cannot delete default environment",
            Some("Set another environment as default first"),
        )
        .into_response();
    }
    match state.db.delete_app_environment(&env_id).await {
        Ok(_) => (axum::http::StatusCode::NO_CONTENT, ()).into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

async fn set_default_app_environment(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path((app_id, env_id)): Path<(String, String)>,
) -> Response {
    let project_id = match state.db.get_project_id_for_application(&app_id).await {
        Ok(Some(pid)) => pid,
        Ok(None) => {
            return error_response(&crate::Error::NotFound(format!(
                "Application {} not found",
                app_id
            )))
            .into_response()
        }
        Err(e) => return error_response(&e).into_response(),
    };
    if let Err(resp) = require_can_mutate_project(&state, &current_user, &project_id).await {
        return resp;
    }
    let env = match state.db.get_app_environment(&app_id, &env_id).await {
        Ok(e) => e,
        Err(e) => return error_response(&e).into_response(),
    };
    if env.application_id != app_id {
        return error_response(&crate::Error::NotFound(format!(
            "Environment {} not found for application {}",
            env_id, app_id
        )))
        .into_response();
    }
    match state.db.set_default_app_environment(&app_id, &env_id).await {
        Ok(_) => match state.db.get_app_environment(&app_id, &env_id).await {
            Ok(env) => Json(env).into_response(),
            Err(e) => error_response(&e).into_response(),
        },
        Err(e) => error_response(&e).into_response(),
    }
}
