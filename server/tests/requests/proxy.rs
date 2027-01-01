use istream_server::{app::App, streams::proxy};
use loco_rs::testing::prelude::*;
use reqwest::Url;
use serde_json::{json, Map, Value};
use serial_test::serial;

#[tokio::test]
#[serial]
async fn refuses_requests_without_a_valid_token() {
    request::<App, _, _>(|request, _ctx| async move {
        for route in ["/m3u8-proxy", "/ts-proxy", "/sub-proxy"] {
            let res = request.get(route).await;
            assert_eq!(res.status_code(), 403, "{route}");
            assert_eq!(
                res.json::<Value>()["error"],
                "Signed proxy token required",
                "{route}"
            );

            // A bare address is not enough: only URLs this server signed are fetched.
            let res = request
                .get(&format!("{route}?url=https://example.com/a.m3u8"))
                .await;
            assert_eq!(res.status_code(), 403, "{route}");

            let res = request.get(&format!("{route}?h_token=forged")).await;
            assert_eq!(res.status_code(), 403, "{route}");
            assert_eq!(
                res.json::<Value>()["error"],
                "Invalid or expired token",
                "{route}"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn refuses_tokens_for_internal_addresses() {
    request::<App, _, _>(|request, ctx| async move {
        for target in [
            "http://127.0.0.1:5432/",
            "http://localhost/x.ts",
            "http://192.168.1.1/x.ts",
            "file:///etc/passwd",
        ] {
            let token = proxy::seal(&ctx, target, &Map::new()).unwrap();
            let res = request.get(&format!("/ts-proxy?h_token={token}")).await;
            assert!(matches!(res.status_code().as_u16(), 400 | 403), "{target}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tokens_round_trip_and_sessions_are_not_tokens() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let mut headers = Map::new();
    headers.insert("Referer".into(), "https://example.com/".into());

    let token = proxy::seal(ctx, "https://cdn.example.com/a.m3u8?x=1", &headers).unwrap();
    let (url, carried) = proxy::open(ctx, &token).unwrap();
    assert_eq!(url, "https://cdn.example.com/a.m3u8?x=1");
    assert_eq!(carried, headers);

    // A token signed with the same secret for another purpose must not pass.
    let secret = &ctx.config.get_jwt_config().unwrap().secret;
    let session = loco_rs::auth::jwt::JWT::new(secret)
        .generate_token(60, "some-user".to_string(), Map::new())
        .unwrap();
    assert!(proxy::open(ctx, &session).is_none());
}

#[tokio::test]
#[serial]
async fn wraps_streams_and_subtitles_in_proxy_urls() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let streams = vec![
        json!({ "url": "https://cdn.example.com/film.mp4?sig=1", "format": "mp4",
                "subtitles": [{ "url": "https://cdn.example.com/en.srt", "lang": "en" }] }),
        json!({ "url": "https://cdn.example.com/live/master.m3u8", "format": "hls" }),
        json!({ "url": "https://cdn.example.com/direct.mp4", "skipProxy": true }),
    ];
    let wrapped = proxy::wrap(ctx, streams, "http://localhost:5150").unwrap();

    let film = wrapped[0]["url"].as_str().unwrap();
    assert!(film.starts_with("http://localhost:5150/ts-proxy?h_token="));
    let subtitle = wrapped[0]["subtitles"][0]["url"].as_str().unwrap();
    assert!(subtitle.starts_with("http://localhost:5150/sub-proxy?h_token="));
    assert!(wrapped[1]["url"]
        .as_str()
        .unwrap()
        .starts_with("http://localhost:5150/m3u8-proxy?h_token="));
    assert_eq!(wrapped[2]["url"], "https://cdn.example.com/direct.mp4");

    // Wrapping twice leaves an already proxied stream alone.
    let again = proxy::wrap(ctx, wrapped.clone(), "http://localhost:5150").unwrap();
    assert_eq!(again[0]["url"], wrapped[0]["url"]);
}

#[tokio::test]
#[serial]
async fn rewrites_every_uri_in_a_playlist() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let playlist = "#EXTM3U\n\
        #EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=800000\n\
        low/index.m3u8\n\
        #EXTINF:6.0,\n\
        seg-1.ts\n\
        #EXTINF:6.0,\n\
        https://other.example.com/seg-2.ts?e=9\n\
        #EXT-X-ENDLIST";
    let base = Url::parse("https://cdn.example.com/show/master.m3u8?token=abc").unwrap();
    let rewritten =
        proxy::rewrite_playlist(ctx, playlist, &base, "http://host", &Map::new()).unwrap();
    let lines: Vec<&str> = rewritten.lines().collect();

    let target = |line: &str| {
        let token = line
            .split("h_token=")
            .nth(1)
            .unwrap()
            .split(['&', '"'])
            .next()
            .unwrap();
        proxy::open(ctx, token).unwrap().0
    };
    assert_eq!(lines[0], "#EXTM3U");
    assert!(lines[1].starts_with("#EXT-X-KEY:METHOD=AES-128,URI=\"http://host/ts-proxy?h_token="));
    assert_eq!(target(lines[1]), "https://cdn.example.com/show/key.bin");
    assert!(lines[3].starts_with("http://host/m3u8-proxy?h_token="));
    // The playlist's own signature is carried to what it lists.
    assert_eq!(
        target(lines[3]),
        "https://cdn.example.com/show/low/index.m3u8?token=abc"
    );
    assert!(lines[5].starts_with("http://host/ts-proxy?h_token="));
    assert_eq!(
        target(lines[5]),
        "https://cdn.example.com/show/seg-1.ts?token=abc"
    );
    assert_eq!(
        target(lines[7]),
        "https://other.example.com/seg-2.ts?e=9&token=abc"
    );
    assert_eq!(lines[8], "#EXT-X-ENDLIST");
}

#[test]
fn cuts_ad_segments_from_a_playlist() {
    let playlist =
        "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:6.0,\na.ts\n#EXTINF:1.0,\nsting.ts\n\
        #EXTINF:4.0,\nhttps://doubleclick.example/x.ts\n#EXTINF:5.5,\nb.ts\n#EXT-X-ENDLIST";
    let (cleaned, removed) = proxy::strip_ads(playlist);
    assert_eq!(removed, 2);
    assert_eq!(
        cleaned,
        "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\na.ts\n#EXTINF:5.5,\nb.ts\n#EXT-X-ENDLIST"
    );
}

#[test]
fn converts_subrip_to_webvtt() {
    let srt = "1\r\n00:00:01,000 --> 00:00:02,500\r\nHello\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\n1999\r\n";
    let vtt = proxy::srt_to_vtt(srt);
    assert!(vtt.starts_with("WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nHello\n"));
    assert!(vtt.contains("00:00:03.000 --> 00:00:04.000"));
}

#[test]
fn picks_content_types_and_spots_internal_hosts() {
    assert_eq!(
        proxy::content_type(Some("application/octet-stream"), "https://x/a.mp4?s=1"),
        "video/mp4"
    );
    assert_eq!(
        proxy::content_type(Some("image/png"), "https://x/seg.png"),
        "video/mp2t"
    );
    assert_eq!(
        proxy::content_type(Some("video/webm"), "https://x/a"),
        "video/webm"
    );
    for (address, internal) in [
        ("http://localhost:8080/", true),
        ("http://10.0.0.8/", true),
        ("http://169.254.169.254/latest", true),
        ("http://[::1]/", true),
        ("https://cdn.example.com/", false),
    ] {
        assert_eq!(
            proxy::is_internal(&Url::parse(address).unwrap()),
            internal,
            "{address}"
        );
    }
}

// Plays a public test stream through all three hops. Needs the internet:
// `cargo test -- --ignored plays_a_public_stream`.
#[tokio::test]
#[serial]
#[ignore = "fetches a public test stream"]
async fn plays_a_public_stream_through_the_proxy() {
    request::<App, _, _>(|request, ctx| async move {
        let source = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8";
        let wrapped = proxy::wrap(
            &ctx,
            vec![json!({ "url": source, "format": "hls" })],
            "http://host",
        )
        .unwrap();
        // The first line of a playlist that goes through `route`, as a path.
        let first_proxied = |body: &str, route: &str| {
            let marker = format!("/{route}?h_token=");
            body.lines()
                .filter(|line| !line.starts_with('#'))
                .find_map(|line| line.find(&marker).map(|at| line[at..].to_string()))
        };

        let master = request
            .get(&first_proxied(wrapped[0]["url"].as_str().unwrap(), "m3u8-proxy").unwrap())
            .await;
        assert_eq!(master.status_code(), 200);
        assert_eq!(
            master.header("content-type"),
            "application/vnd.apple.mpegurl"
        );
        let variant = first_proxied(&master.text(), "m3u8-proxy").expect("a variant playlist");

        let media = request.get(&variant).await;
        assert_eq!(media.status_code(), 200);
        let segment = first_proxied(&media.text(), "ts-proxy").expect("a segment");

        let bytes = request
            .get(&segment)
            .add_header("Range", "bytes=0-187")
            .await;
        assert_eq!(bytes.status_code(), 206);
        assert_eq!(bytes.header("content-type"), "video/mp2t");
        assert_eq!(bytes.as_bytes().len(), 188);
        // Every transport-stream packet starts with the sync byte.
        assert_eq!(bytes.as_bytes()[0], 0x47);
    })
    .await;
}
