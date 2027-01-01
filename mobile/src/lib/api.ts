import { reachable, serverUrl } from "@/lib/server";

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status = 0,
  ) {
    super(message);
  }
}

export async function getJson<T = unknown>(path: string, timeoutMs = 45000): Promise<T> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  let response: Response;
  try {
    response = await fetch(serverUrl() + path, { signal: controller.signal });
  } catch {
    throw new ApiError(
      controller.signal.aborted
        ? "The server took too long to answer."
        : `Can't reach the server at ${serverUrl()}. Check that it is running and that this phone is on the same network.`,
    );
  } finally {
    clearTimeout(timer);
  }
  let body: unknown = null;
  try {
    body = await response.json();
  } catch {
    // Not JSON: fall through to the status check.
  }
  const message = (body as { error?: unknown; message?: unknown } | null) ?? {};
  if (!response.ok) {
    throw new ApiError(
      String(message.error || message.message || `The server answered with an error (${response.status}).`),
      response.status,
    );
  }
  return body as T;
}

/** One poster in a rail or grid, whichever catalogue it came from. */
export type Title = {
  source: "moviebox" | "tmdb";
  id: string;
  title: string;
  poster: string;
  backdrop: string;
  year: string;
  rating: string;
  overview: string;
  series: boolean;
  /** MovieBox only: the path its play lookup needs. */
  path: string;
};

type Raw = Record<string, any>;

function rating(value: unknown): string {
  const n = Number(value);
  return Number.isFinite(n) && n > 0 ? n.toFixed(1) : "";
}

export function fromMovieBox(raw: Raw): Title {
  const subject = Number(raw.subjectType);
  const path = String(raw.detailPath ?? "");
  return {
    source: "moviebox",
    id: String(raw.id ?? ""),
    title: String(raw.title ?? "Untitled"),
    poster: String(raw.cover ?? ""),
    backdrop: String(raw.stills?.url || raw.cover || ""),
    year: String(raw.releaseDate ?? "").slice(0, 4),
    rating: rating(raw.rating),
    overview: String(raw.description ?? ""),
    series: subject === 2 || subject === 7 || raw.type === "tv" || path.includes("/series/"),
    path,
  };
}

const TMDB_IMAGE = "https://image.tmdb.org/t/p/";

export function fromTmdb(raw: Raw): Title {
  const series = raw.media_type === "tv" || (!raw.title && !!raw.name);
  return {
    source: "tmdb",
    id: String(raw.id ?? ""),
    title: String(raw.title || raw.name || "Untitled"),
    poster: raw.poster_path ? `${TMDB_IMAGE}w342${raw.poster_path}` : "",
    backdrop: raw.backdrop_path ? `${TMDB_IMAGE}w780${raw.backdrop_path}` : "",
    year: String(raw.release_date || raw.first_air_date || "").slice(0, 4),
    rating: rating(raw.vote_average),
    overview: String(raw.overview ?? ""),
    series,
    path: "",
  };
}

export type Section = { title: string; items: Title[] };

export async function homeSections(): Promise<Section[]> {
  const data = await getJson<{ sections?: { title: string; items: Raw[] }[] }>("/api/moviebox/home");
  return (data.sections ?? [])
    .map((section) => ({ title: section.title, items: (section.items ?? []).map(fromMovieBox).filter((t) => t.id) }))
    .filter((section) => section.items.length > 0);
}

export async function heroTitles(): Promise<Title[]> {
  const data = await getJson<{ items?: Raw[] }>("/api/moviebox/hero");
  return (data.items ?? []).map(fromMovieBox).filter((t) => t.id && t.backdrop);
}

export async function tmdbTrending(): Promise<Title[]> {
  const data = await getJson<{ results?: Raw[] } | Raw[]>("/api/tmdb/trending");
  const rows = Array.isArray(data) ? data : (data.results ?? []);
  return rows.filter((r) => r.media_type !== "person").map(fromTmdb).filter((t) => t.poster);
}

export async function search(query: string): Promise<Title[]> {
  const q = encodeURIComponent(query);
  const [moviebox, tmdb] = await Promise.allSettled([
    getJson<{ items?: Raw[] }>(`/api/moviebox/search?keyword=${q}&page=1`),
    getJson<{ results?: Raw[] } | Raw[]>(`/api/tmdb/search?q=${q}`),
  ]);
  if (moviebox.status === "rejected" && tmdb.status === "rejected") throw moviebox.reason;
  const first = moviebox.status === "fulfilled" ? (moviebox.value.items ?? []).map(fromMovieBox) : [];
  const tmdbRows =
    tmdb.status === "fulfilled" ? (Array.isArray(tmdb.value) ? tmdb.value : (tmdb.value.results ?? [])) : [];
  const second = tmdbRows.filter((r) => r.media_type !== "person").map(fromTmdb);
  return [...first, ...second].filter((t) => t.id && t.poster);
}

export type Match = { id: string; title: string; when: string; live: boolean; url: string };

export async function liveMatches(): Promise<Match[]> {
  const data = await getJson<{ matches?: Raw[] }>("/api/livetv/matches");
  return (data.matches ?? []).map((m) => ({
    id: String(m.id ?? m.url),
    title: String(m.title ?? "Match"),
    when: String(m.timeText ?? ""),
    live: !!m.isLive,
    url: String(m.url ?? ""),
  }));
}

export type Stream = { url: string; provider: string; quality: string; note: string };

function streamsFrom(rows: Raw[] | undefined): Stream[] {
  return (rows ?? [])
    .map((s, index) => ({
      url: reachable(String(s.proxyUrl || s.url || "")),
      provider: String(s.provider || `Stream ${index + 1}`),
      quality: String(s.quality || "Auto"),
      note: String(s.language || s.title || ""),
    }))
    .filter((s) => s.url);
}

/** The server answers 404 when no source has the title: that is an empty list, not a failure. */
async function lookup(path: string): Promise<Stream[]> {
  try {
    const data = await getJson<{ streams?: Raw[] }>(path, 90000);
    return streamsFrom(data.streams);
  } catch (error) {
    if (error instanceof ApiError && error.status === 404) return [];
    throw error;
  }
}

export async function titleStreams(title: Pick<Title, "source" | "id" | "path" | "series">, season: number, episode: number) {
  if (title.source === "moviebox") {
    const path = title.path.startsWith("/") ? title.path : `/${title.path}`;
    const [s, e] = title.series ? [season, episode] : [0, 0];
    return lookup(`/api/moviebox/play/${title.id}${path}?season=${s}&episode=${e}`);
  }
  const kind = title.series ? "series" : "movie";
  const query = title.series ? `?season=${season}&episode=${episode}` : "";
  return lookup(`/api/streams/${kind}/${title.id}${query}`);
}

export async function matchStreams(url: string): Promise<Stream[]> {
  return lookup(`/api/livetv/match?url=${encodeURIComponent(url)}&resolve=true`);
}
