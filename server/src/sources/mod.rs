//! Clients for the upstream sites the catalogue and streams come from.

pub mod anikai;
pub mod embeds;
pub mod kissasian;
pub mod kisskh;
pub mod live_embeds;
pub mod livetv;
pub mod moviebox;
pub mod sports;
pub mod tmdb;

use std::fmt;

/// An upstream site failed or answered with something unusable.
#[derive(Debug)]
pub struct SourceError(pub String);

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceError {}

impl From<reqwest::Error> for SourceError {
    fn from(error: reqwest::Error) -> Self {
        // The URL can carry an API key; keep it out of messages.
        Self(error.without_url().to_string())
    }
}

pub type SourceResult<T> = std::result::Result<T, SourceError>;
