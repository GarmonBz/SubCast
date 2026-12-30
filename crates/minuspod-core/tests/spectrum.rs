//! The tones around an ad in an episode that is streamed: only that part is fetched.

use minuspod_core::{Client, EpisodeKey, spectrum_near};
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{method, path},
};

/// Four seconds of silence, but for a tone from 2 to 2.5.
const TONE: &[u8] = include_bytes!("../testdata/tone.mp3");

/// Sends the parts that are asked for, as MinusPod does.
fn part(req: &Request) -> ResponseTemplate {
    let range = req.headers.get("range").unwrap().to_str().unwrap();
    let (from, to) = range
        .strip_prefix("bytes=")
        .unwrap()
        .split_once('-')
        .unwrap();
    let from: usize = from.parse().unwrap();
    let to = (to.parse::<usize>().unwrap() + 1).min(TONE.len());
    let range = format!("bytes {from}-{}/{}", to - 1, TONE.len());
    ResponseTemplate::new(206)
        .insert_header("content-range", range.as_str())
        .set_body_bytes(&TONE[from..to])
}

async fn near(answer: impl wiremock::Respond + 'static) -> (Option<Vec<u8>>, usize) {
    let mock = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/feeds/a/episodes/1/processed.mp3"))
        .respond_with(answer)
        .mount(&mock)
        .await;
    let client = Client::new(&mock.uri(), None).unwrap();
    let key = EpisodeKey {
        slug: "a".into(),
        episode_id: "1".into(),
    };
    let found = spectrum_near(&client, &key, None, 4.0, (1.5, 3.0)).await;
    let asked = mock.received_requests().await.unwrap().len();
    (found.unwrap().map(|s| s.pixels()), asked)
}

#[tokio::test]
async fn the_tone_of_a_streamed_episode_is_at_the_right_time() {
    let (pixels, asked) = near(part).await;
    let (pixels, width) = (pixels.unwrap(), 2000);
    assert_eq!(asked, 2);
    let bright = |time: f64| {
        let x = ((time - 1.5) / 1.5 * 2000.0) as usize;
        let rows = pixels.chunks(width * 4);
        rows.map(|row| row[x * 4]).max().unwrap() > 200
    };
    let seen = [1.7, 2.25, 2.8].map(bright);
    assert_eq!(seen, [false, true, false]);
}

#[tokio::test]
async fn a_server_that_sends_no_parts_is_not_asked_for_the_whole_episode_again() {
    let (pixels, asked) = near(ResponseTemplate::new(200).set_body_bytes(TONE)).await;
    assert!(pixels.is_none());
    assert_eq!(asked, 1);
}
