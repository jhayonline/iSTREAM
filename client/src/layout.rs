//! Chrome shared across pages: the logo, the tools bar and the footer.

use leptos::prelude::*;
use leptos_router::components::A;

/// The iSTREAM mark and wordmark, linking home.
#[component]
pub fn Logo() -> impl IntoView {
    view! {
        <a href="/" class="flex shrink-0 items-center gap-2.5 no-underline" aria-label="iSTREAM home">
            <span class="flex h-8 w-8 items-center justify-center rounded-lg bg-accent text-ink">
                <svg viewBox="0 0 24 24" class="h-4 w-4" fill="currentColor" aria-hidden="true">
                    <path d="M8 5.5v13l11-6.5z" />
                </svg>
            </span>
            <span class="font-display text-xl font-extrabold tracking-tight text-fg">"iSTREAM"</span>
        </a>
    }
}

/// Header for the tool pages (diagnostics, proxy test).
#[component]
pub fn TopBar() -> impl IntoView {
    view! {
        <header class="sticky top-0 z-40 mb-8 border-b border-line/60 bg-ink/85 backdrop-blur-md">
            <div class="mx-auto flex min-h-16 max-w-6xl flex-wrap items-center justify-between gap-3 px-4 py-2">
                <Logo />
                <nav class="flex flex-wrap items-center gap-1 text-sm font-medium" aria-label="Tools">
                    <A href="/" attr:class="rounded-full px-3 py-2 text-dim no-underline hover:bg-raised hover:text-fg">
                        "Browse"
                    </A>
                    <A href="/player" attr:class="rounded-full px-3 py-2 text-dim no-underline hover:bg-raised hover:text-fg">
                        "Diagnostics"
                    </A>
                    <A href="/test-player" attr:class="rounded-full px-3 py-2 text-dim no-underline hover:bg-raised hover:text-fg">
                        "Proxy test"
                    </A>
                    <a href="/config" class="rounded-full px-3 py-2 text-dim no-underline hover:bg-raised hover:text-fg">
                        "Admin"
                    </a>
                </nav>
            </div>
        </header>
    }
}

#[component]
pub fn Footer() -> impl IntoView {
    let link = "text-dim no-underline hover:text-fg";
    view! {
        <footer class="mt-20 border-t border-line/60">
            <div class="mx-auto flex max-w-[1500px] flex-col gap-6 px-4 py-10 md:flex-row md:items-center md:justify-between md:px-8">
                <div>
                    <Logo />
                    <p class="mt-3 max-w-sm text-sm text-dim">
                        "Movies, series, dramas and live sport from several sources, in one player."
                    </p>
                </div>
                <nav class="flex flex-wrap gap-x-6 gap-y-2 text-sm" aria-label="Footer">
                    <A href="/player" attr:class=link>"Stream diagnostics"</A>
                    <A href="/test-player" attr:class=link>"Proxy test"</A>
                    <a href="/config" class=link>"Admin"</a>
                    <a href="/api/docs" class=link>"API docs"</a>
                    <a href="/api/metrics" class=link>"Metrics"</a>
                </nav>
            </div>
        </footer>
    }
}
