//! Home: browse each source, search, and open the stream picker.

mod picker;
mod search;
mod streams;

use crate::api::{self, list, pick, text, year_of};
use crate::layout::{Footer, Logo};
use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos::html::Div;
use search::{Card, MatchCard, MediaCard, Outcome, Query, Rail};
use std::time::Duration;
use streams::{Request, StreamDialog, StreamModal};

const SOURCES: &[(&str, &str)] = &[
    ("moviebox", "Home"),
    ("hitv", "HiTV"),
    ("kisskh", "KissKH"),
    ("dramacool", "Dramacool"),
    ("tmdb", "TMDB"),
    ("aisports", "Sports"),
    ("livetv", "Live TV"),
];

const CATEGORIES: &[(&str, &str)] = &[
    ("home", "Featured"),
    ("trending", "Trending"),
    ("kdrama", "K-Drama"),
    ("cdrama", "C-Drama"),
    ("sa", "South African"),
    ("thai", "Thai"),
    ("turkish", "Turkish"),
    ("shorts", "Short series"),
    ("bollywood", "Bollywood"),
    ("western", "Western TV"),
    ("animation", "Animation"),
    ("black-shows", "Black shows"),
    ("discover", "Browse all"),
];

const HERO_SECONDS: u64 = 8;

fn label_of(table: &[(&'static str, &'static str)], id: &str) -> &'static str {
    table.iter().find(|(key, _)| *key == id).map(|(_, label)| *label).unwrap_or_default()
}

#[derive(Clone, PartialEq)]
struct HeroItem {
    id: String,
    title: String,
    poster: String,
    background: String,
    trailer: String,
    rating: String,
    year: String,
    genre: String,
    kind: String,
    description: String,
    path: String,
    subject_type: String,
}

#[derive(Clone, Copy)]
struct State {
    source: RwSignal<&'static str>,
    category: RwSignal<&'static str>,
    page: RwSignal<u32>,
    query: RwSignal<String>,
    genre: RwSignal<String>,
    sort: RwSignal<String>,
    sport_id: RwSignal<String>,
    status: RwSignal<String>,
    media_type: RwSignal<String>,
    channel: RwSignal<String>,
    tmdb_type: RwSignal<String>,
    loading: RwSignal<bool>,
    cards: RwSignal<Vec<Card>>,
    rails: RwSignal<Vec<Rail>>,
    /// The search text the current results were fetched for.
    searched: RwSignal<String>,
    message: RwSignal<Option<(bool, String)>>,
    more: RwSignal<bool>,
    hero: RwSignal<Vec<HeroItem>>,
    hero_index: RwSignal<usize>,
    search_id: StoredValue<u32>,
    modal: StreamModal,
}

impl State {
    fn new() -> Self {
        Self {
            source: RwSignal::new("moviebox"),
            category: RwSignal::new("home"),
            page: RwSignal::new(1),
            query: RwSignal::new(String::new()),
            genre: RwSignal::new("All".into()),
            sort: RwSignal::new("Hottest".into()),
            sport_id: RwSignal::new(String::new()),
            status: RwSignal::new(String::new()),
            media_type: RwSignal::new("1".into()),
            channel: RwSignal::new("2".into()),
            tmdb_type: RwSignal::new("movie".into()),
            loading: RwSignal::new(false),
            cards: RwSignal::new(Vec::new()),
            rails: RwSignal::new(Vec::new()),
            searched: RwSignal::new(String::new()),
            message: RwSignal::new(None),
            more: RwSignal::new(false),
            hero: RwSignal::new(Vec::new()),
            hero_index: RwSignal::new(0),
            search_id: StoredValue::new(0),
            modal: StreamModal::new(),
        }
    }

    /// Start over from page one with the current filters.
    fn refresh(self) {
        self.page.set(1);
        self.search(false);
    }

    fn search(self, append: bool) {
        let id = self.search_id.get_value() + 1;
        self.search_id.set_value(id);
        let query = Query {
            source: self.source.get_untracked(),
            category: self.category.get_untracked(),
            page: self.page.get_untracked(),
            text: self.query.get_untracked().trim().to_string(),
            genre: self.genre.get_untracked(),
            sort: self.sort.get_untracked(),
            sport_id: self.sport_id.get_untracked(),
            status: self.status.get_untracked(),
            channel: self.channel.get_untracked(),
            tmdb_type: self.tmdb_type.get_untracked(),
        };

        self.loading.set(true);
        if !append {
            self.cards.set(Vec::new());
            self.rails.set(Vec::new());
            self.searched.set(query.text.clone());
            self.message.set(None);
            self.more.set(false);
        }

        if let Some(match_id) = search::direct_match_id(&query.text) {
            self.loading.set(false);
            self.modal.load(Request::AiSports { id: match_id, title: "Match".into() });
            return;
        }

        if !append {
            let discovery =
                query.text.is_empty() && matches!(query.source, "hitv" | "moviebox");
            if discovery {
                self.load_hero();
            } else {
                self.hero.set(Vec::new());
            }
        }

        spawn_local(async move {
            let outcome = search::run(&query).await;
            if self.search_id.get_value() != id {
                return; // a newer search replaced this one
            }
            self.loading.set(false);
            match outcome {
                Ok(Outcome::Cards { cards, has_next }) => {
                    self.more.set(cards.len() >= 20 || has_next);
                    if cards.is_empty() {
                        if !append {
                            self.message.set(Some((false, "Nothing matched. Try a different search, category or source.".into())));
                        }
                    } else if append {
                        self.cards.update(|all| all.extend(cards));
                    } else {
                        self.cards.set(cards);
                    }
                }
                Ok(Outcome::Rails(rails)) => {
                    self.more.set(false);
                    self.rails.set(rails);
                }
                Ok(Outcome::OpenTmdb(tmdb_id)) => self.modal.load(Request::Catalog {
                    source: "tmdb",
                    id: tmdb_id,
                    title: "TMDB title".into(),
                    kind: String::new(),
                }),
                Ok(Outcome::Rejected(reason)) => {
                    self.message.set(Some((false, reason.to_string())));
                }
                Err(error) => {
                    crate::js::log_warn(&format!("search failed: {error}"));
                    if !append {
                        self.message.set(Some((true, "Could not load titles. Check that the server is running, then try again.".into())));
                    }
                }
            }
        });
    }

    fn load_hero(self) {
        spawn_local(async move {
            let items = match api::get_json("/api/moviebox/hero").await {
                Ok(data) if data["success"] == true => {
                    list(&data["items"]).iter().map(hero_item).collect()
                }
                _ => Vec::new(),
            };
            // The user may have moved to a tab without a hero while this loaded.
            if matches!(self.source.get_untracked(), "hitv" | "moviebox") {
                self.hero_index.set(0);
                self.hero.set(items);
            }
        });
    }

    fn open(self, card: &Card) {
        let request = match card {
            Card::Match(m) if m.ai => {
                Request::AiSports { id: m.target.clone(), title: m.title.clone() }
            }
            Card::Match(m) => Request::LiveTv { url: m.target.clone(), title: m.title.clone() },
            Card::Media(m) if m.from_moviebox || self.source.get_untracked() == "moviebox" => {
                Request::MovieBox {
                    id: m.id.clone(),
                    path: m.path.clone(),
                    title: m.title.clone(),
                    kind: m.kind.clone(),
                    subject_type: m.subject_type.clone(),
                }
            }
            Card::Media(m) => Request::Catalog {
                source: self.source.get_untracked(),
                id: m.id.clone(),
                title: m.title.clone(),
                kind: m.raw_kind.clone(),
            },
        };
        self.modal.load(request);
    }
}

fn hero_item(item: &serde_json::Value) -> HeroItem {
    HeroItem {
        id: pick(item, &["id"]).unwrap_or_default(),
        title: pick(item, &["title", "name"]).unwrap_or_default(),
        poster: pick(item, &["cover"]).unwrap_or_default(),
        background: pick(&item["stills"], &["url"])
            .or_else(|| pick(item, &["cover"]))
            .unwrap_or_default(),
        trailer: pick(&item["trailer"]["videoAddress"], &["url"]).unwrap_or_default(),
        rating: pick(item, &["rating", "score"]).unwrap_or_default(),
        year: pick(item, &["releaseDate"]).map(|d| year_of(&d)).unwrap_or_default(),
        genre: pick(item, &["genre"]).unwrap_or_default().replace(',', ", "),
        kind: pick(item, &["type"]).unwrap_or_else(|| {
            if item["subjectType"].as_i64() == Some(1) { "movie" } else { "series" }.to_string()
        }),
        description: pick(item, &["description"])
            .unwrap_or_else(|| "No description available.".into()),
        path: pick(item, &["detailPath"]).unwrap_or_default(),
        subject_type: text(&item["subjectType"]).unwrap_or_default(),
    }
}

fn icon(path: &'static str) -> impl IntoView {
    view! {
        <svg
            viewBox="0 0 24 24"
            class="h-5 w-5"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            <path d=path />
        </svg>
    }
}

const ICON_SEARCH: &str = "M21 21l-4.3-4.3M11 18a7 7 0 100-14 7 7 0 000 14z";
const ICON_LEFT: &str = "M15 18l-6-6 6-6";
const ICON_RIGHT: &str = "M9 6l6 6-6 6";
const ICON_SETTINGS: &str = "M4 6h10M18 6h2M4 12h2M10 12h10M4 18h8M16 18h4M14 4v4M6 10v4M12 16v4";

fn play_glyph() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" class="h-4 w-4" fill="currentColor" aria-hidden="true">
            <path d="M8 5.5v13l11-6.5z" />
        </svg>
    }
}

#[component]
pub fn Home() -> impl IntoView {
    let state = State::new();
    let genres = RwSignal::new(Vec::<String>::new());
    let sports = RwSignal::new(Vec::<(String, String)>::new());
    let scrolled = RwSignal::new(false);

    // Filter options.
    spawn_local(async move {
        if let Ok(data) = api::get_json("/api/hitv/genres").await {
            genres.set(
                list(&data)
                    .iter()
                    .filter_map(|g| g.as_str().map(str::to_string))
                    .filter(|g| g != "All")
                    .collect(),
            );
        }
        if let Ok(data) = api::get_json("/api/livetv/sports").await {
            sports.set(
                list(&data["sports"])
                    .iter()
                    .filter_map(|s| Some((text(&s["id"])?, pick(s, &["title"])?)))
                    .collect(),
            );
        }
    });

    // Advance the hero, restarting the wait whenever the slide changes and
    // holding still while something is playing in the dialog.
    let timer = StoredValue::new(None::<TimeoutHandle>);
    Effect::new(move |_| {
        if let Some(pending) = timer.get_value() {
            pending.clear();
        }
        let count = state.hero.with(Vec::len);
        state.hero_index.track();
        let paused = state.modal.open.get();
        let next = (count > 1 && !paused)
            .then(|| {
                set_timeout_with_handle(
                    move || state.hero_index.update(|i| *i = (*i + 1) % count),
                    Duration::from_secs(HERO_SECONDS),
                )
                .ok()
            })
            .flatten();
        timer.set_value(next);
    });
    let on_scroll = window_event_listener(leptos::ev::scroll, move |_| {
        let deep = window().scroll_y().unwrap_or(0.0) > 24.0;
        if scrolled.get_untracked() != deep {
            scrolled.set(deep);
        }
    });
    on_cleanup(move || {
        on_scroll.remove();
        if let Some(pending) = timer.get_value() {
            pending.clear();
        }
    });

    state.search(false);

    let source = move || state.source.get();
    let has_hero = move || !state.hero.with(Vec::is_empty);
    let sporty = move || matches!(source(), "livetv" | "aisports");
    let select_source = move |id: &'static str| {
        state.source.set(id);
        state.query.set(String::new());
        state.refresh();
        window().scroll_to_with_x_and_y(0.0, 0.0);
    };
    let select_category = move |id: &'static str| {
        state.category.set(id);
        state.query.set(String::new());
        state.refresh();
    };
    let source_tabs = move |active: &'static str, idle: &'static str| {
        SOURCES
            .iter()
            .map(|&(id, label)| {
                view! {
                    <button
                        role="tab"
                        aria-selected=move || (source() == id).to_string()
                        class=move || if source() == id { active } else { idle }
                        on:click=move |_| select_source(id)
                    >
                        {label}
                    </button>
                }
            })
            .collect_view()
    };
    let heading = move || {
        let searched = state.searched.get();
        if !searched.is_empty() {
            return format!("Results for “{searched}”");
        }
        match source() {
            "moviebox" => label_of(CATEGORIES, state.category.get()).to_string(),
            "hitv" => "Browse HiTV".to_string(),
            "kisskh" => "Latest on KissKH".to_string(),
            "dramacool" => "Latest on Dramacool".to_string(),
            "tmdb" => "Popular on TMDB".to_string(),
            "aisports" => "Sport".to_string(),
            _ => "Live TV".to_string(),
        }
    };

    view! {
        <div class="min-h-screen">
            <header class=move || {
                if scrolled.get() || !has_hero() {
                    "fixed inset-x-0 top-0 z-40 border-b border-line/60 bg-ink/85 backdrop-blur-md transition-colors duration-300"
                } else {
                    "fixed inset-x-0 top-0 z-40 border-b border-transparent bg-linear-to-b from-ink/90 to-transparent transition-colors duration-300"
                }
            }>
                <div class="mx-auto flex h-16 max-w-[1500px] items-center gap-4 px-4 md:px-8">
                    <Logo />
                    <nav
                        class="ml-4 hidden items-center gap-1 rounded-full border border-line/70 bg-panel/70 p-1 backdrop-blur-md lg:flex"
                        role="tablist"
                        aria-label="Sources"
                    >
                        {source_tabs(
                            "rounded-full bg-fg px-4 py-1.5 text-sm font-semibold text-ink",
                            "rounded-full px-4 py-1.5 text-sm font-medium text-dim transition hover:text-fg",
                        )}
                    </nav>
                    <div class="ml-auto flex items-center gap-2">
                        <label
                            class="flex h-10 w-40 items-center gap-2 rounded-full border border-line bg-raised/80 px-3.5 text-dim backdrop-blur-md transition focus-within:border-accent focus-within:text-fg sm:w-64"
                            class:hidden=move || source() == "livetv"
                        >
                            {icon(ICON_SEARCH)}
                            <input
                                type="search"
                                class="w-full min-w-0 bg-transparent text-sm text-fg outline-none placeholder:text-dim"
                                aria-label="Search"
                                placeholder=move || match source() {
                                    "aisports" => "Search teams",
                                    "tmdb" => "TMDB ID",
                                    _ => "Search titles",
                                }
                                prop:value=move || state.query.get()
                                on:input=move |ev| state.query.set(event_target_value(&ev))
                                on:keydown=move |ev: KeyboardEvent| {
                                    if ev.key() == "Enter" {
                                        state.refresh();
                                    }
                                }
                            />
                        </label>
                        <a href="/config" class="icon-btn" aria-label="Admin settings" title="Admin settings">
                            {icon(ICON_SETTINGS)}
                        </a>
                    </div>
                </div>
                <nav
                    class="rail flex gap-2 overflow-x-auto px-4 pb-3 lg:hidden"
                    role="tablist"
                    aria-label="Sources"
                >
                    {source_tabs(
                        "shrink-0 rounded-full bg-fg px-4 py-1.5 text-sm font-semibold text-ink",
                        "shrink-0 rounded-full border border-line bg-panel/80 px-4 py-1.5 text-sm font-medium text-dim",
                    )}
                </nav>
            </header>

            <Hero state=state />

            <main class=move || {
                if has_hero() {
                    "mx-auto max-w-[1500px] px-4 pt-8 md:px-8"
                } else {
                    "mx-auto max-w-[1500px] px-4 pt-36 md:px-8 lg:pt-28"
                }
            }>
                <div
                    class="rail -mx-4 mb-8 flex gap-2 overflow-x-auto px-4 md:-mx-8 md:px-8"
                    class:hidden=move || source() != "moviebox"
                >
                    {CATEGORIES
                        .iter()
                        .map(|&(id, label)| {
                            view! {
                                <button
                                    aria-pressed=move || (state.category.get() == id).to_string()
                                    class=move || {
                                        if state.category.get() == id {
                                            "shrink-0 rounded-full border border-accent bg-accent/15 px-4 py-2 text-sm font-semibold text-accent transition"
                                        } else {
                                            "shrink-0 rounded-full border border-line bg-panel px-4 py-2 text-sm font-medium text-dim transition hover:border-fg/40 hover:text-fg"
                                        }
                                    }
                                    on:click=move |_| select_category(id)
                                >
                                    {label}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>

                <div
                    class="mb-6 flex flex-wrap items-end justify-between gap-4"
                    class:hidden=move || !state.rails.with(Vec::is_empty)
                >
                    <h1 class="text-2xl font-bold tracking-tight md:text-3xl">{heading}</h1>
                    <div class="flex flex-wrap gap-2">
                        <div
                            class="flex flex-wrap gap-2"
                            class:hidden=move || {
                                source() != "moviebox" || state.category.get() != "discover"
                            }
                        >
                            <Picker
                                label="Media type"
                                value=state.media_type
                                options=vec![("1".into(), "Movies".into()), ("2".into(), "Series".into())]
                                on_change=move || state.refresh()
                            />
                            <Picker
                                label="Channel"
                                value=state.channel
                                options=vec![
                                    ("2".into(), "Dramas".into()),
                                    ("1".into(), "General".into()),
                                    ("4".into(), "Short series".into()),
                                ]
                                on_change=move || state.refresh()
                            />
                        </div>
                        <div class="flex flex-wrap gap-2" class:hidden=move || !sporty()>
                            {move || {
                                let mut options = vec![(String::new(), "All sports".to_string())];
                                options.extend(sports.get());
                                view! {
                                    <Picker
                                        label="Sport"
                                        value=state.sport_id
                                        options=options
                                        on_change=move || state.refresh()
                                    />
                                }
                            }}
                            <Picker
                                label="Match status"
                                value=state.status
                                options=vec![
                                    (String::new(), "All matches".into()),
                                    ("live".into(), "Live now".into()),
                                    ("upcoming".into(), "Upcoming".into()),
                                ]
                                on_change=move || state.refresh()
                            />
                        </div>
                        <div class="flex flex-wrap gap-2" class:hidden=move || source() != "tmdb">
                            <Picker
                                label="List"
                                value=state.tmdb_type
                                options=vec![
                                    ("movie".into(), "Popular movies".into()),
                                    ("tv".into(), "Popular series".into()),
                                ]
                                on_change=move || state.refresh()
                            />
                        </div>
                        <div class="flex flex-wrap gap-2" class:hidden=move || source() != "hitv">
                            {move || {
                                let mut options = vec![("All".to_string(), "All genres".to_string())];
                                options.extend(genres.get().into_iter().map(|g| (g.clone(), g)));
                                view! {
                                    <Picker
                                        label="Genre"
                                        value=state.genre
                                        options=options
                                        on_change=move || state.refresh()
                                    />
                                }
                            }}
                            <Picker
                                label="Sort"
                                value=state.sort
                                options=vec![
                                    ("Hottest".into(), "Most popular".into()),
                                    ("Newest".into(), "Newest".into()),
                                    ("Recommend".into(), "Recommended".into()),
                                ]
                                on_change=move || state.refresh()
                            />
                        </div>
                    </div>
                </div>

                <div class="min-h-[50vh]">
                    {move || {
                        state
                            .message
                            .get()
                            .map(|(is_error, message)| {
                                let class = if is_error {
                                    "notice notice-danger mx-auto my-16 max-w-lg text-center"
                                } else {
                                    "mx-auto my-16 max-w-lg text-center text-dim"
                                };
                                view! { <p class=class>{message}</p> }
                            })
                    }}
                    <div class="flex flex-col gap-10">
                        {move || {
                            state
                                .rails
                                .get()
                                .into_iter()
                                .enumerate()
                                .map(|(index, rail)| {
                                    let ranked = index == 0 && rail.title.starts_with("Trending");
                                    view! { <RailRow state=state rail=rail ranked=ranked /> }
                                })
                                .collect_view()
                        }}
                    </div>
                    <div class=move || {
                        if sporty() {
                            "grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3"
                        } else {
                            "grid grid-cols-2 gap-x-4 gap-y-8 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                        }
                    }>
                        {move || {
                            state
                                .cards
                                .get()
                                .into_iter()
                                .map(|card| card_view(state, card, None))
                                .collect_view()
                        }}
                    </div>
                    <div class="my-16 text-center" class:hidden=move || !state.loading.get()>
                        <span class="spinner" role="status" aria-label="Loading"></span>
                    </div>
                </div>

                <div class="flex justify-center pt-10" class:hidden=move || !state.more.get()>
                    <button
                        class="btn px-8"
                        disabled=move || state.loading.get()
                        on:click=move |_| {
                            state.page.update(|p| *p += 1);
                            state.search(true);
                        }
                    >
                        "Load more"
                    </button>
                </div>
            </main>
            <Footer />
            <StreamDialog modal=state.modal />
            <picker::PickerDialog />
        </div>
    }
}

/// A labelled dropdown bound to a string signal.
#[component]
fn Picker(
    label: &'static str,
    value: RwSignal<String>,
    options: Vec<(String, String)>,
    on_change: impl Fn() + 'static,
) -> impl IntoView {
    view! {
        <select
            class="select"
            aria-label=label
            prop:value=move || value.get()
            on:change=move |ev| {
                value.set(event_target_value(&ev));
                on_change();
            }
        >
            {options
                .into_iter()
                .map(|(id, name)| {
                    let selected = id == value.get_untracked();
                    view! { <option value=id selected=selected>{name}</option> }
                })
                .collect_view()}
        </select>
    }
}

/// One horizontally scrolling row of titles.
#[component]
fn RailRow(state: State, rail: Rail, ranked: bool) -> impl IntoView {
    let track = NodeRef::<Div>::new();
    let slide = move |direction: f64| {
        if let Some(track) = track.get_untracked() {
            let options = web_sys::ScrollToOptions::new();
            options.set_left(direction * f64::from(track.client_width()) * 0.85);
            options.set_behavior(web_sys::ScrollBehavior::Smooth);
            track.scroll_by_with_scroll_to_options(&options);
        }
    };
    let title = if ranked { "Top 10 right now".to_string() } else { rail.title.clone() };
    let label = title.clone();
    let cards: Vec<Card> = if ranked { rail.cards.into_iter().take(10).collect() } else { rail.cards };
    view! {
        <section aria-label=label>
            <div class="mb-4 flex items-center justify-between gap-4">
                <h2 class="text-xl font-bold tracking-tight md:text-2xl">{title}</h2>
                <div class="hidden gap-2 md:flex">
                    <button class="icon-btn" aria-label="Scroll back" on:click=move |_| slide(-1.0)>
                        {icon(ICON_LEFT)}
                    </button>
                    <button class="icon-btn" aria-label="Scroll forward" on:click=move |_| slide(1.0)>
                        {icon(ICON_RIGHT)}
                    </button>
                </div>
            </div>
            <div
                node_ref=track
                class="rail -mx-4 flex snap-x scroll-px-4 gap-4 overflow-x-auto px-4 pb-2 md:-mx-8 md:scroll-px-8 md:px-8"
            >
                {cards
                    .into_iter()
                    .enumerate()
                    .map(|(index, card)| {
                        view! {
                            <div class=if ranked {
                                "w-40 shrink-0 snap-start sm:w-52"
                            } else {
                                "w-36 shrink-0 snap-start sm:w-44"
                            }>{card_view(state, card, ranked.then_some(index + 1))}</div>
                        }
                    })
                    .collect_view()}
            </div>
        </section>
    }
}

fn card_view(state: State, card: Card, rank: Option<usize>) -> impl IntoView {
    let opened = card.clone();
    let open = move |_| state.open(&opened);
    match card {
        Card::Media(media) => media_card(media, rank, open).into_any(),
        Card::Match(game) => match_card(game, open).into_any(),
    }
}

fn media_card(
    media: MediaCard,
    rank: Option<usize>,
    open: impl FnMut(leptos::ev::MouseEvent) + 'static,
) -> impl IntoView {
    let MediaCard { title, image, rating, year, kind, .. } = media;
    let poster = match image {
        Some(src) => view! {
            <img
                src=src
                alt=""
                loading="lazy"
                class="h-full w-full object-cover transition duration-300 group-hover:scale-105"
            />
        }
        .into_any(),
        None => view! {
            <div class="flex h-full w-full items-center justify-center bg-linear-to-br from-raised to-panel p-4 text-center font-display text-lg font-bold text-dim">
                {title.clone()}
            </div>
        }
        .into_any(),
    };
    let kind_label = match kind.as_str() {
        "movie" => "Movie",
        _ => "Series",
    };
    view! {
        <button class="group block w-full text-left" on:click=open>
            <div class="relative aspect-2/3 overflow-hidden rounded-xl bg-raised ring-1 ring-line transition group-hover:ring-2 group-hover:ring-accent">
                {poster}
                <div class="absolute inset-0 flex items-center justify-center bg-ink/40 opacity-0 transition group-hover:opacity-100 group-focus-visible:opacity-100">
                    <span class="flex h-12 w-12 items-center justify-center rounded-full bg-accent text-ink">
                        {play_glyph()}
                    </span>
                </div>
                {rank
                    .map(|rank| {
                        view! {
                            <div class="absolute inset-x-0 bottom-0 bg-linear-to-t from-ink via-ink/70 to-transparent px-3 pb-1 pt-10">
                                <span class="font-display text-6xl font-extrabold leading-none text-fg">
                                    {rank}
                                </span>
                            </div>
                        }
                    })}
            </div>
            <h3 class="mt-3 truncate font-sans text-sm font-semibold text-fg">{title}</h3>
            <p class="mt-1 flex items-center gap-2 text-xs text-dim">
                <span>{kind_label}</span>
                {(!year.is_empty()).then(|| view! { <span>{year}</span> })}
                {rating
                    .parse::<f64>()
                    .is_ok_and(|score| score > 0.0)
                    .then(|| view! { <span class="ml-auto font-semibold text-warn">"★ " {rating}</span> })}
            </p>
        </button>
    }
}

fn match_card(game: MatchCard, open: impl FnMut(leptos::ev::MouseEvent) + 'static) -> impl IntoView {
    let logo = |src: Option<String>| match src {
        Some(src) => view! { <img src=src alt="" class="h-12 w-12 object-contain" /> }.into_any(),
        None => view! { <span class="h-12 w-12 rounded-full bg-raised"></span> }.into_any(),
    };
    let teams = game.ai.then(|| {
        view! {
            <div class="mb-4 flex items-center gap-4">
                {logo(game.team1_logo.clone())} <span class="text-sm font-semibold text-dim">"vs"</span>
                {logo(game.team2_logo.clone())}
            </div>
        }
    });
    view! {
        <button class="card p-5" on:click=open>
            <div class="mb-3 flex w-full items-center justify-between gap-3 text-xs">
                <span class="truncate text-dim">{game.detail}</span>
                {if game.live {
                    view! {
                        <span class="badge shrink-0 gap-1.5 bg-danger/15 text-danger">
                            <span class="h-1.5 w-1.5 rounded-full bg-danger"></span>
                            "Live"
                        </span>
                    }
                        .into_any()
                } else {
                    view! { <span class="badge shrink-0 bg-raised text-dim">"Upcoming"</span> }.into_any()
                }}
            </div>
            {teams}
            <h3 class="w-full font-sans text-base font-semibold text-fg">{game.title}</h3>
            <span class="mt-4 inline-flex items-center gap-2 text-sm font-semibold text-accent">
                {play_glyph()} "Watch"
            </span>
        </button>
    }
}

#[component]
fn Hero(state: State) -> impl IntoView {
    let wide = window().inner_width().ok().and_then(|w| w.as_f64()).unwrap_or(1024.0) > 768.0;
    let step = move |delta: isize| {
        let count = state.hero.with_untracked(Vec::len) as isize;
        if count > 0 {
            state.hero_index.update(|i| *i = (*i as isize + delta).rem_euclid(count) as usize);
        }
    };
    view! {
        <section
            class="relative h-[76vh] min-h-[540px] overflow-hidden bg-ink md:h-[82vh]"
            class:hidden=move || state.hero.with(Vec::is_empty)
            aria-label="Featured titles"
        >
            {move || {
                state
                    .hero
                    .get()
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| hero_slide(state, index, item, wide))
                    .collect_view()
            }}
            <div class="absolute inset-x-0 bottom-0 z-20 mx-auto flex max-w-[1500px] items-end justify-end gap-3 px-4 pb-8 md:px-8">
                <button class="icon-btn" aria-label="Previous title" on:click=move |_| step(-1)>
                    {icon(ICON_LEFT)}
                </button>
                <div class="hidden gap-2 lg:flex">
                    {move || {
                        state
                            .hero
                            .get()
                            .into_iter()
                            .enumerate()
                            .map(|(index, item)| {
                                let active = move || state.hero_index.get() == index;
                                view! {
                                    <button
                                        aria-label=format!("Show {}", item.title)
                                        aria-current=move || active().then_some("true")
                                        class=move || {
                                            if active() {
                                                "relative h-20 w-14 shrink-0 overflow-hidden rounded-lg ring-2 ring-fg transition"
                                            } else {
                                                "relative h-20 w-14 shrink-0 overflow-hidden rounded-lg opacity-50 ring-1 ring-line transition hover:opacity-100"
                                            }
                                        }
                                        on:click=move |_| state.hero_index.set(index)
                                    >
                                        <img src=item.poster.clone() alt="" class="h-full w-full object-cover" />
                                        {move || {
                                            active()
                                                .then(|| {
                                                    view! {
                                                        <span class="absolute inset-x-0 bottom-0 h-1 origin-left animate-hero-progress bg-accent"></span>
                                                    }
                                                })
                                        }}
                                    </button>
                                }
                            })
                            .collect_view()
                    }}
                </div>
                <button class="icon-btn" aria-label="Next title" on:click=move |_| step(1)>
                    {icon(ICON_RIGHT)}
                </button>
            </div>
        </section>
    }
}

fn hero_slide(state: State, index: usize, item: HeroItem, wide: bool) -> impl IntoView {
    let active = move || state.hero_index.get() == index;
    let background = format!("background-image: url('{}')", item.background.replace('\'', "%27"));
    let trailer = item.trailer.clone();
    let poster = item.background.clone();
    // Only the visible slide plays its trailer, so a dozen videos never load at once.
    let video = move || {
        (wide && !trailer.is_empty() && active()).then(|| {
            view! {
                <video
                    class="absolute inset-0 h-full w-full object-cover"
                    autoplay=true
                    prop:muted=true
                    loop=true
                    playsinline=true
                    poster=poster.clone()
                    src=trailer.clone()
                ></video>
            }
        })
    };
    let play = {
        let item = item.clone();
        move |_| {
            state.modal.load(Request::MovieBox {
                id: item.id.clone(),
                path: item.path.clone(),
                title: item.title.clone(),
                kind: item.kind.clone(),
                subject_type: item.subject_type.clone(),
            })
        }
    };
    let trailer_button = (!item.trailer.is_empty()).then(|| {
        let url = item.trailer.clone();
        let title = format!("{} (trailer)", item.title);
        view! {
            <button
                class="btn btn-outline px-6 py-3"
                on:click=move |_| {
                    state.modal.load(Request::Trailer { url: url.clone(), title: title.clone() })
                }
            >
                "Watch trailer"
            </button>
        }
    });
    let kind = if item.kind == "movie" { "Movie" } else { "Series" };
    view! {
        <div
            class=move || {
                if active() {
                    "absolute inset-0 z-10 opacity-100 transition-opacity duration-700"
                } else {
                    "pointer-events-none absolute inset-0 z-0 opacity-0 transition-opacity duration-700"
                }
            }
            aria-hidden=move || (!active()).to_string()
        >
            <div class="absolute inset-0 bg-cover bg-center" style=background></div>
            {video}
            <div class="absolute inset-0 bg-linear-to-r from-ink via-ink/60 to-transparent"></div>
            <div class="absolute inset-0 bg-linear-to-t from-ink via-transparent to-transparent"></div>
            <div class="absolute inset-x-0 bottom-0 mx-auto max-w-[1500px] px-4 pb-24 md:px-8 lg:pb-16">
                <div class="max-w-2xl">
                    <p class="mb-4 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm font-medium text-fg/85">
                        <span class="badge bg-fg/15 text-fg backdrop-blur-sm">{kind}</span>
                        {(!item.year.is_empty()).then(|| view! { <span>{item.year.clone()}</span> })}
                        {(!item.rating.is_empty())
                            .then(|| {
                                view! { <span class="font-semibold text-warn">"★ " {item.rating.clone()}</span> }
                            })}
                        {(!item.genre.is_empty()).then(|| view! { <span>{item.genre.clone()}</span> })}
                    </p>
                    <h2 class="mb-4 text-4xl font-extrabold leading-[1.05] tracking-tight text-balance text-fg md:text-6xl">
                        {item.title.clone()}
                    </h2>
                    <p class="mb-7 line-clamp-3 max-w-xl text-base leading-relaxed text-fg/80">
                        {item.description}
                    </p>
                    <div class="flex flex-wrap gap-3">
                        <button class="btn btn-primary px-7 py-3 text-base" on:click=play>
                            {play_glyph()} "Play"
                        </button>
                        {trailer_button}
                    </div>
                </div>
            </div>
        </div>
    }
}
