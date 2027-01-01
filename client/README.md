# iSTREAM Client

The web UI for iSTREAM, written in Rust with [Leptos](https://leptos.dev)
(client-side rendered, compiled to WebAssembly) and styled with Tailwind CSS.

## Pages

| Route | Source | Purpose |
|-------|--------|---------|
| `/` | `src/pages/home.rs` | Browse each source, search, pick a stream and play it |
| `/login` | `src/pages/login.rs` | Admin sign-in and change password |
| `/config` | `src/pages/admin.rs` | Admin panel: status, settings, providers, keys |
| `/player` | `src/pages/diagnostics.rs` | Fetch, decrypt and time every stream for a title |
| `/test-player` | `src/pages/proxy_test.rs` | Load an M3U8 through hls.js and watch its events |

Shared code: `src/api.rs` (HTTP and JSON helpers), `src/js.rs` and `src/hls.rs`
(interop with hls.js), `src/layout.rs` (top bar). Theme tokens and the few
shared component classes are in `input.css`.

## Prerequisites

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk
```

Trunk downloads the Tailwind CLI and `wasm-bindgen` by itself on the first build.

## Build

```sh
trunk build --release
```

The output goes to `dist/`. The iSTREAM server serves that folder, so check
this repo out next to it:

```
iSTREAM/
  server/
  client/   <- this repo
```

Start the server (`npm start` in `server/`) and open http://localhost:24608/.
If the client lives elsewhere, set `CLIENT_DIR` in the server's environment to
the `dist` folder's path.

## Develop

```sh
trunk serve
```

This serves the app on http://localhost:8080 with live reload and forwards
`/api`, `/auth` and the stream proxies to a server on port 24608 (see
`Trunk.toml`).
