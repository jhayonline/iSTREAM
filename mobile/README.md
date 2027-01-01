# iSTREAM mobile

The phone app for iSTREAM, built with Expo (SDK 58) and Expo Router. It talks
to the same server as the web client, in `../server`.

## Run it on a phone

1. Start the server on your Mac: `cd ../server && cargo loco start`.
2. Start the app: `cd ../mobile && npx expo start`.
3. Open the Camera app on the iPhone, scan the QR code, and open it in Expo Go.

The phone and the Mac must be on the same network. The app works out the
Mac's address by itself (it is the machine Expo Go loaded the app from) and
calls the server there on port 5150. The Server tab shows the address in use
and whether it answers; to point the app somewhere else, change it there or
start with `EXPO_PUBLIC_API_URL=http://host:5150 npx expo start`.

## What is in it

- `src/app` – the screens: Home, Search, Live sport and Server tabs, the
  title page (`watch`) and the video player (`player`).
- `src/components` – posters, rails, the hero and the shared loading, error
  and empty states.
- `src/lib/api.ts` – every call to the server and the shapes the screens use.
- `src/lib/server.ts` – finding the server and fixing its links for a phone.
- `src/theme.ts` – the colours, matching the web client.

## Checks

`npm run typecheck` runs the TypeScript compiler. There are no tests yet.
