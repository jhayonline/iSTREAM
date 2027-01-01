//! Who is asking: the admin session cookie, and the extractor that demands it.

use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts, HeaderMap},
};
use loco_rs::{auth::jwt::JWT, prelude::*};

use crate::data::settings::Settings;

pub const SESSION_COOKIE: &str = "session";

/// The signed-in user's pid, when the request carries a valid session.
#[must_use]
pub fn session_pid(headers: &HeaderMap, ctx: &AppContext) -> Option<String> {
    let secret = &ctx.config.get_jwt_config().ok()?.secret;
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == SESSION_COOKIE)
        .find_map(|(_, token)| JWT::new(secret).validate(token).ok())
        .map(|token| token.claims.pid)
}

/// Whether this request may use the admin API: always when `admin_auth` is
/// off (development), otherwise only with a session.
///
/// # Errors
/// When the `settings:` block is malformed.
pub fn is_admin(headers: &HeaderMap, ctx: &AppContext) -> Result<bool> {
    Ok(!Settings::from_context(ctx)?.admin_auth || session_pid(headers, ctx).is_some())
}

/// Put this in a handler's signature to make it admin-only.
pub struct Admin;

impl FromRequestParts<AppContext> for Admin {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, ctx: &AppContext) -> Result<Self> {
        if is_admin(&parts.headers, ctx)? {
            Ok(Self)
        } else {
            Err(Error::Unauthorized("AUTH_REQUIRED".to_string()))
        }
    }
}
