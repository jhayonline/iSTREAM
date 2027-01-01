//! The `{ success, ... }` envelope the web client reads.

use axum::http::StatusCode;
use loco_rs::prelude::*;
use serde_json::{json, Value};

/// A failed call: `{ "success": false, "error": ... }` with the given status.
///
/// # Errors
/// When the response cannot be built.
pub fn fail(status: StatusCode, error: impl std::fmt::Display) -> Result<Response> {
    format::render()
        .status(status)
        .json(json!({ "success": false, "error": error.to_string() }))
}

/// An upstream site let us down.
///
/// # Errors
/// When the response cannot be built.
pub fn upstream(error: impl std::fmt::Display) -> Result<Response> {
    fail(StatusCode::BAD_GATEWAY, error)
}

/// `{ "success": true }` merged with the fields of `body`.
///
/// # Errors
/// When `body` does not serialize to an object.
pub fn ok(body: impl serde::Serialize) -> Result<Response> {
    let mut reply = json!({ "success": true });
    if let (Value::Object(reply), Value::Object(fields)) = (&mut reply, serde_json::to_value(body)?)
    {
        reply.extend(fields);
    }
    format::json(reply)
}

/// A text body with a content type of the caller's choosing. Loco's own
/// text renderer always adds `text/plain`, which would be sent alongside.
///
/// # Errors
/// When the content type is not a valid header value.
pub fn typed(status: StatusCode, content_type: &str, body: String) -> Result<Response> {
    axum::http::Response::builder()
        .status(status)
        .header(axum::http::header::CONTENT_TYPE, content_type)
        .body(axum::body::Body::from(body))
        .map_err(|error| loco_rs::Error::string(&error.to_string()))
}
