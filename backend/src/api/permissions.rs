//! Who may do what.
//!
//! **Roles (global):**
//! - **admin**: everything, in every project.
//! - **member**: create projects, manage servers. In projects: see below.
//! - **viewer**: read-only.
//!
//! **Projects:** everyone but a global admin only sees projects they are a member of, and their
//! role *in that project* decides what they can change. Creating a project makes you its admin.
//!
//! **Permissions** (`user_permissions`) add single abilities on top of a user's role.

use crate::api::auth::CurrentUser;
use crate::db::Application;
use crate::{AppResult, AppState, Error};

pub mod roles {
    pub const ADMIN: &str = "admin";
    pub const MEMBER: &str = "member";
    pub const VIEWER: &str = "viewer";
}

/// Keys stored in `user_permissions`.
pub mod permission_keys {
    /// Open a shell on a server. Not part of the member role: a shell is full control.
    pub const TERMINAL: &str = "terminal";
    /// Create, edit and delete servers.
    pub const MANAGE_SERVERS: &str = "manage_servers";
    /// Trigger deployments in visible projects.
    pub const DEPLOY: &str = "deploy";
    /// Create projects, and edit visible ones.
    pub const MANAGE_PROJECTS: &str = "manage_projects";
    /// Add and remove members of visible projects.
    pub const MANAGE_MEMBERS: &str = "manage_members";

    pub const ALL: [&str; 5] = [
        TERMINAL,
        MANAGE_SERVERS,
        DEPLOY,
        MANAGE_PROJECTS,
        MANAGE_MEMBERS,
    ];
}

fn forbidden<T>(message: &str) -> AppResult<T> {
    Err(Error::Forbidden(message.into()))
}

async fn has_permission(state: &AppState, user: &CurrentUser, key: &str) -> AppResult<bool> {
    let permissions = state.db.get_user_permissions(&user.id).await?;
    Ok(permissions.iter().any(|p| p == key))
}

pub fn valid_role(role: Option<&str>) -> AppResult<&str> {
    match role.map(str::trim).filter(|r| !r.is_empty()) {
        None => Ok(roles::MEMBER),
        Some(role) if [roles::ADMIN, roles::MEMBER, roles::VIEWER].contains(&role) => Ok(role),
        Some(_) => Err(Error::InvalidInput(
            "Role must be admin, member, or viewer".into(),
        )),
    }
}

pub fn require_admin(user: &CurrentUser) -> AppResult<()> {
    if user.is_admin() {
        return Ok(());
    }
    forbidden("Admin role required")
}

/// Members and admins, or users with this particular permission.
async fn require_member_or(
    state: &AppState,
    user: &CurrentUser,
    permission: &str,
    message: &str,
) -> AppResult<()> {
    if user.is_admin()
        || user.role == roles::MEMBER
        || has_permission(state, user, permission).await?
    {
        return Ok(());
    }
    forbidden(message)
}

/// Only admins, and users who were given this permission.
pub async fn require_terminal(state: &AppState, user: &CurrentUser) -> AppResult<()> {
    if user.is_admin() || has_permission(state, user, permission_keys::TERMINAL).await? {
        return Ok(());
    }
    forbidden("Terminal access is not allowed for your account")
}

pub async fn require_manage_servers(state: &AppState, user: &CurrentUser) -> AppResult<()> {
    let message = "Server management is not allowed for your account";
    require_member_or(state, user, permission_keys::MANAGE_SERVERS, message).await
}

pub async fn require_create_projects(state: &AppState, user: &CurrentUser) -> AppResult<()> {
    let message = "Viewer role cannot perform this action";
    require_member_or(state, user, permission_keys::MANAGE_PROJECTS, message).await
}

pub async fn require_project_view(
    state: &AppState,
    user: &CurrentUser,
    project_id: &str,
) -> AppResult<()> {
    if user.is_admin() {
        // Admins may see everything, so "not found" reveals nothing here.
        return state.db.get_project(project_id).await.map(drop);
    }
    match state
        .db
        .get_project_member_role(&user.id, project_id)
        .await?
    {
        Some(_) => Ok(()),
        None => forbidden("No access to this project"),
    }
}

/// View access, plus either write access in the project or this particular permission.
async fn require_project_write_or(
    state: &AppState,
    user: &CurrentUser,
    project_id: &str,
    permission: &str,
) -> AppResult<()> {
    require_project_view(state, user, project_id).await?;
    if user.is_admin() {
        return Ok(());
    }
    let role = state
        .db
        .get_project_member_role(&user.id, project_id)
        .await?;
    if matches!(role.as_deref(), Some(roles::ADMIN | roles::MEMBER))
        || has_permission(state, user, permission).await?
    {
        return Ok(());
    }
    forbidden("No write access to this project")
}

pub async fn require_project_edit(
    state: &AppState,
    user: &CurrentUser,
    project_id: &str,
) -> AppResult<()> {
    require_project_write_or(state, user, project_id, permission_keys::MANAGE_PROJECTS).await
}

/// Global admins, admins of the project, and holders of the permission.
pub async fn require_project_members_edit(
    state: &AppState,
    user: &CurrentUser,
    project_id: &str,
) -> AppResult<()> {
    require_project_view(state, user, project_id).await?;
    if user.is_admin() || has_permission(state, user, permission_keys::MANAGE_MEMBERS).await? {
        return Ok(());
    }
    let role = state
        .db
        .get_project_member_role(&user.id, project_id)
        .await?;
    if role.as_deref() == Some(roles::ADMIN) {
        return Ok(());
    }
    forbidden("Only project admins can manage members")
}

/// The application, if the user may see it.
pub async fn viewable_app(
    state: &AppState,
    user: &CurrentUser,
    app_id: &str,
) -> AppResult<Application> {
    let app = state.db.get_application(app_id).await?;
    require_project_view(state, user, &app.project_id).await?;
    Ok(app)
}

/// The application, if the user may change it.
pub async fn editable_app(
    state: &AppState,
    user: &CurrentUser,
    app_id: &str,
) -> AppResult<Application> {
    let app = state.db.get_application(app_id).await?;
    require_project_edit(state, user, &app.project_id).await?;
    Ok(app)
}

/// The application, if the user may deploy it.
pub async fn deployable_app(
    state: &AppState,
    user: &CurrentUser,
    app_id: &str,
) -> AppResult<Application> {
    let app = state.db.get_application(app_id).await?;
    require_project_write_or(state, user, &app.project_id, permission_keys::DEPLOY).await?;
    Ok(app)
}

/// Projects the user may see; `None` means all of them.
pub async fn visible_project_ids(
    state: &AppState,
    user: &CurrentUser,
) -> AppResult<Option<Vec<String>>> {
    if user.is_admin() {
        return Ok(None);
    }
    Ok(Some(state.db.get_project_ids_for_user(&user.id).await?))
}
