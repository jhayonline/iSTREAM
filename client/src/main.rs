mod api;
mod hls;
mod js;
mod layout;
mod pages;

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

#[component]
fn App() -> impl IntoView {
    view! {
        <Router>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/") view=pages::home::Home />
                <Route path=path!("/login") view=pages::login::Login />
                <Route path=path!("/config") view=pages::admin::AdminPanel />
                <Route path=path!("/player") view=pages::diagnostics::Diagnostics />
                <Route path=path!("/test-player") view=pages::proxy_test::ProxyTest />
            </Routes>
        </Router>
    }
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <main class="flex min-h-screen flex-col items-center justify-center gap-4 p-6 text-center">
            <h1 class="text-2xl font-bold text-fg">"Page not found"</h1>
            <a href="/" class="btn btn-primary">"Back to iSTREAM"</a>
        </main>
    }
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}
