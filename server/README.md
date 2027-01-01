# iSTREAM server

The iSTREAM server, written in Rust on [Loco](https://loco.rs). It replaced
the original Node server and the separate Rust stream engine; this is now
the only backend, and the client's dev server forwards to it on port 5150.

## What is ported

| Area | Routes |
|---|---|
| Web client | serves `../client/dist`; `/config` is guarded; old `.html` addresses redirect |
| Sign-in | `/auth/login`, `/auth/session`, `/auth/logout`, `/auth/change-password` |
| System | `/api/health`, `/api/status`, `/api/providers`, `/api/config`, `/api/cache/clear`, `/api/restart` |
| MovieBox | everything under `/api/moviebox` (catalogue, search, hero, playback lookup) |
| HiTV | everything under `/api/hitv`, also answering as `/api/sflix` (listings, search, show info, library crawl, hero, playback lookup) |
| KissKH | `/api/kdrama/search`, `/api/kdrama/latest`; `/api/kdrama/streams` answers with an empty list for now |
| Streams by TMDB id | `/api/streams/{movie\|tv\|series}/{id}`, the same with `/live` as server-sent events, `/api/streams/drama/…`, `/api/streams/anime/…` |
| Stream proxy | `/m3u8-proxy`, `/ts-proxy`, `/sub-proxy` |
| TMDB | `/api/tmdb/search`, `/trending`, `/popular?type=`, `/movie/now-playing`, `/movie/popular`, `/tv/popular` (need a TMDB key) |
| Sports | `/api/aisports/leagues`, `/list`, `/flow/{id}`, `/play/{id}`; lookups by name at `/api/sports-stream/…` and `/api/ppv/streams/…` |
| LiveTV | `/api/livetv`, `/sports`, `/matches`, `/match?url=&resolve=true` (opens each broadcast and returns playable streams) |
| One-click play | `/api/play/{movie\|tv}/{id}` picks the best stream that answers; `?redirect=1` sends the player straight to it |
| Notifications | `/api/notifications/register` stores device tokens; `/cron` and `/test` need `NOTIFICATION_SECRET` and work out the digest but send nothing |
| Reference | `/api/docs` (page) and `/api/docs/openapi.json`, both built from the live route table; `/api/metrics` |

## The stream engine

The old axum server (`server/istream-engine`) now lives in `src/engine/`
and runs inside this app: no second process, no second port. Its code is
kept close to the original. `src/engine/mount.rs` is the join:

- Requests for routes only the engine serves are handed to the engine's
  own router, with its own middleware (rate limit, CORS, compression).
  Where both had a route, the Loco controller keeps it.
- `/api/streams/{kind}/{id}`, its `/live` form and `/api/play` also ask the
  engine's provider registry (about twenty plain-HTTP providers, with its
  circuit breaker). Providers that go by id are asked even without a TMDB
  key; the ones that search by name need one. `ENGINE_PROVIDERS=false`
  turns this off.
- The three proxy paths are shared. Links the engine wrote carry a `url`
  parameter and go to its proxy; the rest go to the Loco proxy.

| Engine area | Routes |
|---|---|
| Anime | `/api/anime/search`, `/latest`, `/category`, `/home`, `/detail/{slug}`, `/episodes/{id}`, `/servers`, `/stream`, `/discover`, `/filters`, `/schedule` |
| Drama | `/api/drama/kisskh/…`, `/kissasian/…`, `/kissasian_top/…`, `/moviebox/…`, `/api/drama/detail` |
| Sports | `/api/sports/…` and the extra `/api/aisports/` routes (`latest`, `league-tabs`, `matches…`, `home`, `detail/{id}`) |
| Streams | `/api/streams/luna/…`, `/xyra/…`, `/animexin/search`, `/animekill/search`, `/api/warm/…`, `/api/download/…` |
| TMDB, MovieBox | `/api/tmdb/home`, `/discover`, `/movie/top-rated`, `/tv/top-rated`, `/tv/on-the-air`; `/api/moviebox/detail` |
| System | `/health`, `/health/version`, `/metrics` (Prometheus), `/api/proxy`, `/storage/enc.key`, `/api/auth/token` |

What changed on the way in:

- Redis is gone; the engine's caches are in memory only.
- The account sessions that were written into the source (MovieBox, SFlix)
  are removed. Without one configured those two providers find nothing.
- Links are signed with this app's JWT secret, not a built-in default, and
  `API_KEY` is empty unless set, so the engine's routes are as open as the
  rest of the API.
- The proxy's list of hosts trusted without a signature now checks the
  host itself. Before, any address that merely mentioned a trusted name
  was let through.
- Nothing starts crawling at boot. The engine's catalogue caches fill as
  they are asked.

Still as the engine had them: its feature switches are environment
variables (`ENABLE_KISSKH`, `ENABLE_VIXSRC`, `ENABLE_XYRA_VIXSRC`,
`ENABLE_XYRA_AUREX`; KissKH answers "disabled" until switched on), and it
reads sessions from a `utils/user-config.json` file rather than from the
admin panel's settings. Its lints are switched off as a block.

## Run it

Needs Rust, a local Postgres, and the client built once (`trunk build --release`
in `../client`).

```sh
createdb istream_development
cargo loco start          # http://localhost:5150
```

The first start creates an admin: sign in as `admin` with password `change-me`,
then change it on the sign-in page.

`DATABASE_URL`, `PORT`, `CLIENT_DIR` and the other variables named in
`config/development.yaml` override the defaults.

## Settings

Defaults come from the `settings:` block in `config/<env>.yaml`. The admin panel
stores its changes in the `settings` table, one row per overridden key, and they
take effect on the next request.

`admin_auth` decides whether the admin API and `/config` need a signed-in admin.
It is off in development and on in production.

## Check your work

```sh
createdb istream_test     # once
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
cargo loco routes         # every registered route
```

## Bringing settings over from Node

```sh
cargo loco task settings:import            # reads utils/user-config.json
cargo loco task settings:import file:/path/to/user-config.json
```

Copies what the Node admin panel saved into the `settings` table. It prints
the names it imported, never the values.

## How streams reach the player

Every provider returns streams as JSON objects (`url`, `title`, `quality`,
`format`, optional `headers` and `subtitles`). Before they are sent out they
go through `src/streams`: the admin panel's quality rules (`filters`), a
four-hour cache (`cache`), and the proxy (`proxy`), which swaps each URL for
one of ours carrying a signed token. The proxy routes only fetch addresses
this server signed, and never ones on this machine or a private network.

## Providers that need a browser

Some sites only reveal a stream to a real browser. For those the server
starts the Chrome installed on this machine, headless, opens the player
page, presses play, and notes which playlist the player asks for
(`src/browser.rs`). Nothing is downloaded to make this work.

They are off by default, because every lookup loads whole player pages:

```sh
BROWSER_PROVIDERS=true cargo loco start
# CHROME_PATH=/path/to/chrome picks a different browser
```

| Provider (setting) | Shown as | Asked by |
| --- | --- | --- |
| `vidsrc-embed`, `vidsrccc-playwright`, `vidrock` | Nebula, Vertex, Luna | `/api/streams/{kind}/{tmdb_id}`, `/api/play` |
| `vidsrc-icu`, `vidsrc-xyz` (off unless enabled) | Stellar, Solar | same |
| `kisskh`, `kissasian` | Zenith, Pearl | `/api/streams/drama/{kind}/{tmdb_id}`, `/api/kdrama/streams/{id}/{episode}` |
| `anikai` | Anikai | `/api/streams/anime/{slug}/{episode}` |
| `ppv` | Event | `/api/ppv/streams/...`, pay-per-view addresses |
| `streamed`, `livesport` | Relay, Stadium | `/api/sports-stream/...`, when nothing cheaper answers |

**These providers have not been run against the live sites.** They were
written from the Node providers; the selectors, addresses and answer shapes
are Node's and may have drifted. What is checked: the parsing and address
building (unit tests), and the browser engine itself, against a stand-in
page served from this machine:

```sh
cargo test --lib -- --ignored watches_a_page   # starts Chrome, no internet
```

Up to three browsers run at once; further lookups wait their turn. Each
visit gets a throwaway profile that is deleted afterwards.

Known gaps:

- MovieBox, HiTV and SFlix are one upstream service, and it hands guests a
  23-second notice clip in place of every title. Those clips are dropped, so
  playback lookups there come back empty until a signed-in session is
  configured.
- MovieBox is found by title, so it needs a TMDB key (`tmdb_api_keys`) to
  turn the id into one. The browser-driven embeds below go by id alone.
- LiveTV broadcasts are opened over plain HTTP: the player page embeds a
  second page that names the playlist. Broadcasts that need other software
  (AceStream) come back with an error instead of a stream.
- Push delivery is not ported: Node sent through a Firebase project that
  is not this server's. Device tokens are stored so delivery can be added.
- Not ported because the upstream is gone: the anime API (`myani.cfd`
  answers 521) and MP4Hydra (its lookup endpoint now redirects home).
  Vixsrc moved its playlist behind page scripts.
- Videasy is not ported: its answers are decoded by a WebAssembly module
  this server does not run.
- The HiTV hero also needs a TMDB key. The library crawl starts on the first
  request to `/api/hitv/library` and takes a few minutes.

`cargo test -- --ignored plays_a_public_stream` plays a public test stream
through the proxy end to end; it needs the internet.
