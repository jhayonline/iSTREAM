# iSTREAM

A streaming site for films, series and live sport, with a website and a
phone app on one server. A hobby project.

| Website | Phone |
| --- | --- |
| <img src="docs/screenshots/web-home.png" alt="The website's home page" width="620"> | <img src="docs/screenshots/mobile-home.jpeg" alt="The phone app's home screen" width="220"> |

## What is in here

| Folder | What it is | Built with |
| --- | --- | --- |
| [`server/`](server/README.md) | The backend: catalogues, stream lookups and the video proxy | Rust, [Loco](https://loco.rs), Postgres |
| [`client/`](client/README.md) | The website | Rust, [Leptos](https://leptos.dev), Tailwind |
| [`mobile/`](mobile/README.md) | The phone app | [Expo](https://expo.dev), React Native |

## Run it

The server needs a local Postgres; see [`server/README.md`](server/README.md)
for the first-time setup.

```sh
# Server, on http://localhost:5150
cd server && cargo loco start

# Website, on http://localhost:8080
cd client && trunk serve

# Phone app: scan the QR code with Expo Go
cd mobile && bun install && bun run start
```

The phone has to be on the same network as the machine running the server.

Catalogue data comes from TMDB among other sources. This product uses the
TMDB API but is not endorsed or certified by TMDB.
