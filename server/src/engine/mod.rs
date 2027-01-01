//! The stream engine: provider registry, catalogue clients, the HLS proxy
//! and the routes built on them.
//!
//! This began as a separate axum server (`istream-engine`, from the
//! upstream `hue` project, MIT licensed) and was moved in here so one Loco
//! app serves everything. The code is kept close to the original; see
//! `mount.rs` for how it is attached to this app.
#![allow(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    dead_code,
    unused,
    deprecated,
    private_interfaces,
    non_snake_case
)]

pub mod clients;
pub mod config;
pub mod constants;
pub mod filters;
pub mod http_client;
pub mod infra;
pub mod models;
pub mod mount;
pub mod openapi;
pub mod providers;
pub mod proxy;
pub mod routes;
pub mod security;
pub mod state;
pub mod user_config;
