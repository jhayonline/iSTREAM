//! A reference of every route this server answers, built from the routes
//! themselves so it cannot fall out of date.

use std::collections::BTreeMap;

use axum::http::StatusCode;
use loco_rs::{app::Hooks, prelude::*};
use serde_json::{json, Map, Value};

use crate::{app::App, views::api};

/// `(path, methods)` for every route, sorted by path.
fn listed(ctx: &AppContext) -> Vec<(String, Vec<String>)> {
    let mut routes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for route in App::routes(ctx).collect() {
        let methods = routes.entry(route.uri).or_default();
        for action in route.actions {
            let method = action.to_string();
            if !methods.contains(&method) {
                methods.push(method);
            }
        }
    }
    // The stream engine keeps its own routes; list the ones it answers.
    let engine = {
        use utoipa::OpenApi;
        serde_json::to_value(crate::engine::openapi::ApiDoc::openapi()).unwrap_or_default()
    };
    for (path, operations) in engine["paths"].as_object().into_iter().flatten() {
        if !crate::engine::mount::owns(path, None) {
            continue;
        }
        let methods = routes.entry(path.clone()).or_default();
        for method in operations
            .as_object()
            .into_iter()
            .flat_map(|all| all.keys())
        {
            let method = method.to_uppercase();
            if !methods.contains(&method) {
                methods.push(method);
            }
        }
    }
    routes.into_iter().collect()
}

/// The part of the API a path belongs to: `/api/hitv/browse` is `hitv`.
fn area(path: &str) -> &str {
    let mut parts = path.trim_start_matches('/').split('/');
    match parts.next() {
        Some("api") => parts
            .next()
            .filter(|part| !part.starts_with('{'))
            .unwrap_or("api"),
        Some("") | None => "pages",
        Some(first) if first.starts_with('{') => "pages",
        Some(first) => first,
    }
}

/// Path parameters in OpenAPI's spelling, with their names.
fn parameters(path: &str) -> (String, Vec<Value>) {
    let mut names = Vec::new();
    let spelled = path
        .split('/')
        .map(|part| match part.strip_prefix('{').and_then(|part| part.strip_suffix('}')) {
            Some(name) => {
                let name = name.trim_start_matches('*');
                names.push(json!({ "name": name, "in": "path", "required": true, "schema": { "type": "string" } }));
                format!("{{{name}}}")
            }
            None => part.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/");
    (spelled, names)
}

#[debug_handler]
async fn openapi(State(ctx): State<AppContext>) -> Result<Response> {
    let mut paths = Map::new();
    for (path, methods) in listed(&ctx) {
        let (spelled, names) = parameters(&path);
        let mut operations = Map::new();
        for method in methods {
            operations.insert(
                method.to_lowercase(),
                json!({ "tags": [area(&path)], "parameters": names, "responses": { "200": { "description": "OK" } } }),
            );
        }
        paths.insert(spelled, operations.into());
    }
    let mut response = format::json(json!({
        "openapi": "3.0.3",
        "info": { "title": "iSTREAM API", "version": env!("CARGO_PKG_VERSION") },
        "paths": paths,
    }))?;
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

const STYLE: &str = "body{margin:0;background:#0d0f14;color:#e6e8ee;font:15px/1.5 system-ui,sans-serif}\
main{max-width:860px;margin:0 auto;padding:40px 20px 80px}h1{font-size:28px;margin:0 0 4px}\
p{color:#9aa1b2;margin:0 0 28px}a{color:#8ab4ff}h2{font-size:15px;margin:32px 0 8px;color:#9aa1b2;font-weight:600}\
ul{list-style:none;margin:0;padding:0;border:1px solid #232733;border-radius:10px;overflow:hidden}\
li{display:flex;gap:14px;padding:9px 14px;border-top:1px solid #232733}li:first-child{border-top:0}\
code{font:13px ui-monospace,Menlo,monospace}b{min-width:92px;color:#7fd1a8;font:600 12px ui-monospace,Menlo,monospace;padding-top:2px}";

#[debug_handler]
async fn index(State(ctx): State<AppContext>) -> Result<Response> {
    let mut areas: BTreeMap<String, String> = BTreeMap::new();
    for (path, methods) in listed(&ctx) {
        let row = format!(
            "<li><b>{}</b><code>{}</code></li>",
            escape(&methods.join(" ")),
            escape(&path)
        );
        areas
            .entry(area(&path).to_string())
            .or_default()
            .push_str(&row);
    }
    let sections: String = areas
        .iter()
        .map(|(name, rows)| format!("<h2>{}</h2><ul>{rows}</ul>", escape(name)))
        .collect();
    let page = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>iSTREAM API</title><style>{STYLE}</style></head><body><main>\
         <h1>iSTREAM API</h1><p>Every route this server answers. \
         Also as <a href=\"/api/docs/openapi.json\">OpenAPI JSON</a>.</p>{sections}</main></body></html>"
    );
    api::typed(StatusCode::OK, "text/html; charset=utf-8", page)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/docs")
        .add("/", get(index))
        .add("/openapi.json", get(openapi))
        .add("/swagger.json", get(openapi))
}
