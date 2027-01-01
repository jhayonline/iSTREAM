#![allow(elided_lifetimes_in_paths)]
#![allow(clippy::wildcard_imports)]
pub use sea_orm_migration::prelude::*;
mod m20220101_000001_users;

mod m20270101_085332_settings;
mod m20270101_094542_device_tokens;
pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20220101_000001_users::Migration),
            Box::new(m20270101_085332_settings::Migration),
            Box::new(m20270101_094542_device_tokens::Migration),
            // inject-above (do not remove this comment)
        ]
    }
}
