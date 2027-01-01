//! The admin panel's minimum-quality and codec rules.

use serde_json::{Map, Value};

/// A quality label as a comparable number; 0 when it says nothing.
#[must_use]
pub fn quality_rank(label: &str) -> f64 {
    let label = label.to_lowercase();
    let named: [(&str, f64); 20] = [
        ("auto", 1080.0),
        ("4k", 2160.0),
        ("2160", 2160.0),
        ("1440", 1440.0),
        ("1080", 1080.0),
        ("720", 720.0),
        ("576", 576.0),
        ("480", 480.0),
        ("360", 360.0),
        ("240", 240.0),
        ("hd", 720.0),
        ("sd", 480.0),
        ("cam", 100.0),
        ("ts", 200.0),
        ("scr", 300.0),
        ("dvdscr", 350.0),
        ("r5", 400.0),
        ("r6", 400.0),
        ("org", 4320.0),
        ("", 0.0),
    ];
    named
        .iter()
        .find(|(name, _)| !name.is_empty() && label.contains(name))
        .map_or(0.0, |(_, rank)| *rank)
}

/// Drop streams below the configured minimum quality, and those with an
/// excluded codec.
#[must_use]
pub fn apply(streams: Vec<Value>, config: &Map<String, Value>) -> Vec<Value> {
    let minimum = match config.get("minQualities") {
        Some(Value::String(label)) => Some(label.as_str()),
        Some(rules) => rules["default"].as_str(),
        None => None,
    };
    let floor = minimum
        .filter(|label| !label.eq_ignore_ascii_case("all"))
        .map_or(0.0, quality_rank);
    let flag = |key: &str| {
        config
            .get("excludeCodecs")
            .is_some_and(|rules| rules[key] == true)
    };
    let (no_dolby_vision, no_hdr) = (flag("excludeDV"), flag("excludeHDR"));

    streams
        .into_iter()
        .filter(|stream| {
            floor == 0.0 || quality_rank(stream["quality"].as_str().unwrap_or_default()) >= floor
        })
        .filter(|stream| {
            let Some(codecs) = stream["codecs"].as_array() else {
                return true;
            };
            let has = |names: &[&str]| {
                codecs
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|codec| names.contains(&codec))
            };
            !(no_dolby_vision && has(&["DV"])) && !(no_hdr && has(&["HDR", "HDR10", "HDR10+"]))
        })
        .collect()
}
