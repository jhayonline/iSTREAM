//! What every stream provider's results go through before they reach the
//! player: quality filters, the cache, and wrapping in the stream proxy.
//!
//! A stream is a JSON object with at least `url`, `title`, `quality` and
//! `format`; providers may add `headers`, `subtitles`, `provider`, `codecs`.

pub mod cache;
pub mod filters;
pub mod proxy;
