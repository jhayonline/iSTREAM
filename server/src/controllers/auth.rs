//! Admin sign-in. The session is a JWT in an HTTP-only cookie.

use axum::http::{HeaderMap, StatusCode};
use loco_rs::prelude::*;
use serde::Deserialize;
use serde_json::json;

use super::guard::{session_pid, SESSION_COOKIE};
use crate::{models::users, views::api};

const MIN_PASSWORD_LENGTH: usize = 8;

#[derive(Debug, Deserialize)]
pub struct LoginParams {
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePasswordParams {
    #[serde(default)]
    pub old_password: String,
    #[serde(default)]
    pub new_password: String,
}

fn session_cookie(token: &str, max_age: u64) -> String {
    format!("{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}")
}

#[debug_handler]
async fn login(State(ctx): State<AppContext>, Json(params): Json<LoginParams>) -> Result<Response> {
    let user = users::Model::find_by_login(&ctx.db, params.username.trim()).await;
    let Some(user) = user
        .ok()
        .filter(|user| user.verify_password(&params.password))
    else {
        return api::fail(StatusCode::UNAUTHORIZED, "INVALID_CREDENTIALS");
    };
    let jwt = ctx.config.get_jwt_config()?;
    let token = user.generate_jwt(&jwt.secret, jwt.expiration)?;
    format::render()
        .header("Set-Cookie", &session_cookie(&token, jwt.expiration))
        .json(json!({ "success": true, "username": user.name }))
}

#[debug_handler]
async fn session(State(ctx): State<AppContext>, headers: HeaderMap) -> Result<Response> {
    let user = match session_pid(&headers, &ctx) {
        Some(pid) => users::Model::find_by_pid(&ctx.db, &pid).await.ok(),
        None => None,
    };
    format::json(json!({
        "authenticated": user.is_some(),
        "username": user.map(|user| user.name),
    }))
}

#[debug_handler]
async fn logout() -> Result<Response> {
    format::render()
        .header("Set-Cookie", &session_cookie("", 0))
        .json(json!({ "success": true }))
}

#[debug_handler]
async fn change_password(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    Json(params): Json<ChangePasswordParams>,
) -> Result<Response> {
    let Some(pid) = session_pid(&headers, &ctx) else {
        return api::fail(StatusCode::UNAUTHORIZED, "Sign in first");
    };
    let user = users::Model::find_by_pid(&ctx.db, &pid).await?;
    if !user.verify_password(&params.old_password) {
        return api::fail(StatusCode::UNAUTHORIZED, "Current password is wrong");
    }
    if params.new_password.chars().count() < MIN_PASSWORD_LENGTH {
        return api::fail(StatusCode::BAD_REQUEST, "Password too short");
    }
    user.into_active_model()
        .reset_password(&ctx.db, &params.new_password)
        .await?;
    format::json(json!({ "success": true }))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/auth")
        .add("/login", post(login))
        .add("/session", get(session))
        .add("/logout", post(logout))
        .add("/change-password", post(change_password))
}
