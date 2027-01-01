import Constants from "expo-constants";
import { useSyncExternalStore } from "react";

const PORT = 5150;

/**
 * Expo Go loads the app from the Mac that runs `expo start`, so that Mac's
 * network address is known; the iSTREAM server runs on the same machine.
 */
function detected(): string {
  const fromEnv = process.env.EXPO_PUBLIC_API_URL;
  if (fromEnv) return fromEnv.replace(/\/+$/, "");
  const host = Constants.expoConfig?.hostUri?.split(":")[0];
  return `http://${host || "localhost"}:${PORT}`;
}

let current = detected();
const listeners = new Set<() => void>();

export function serverUrl(): string {
  return current;
}

export function detectedServerUrl(): string {
  return detected();
}

/** Point the app at another server until it is reloaded. Empty restores the detected one. */
export function setServerUrl(next: string) {
  const cleaned = next.trim().replace(/\/+$/, "");
  current = cleaned ? (/^https?:\/\//.test(cleaned) ? cleaned : `http://${cleaned}`) : detected();
  listeners.forEach((notify) => notify());
}

export function useServerUrl(): string {
  return useSyncExternalStore(
    (notify) => {
      listeners.add(notify);
      return () => listeners.delete(notify);
    },
    serverUrl,
  );
}

/**
 * Make an address from the server usable on the phone: paths get the server
 * in front, and links the server wrote for itself ("localhost") are pointed
 * at the Mac instead, because on a phone localhost is the phone.
 */
export function reachable(url: string): string {
  if (!url) return url;
  if (url.startsWith("/")) return current + url;
  return url.replace(/^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])(:\d+)?/i, current);
}
