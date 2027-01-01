use async_trait::async_trait;
use axum::Router as AxumRouter;
use loco_rs::{
    app::{AppContext, Hooks, Initializer},
    bgworker::{BackgroundWorker, Queue},
    boot::{create_app, BootResult, StartMode},
    config::Config,
    controller::AppRoutes,
    db::{self, truncate_table},
    environment::Environment,
    task::Tasks,
    Result,
};
use migration::Migrator;
use std::{path::Path, sync::Arc, time::Instant};

#[allow(unused_imports)]
use crate::{
    controllers,
    controllers::system::{Metrics, Started},
    models::_entities::users,
    sources::moviebox::MovieBox,
    streams::proxy::Fetcher,
    tasks,
    workers::downloader::DownloadWorker,
};

pub struct App;
#[async_trait]
impl Hooks for App {
    fn app_name() -> &'static str {
        env!("CARGO_CRATE_NAME")
    }

    fn app_version() -> String {
        format!(
            "{} ({})",
            env!("CARGO_PKG_VERSION"),
            option_env!("BUILD_SHA")
                .or(option_env!("GITHUB_SHA"))
                .unwrap_or("dev")
        )
    }

    async fn boot(
        mode: StartMode,
        environment: &Environment,
        config: Config,
    ) -> Result<BootResult> {
        create_app::<Self, Migrator>(mode, environment, config).await
    }

    async fn after_context(ctx: AppContext) -> Result<AppContext> {
        ctx.shared_store.insert(Started(Instant::now()));
        ctx.shared_store.insert(Arc::new(Metrics::default()));
        let moviebox =
            MovieBox::new().map_err(|error| loco_rs::Error::string(&error.to_string()))?;
        ctx.shared_store.insert(Arc::new(moviebox));
        let fetcher = Fetcher::new().map_err(|error| loco_rs::Error::string(&error.to_string()))?;
        ctx.shared_store.insert(fetcher);
        ctx.shared_store
            .insert(Arc::new(crate::engine::mount::Engine::new(&ctx)?));
        let settings = crate::data::settings::Settings::from_context(&ctx)?;
        ctx.shared_store
            .insert(Arc::new(crate::browser::Chrome::new(
                settings.browser_providers,
                &settings.chrome_path,
            )));
        Ok(ctx)
    }

    async fn after_routes(router: AxumRouter, ctx: &AppContext) -> Result<AxumRouter> {
        let metrics = ctx.shared_store.get::<Arc<Metrics>>();
        let engine = crate::engine::mount::Engine::from_context(ctx)?;
        Ok(router.layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let metrics = metrics.clone();
                let engine = engine.clone();
                async move {
                    // Routes only the stream engine serves go to its own router.
                    let uri = request.uri();
                    let response = if crate::engine::mount::owns(uri.path(), uri.query()) {
                        engine.serve(request).await
                    } else {
                        next.run(request).await
                    };
                    if let Some(metrics) = metrics {
                        metrics.count_request(response.status());
                    }
                    response
                }
            },
        )))
    }

    async fn before_run(ctx: &AppContext) -> Result<()> {
        // Tests start from the tables they seed themselves.
        let testing = matches!(ctx.environment, Environment::Test);
        if !testing && crate::models::users::Model::ensure_admin(&ctx.db).await? {
            tracing::warn!(
                "created the first admin: sign in as \"admin\" with password \"change-me\", then change it"
            );
        }
        Ok(())
    }

    async fn initializers(_ctx: &AppContext) -> Result<Vec<Box<dyn Initializer>>> {
        Ok(vec![])
    }

    fn routes(_ctx: &AppContext) -> AppRoutes {
        AppRoutes::with_default_routes() // controller routes below
            .add_route(controllers::notifications::routes())
            .add_route(controllers::docs::routes())
            .add_route(controllers::play::routes())
            .add_route(controllers::livetv::routes())
            .add_route(controllers::sports::routes())
            .add_route(controllers::tmdb::routes())
            .add_route(controllers::streams::routes())
            .add_route(controllers::proxy::routes())
            .add_route(controllers::drama::routes())
            .add_route(controllers::hitv::routes())
            .add_route(controllers::hitv::routes_at("/api/sflix"))
            .add_route(controllers::pages::routes())
            .add_route(controllers::moviebox::routes())
            .add_route(controllers::system::routes())
            .add_route(controllers::auth::routes())
    }
    async fn connect_workers(ctx: &AppContext, queue: &Queue) -> Result<()> {
        queue
            .register(crate::workers::hitv_library::Worker::build(ctx))
            .await?;
        queue.register(DownloadWorker::build(ctx)).await?;
        Ok(())
    }

    #[allow(unused_variables)]
    fn register_tasks(tasks: &mut Tasks) {
        tasks.register(tasks::settings_import::SettingsImport);
        // tasks-inject (do not remove)
        tasks.register(tasks::user_create::UserCreate);
        tasks.register(tasks::user_delete::UserDelete);
    }
    async fn truncate(ctx: &AppContext) -> Result<()> {
        truncate_table(&ctx.db, users::Entity).await?;
        truncate_table(&ctx.db, crate::models::settings::Entity).await?;
        truncate_table(&ctx.db, crate::models::device_tokens::Entity).await?;
        Ok(())
    }
    async fn seed(ctx: &AppContext, base: &Path) -> Result<()> {
        db::seed::<users::ActiveModel>(&ctx.db, &base.join("users.yaml").display().to_string())
            .await?;
        Ok(())
    }
}
