//! Pages of the web client that need more than the static file server:
//! the guarded admin page and redirects from the old `.html` addresses.

use axum::http::HeaderMap;
use loco_rs::prelude::*;

use super::guard::is_admin;
use crate::data::settings::Settings;

/// The admin page: the client shell, or the sign-in page for strangers.
#[debug_handler]
async fn config(State(ctx): State<AppContext>, headers: HeaderMap) -> Result<Response> {
    if !is_admin(&headers, &ctx)? {
        return format::redirect("/login");
    }
    let shell = std::path::Path::new(&Settings::from_context(&ctx)?.client_dir).join("index.html");
    match tokio::fs::read_to_string(&shell).await {
        Ok(html) => format::html(&html),
        Err(_) => not_found(),
    }
}

fn moved(to: &'static str) -> axum::routing::MethodRouter<AppContext> {
    get(move || async move { format::redirect(to) })
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/config", get(config))
        .add("/config.html", moved("/config"))
        .add("/player.html", moved("/player"))
        .add("/test-player.html", moved("/test-player"))
        .add("/docs.html", moved("/api/docs"))
}
