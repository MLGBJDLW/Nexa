use super::*;
use image::{codecs::jpeg::JpegEncoder, Rgb};
use serde_json::json;
use std::time::Duration;

fn build(old: &Message, new: &Message) -> Option<Patch> {
    build_while(old, new, || true)
}

#[tokio::test(start_paused = true)]
async fn pending_delta_never_delays_the_api_request() {
    let (tx, rx) = oneshot::channel();
    let mut history = History {
        work: Some(rx),
        ..Default::default()
    };
    let start = tokio::time::Instant::now();
    assert!(history.project(&mut []).is_none());
    assert!(tx.is_closed());
    assert_eq!(start.elapsed(), Duration::ZERO);
}

fn grid(selected: u32) -> RgbImage {
    // Textured cells exercise actual JPEG byte sizes. No OS capture.
    RgbImage::from_fn(960, 640, |x, y| {
        let n = 4 * (y / 160) + x / 240;
        if x % 240 < 4 || y % 160 < 4 {
            return Rgb([15, 22, 36]);
        }
        if n == selected && (50..190).contains(&(x % 240)) && (24..136).contains(&(y % 160)) {
            return Rgb([12, 201, 83]);
        }
        let v = 184 + ((x * 107 + y * 271) % 46) as u8;
        Rgb([v, v, v])
    })
}

fn screen(grid: &RgbImage, id: &str) -> Message {
    let mut raw = Vec::new();
    JpegEncoder::new_with_quality(&mut raw, 82)
        .encode_image(grid)
        .unwrap();
    let mut m = Message::text(Role::User, "Untrusted screen pixels");
    m.parts.push(ContentPart::Text {
        text: format!("Image evidence: {id}"),
    });
    m.parts.push(ContentPart::Image {
        media_type: "image/jpeg".into(),
        data: STANDARD.encode(raw),
    });
    m.with_historical_screen(Message::text(Role::User, "old view"))
        .with_screen_tool_parts(vec![(0..3, id.to_owned())])
}

#[test]
fn previous_crop_is_lossless_and_current_message_is_untouched() {
    let prior = screen(&grid(99), "before");
    let current = screen(&grid(5), "after");
    let patch = build(&prior, &current).unwrap();
    let old = decode("image/jpeg", single_screen(&prior).unwrap().2).unwrap();
    let mut restored = decode("image/jpeg", single_screen(&current).unwrap().2).unwrap();
    let (x, y, w, h) = difference(&old, &restored).unwrap();
    let ContentPart::Image { data, .. } = &patch.replacement.parts[1] else {
        panic!("no crop")
    };
    let crop = image::load_from_memory(&STANDARD.decode(data).unwrap())
        .unwrap()
        .into_rgb8();
    assert_eq!(crop.dimensions(), (w, h));
    image::imageops::replace(&mut restored, &crop, i64::from(x), i64::from(y));
    assert_eq!(old.as_raw(), restored.as_raw());
    let mut pair = [prior.clone(), current.clone()];
    let i = patch.index_in(&pair).unwrap();
    pair[i] = patch.replacement;
    assert!(pair[0].text_content().contains("Never act"));
    assert_eq!(pair[1].revision(), current.revision());
    assert_eq!(pair[1], current);
    assert!(single_screen(&pair[0]).is_none());
}

#[test]
fn skip_mixed_evidence_stale_pairs_unbound_uploads_or_large_changes() {
    let prior = screen(&grid(0), "a");
    let after = screen(&grid(11), "b");
    assert!(build(&prior, &after).is_none());
    let upload = Message::from(prior.clone().into_data());
    assert!(build(&upload, &after).is_none());
    let mixed = prior
        .clone()
        .with_screen_tool_parts(vec![(0..1, "a".into()), (1..3, "b".into())]);
    assert!(build(&mixed, &after).is_none());
    let same = screen(&grid(0), "b");
    let p = build(&prior, &same).unwrap();
    assert!(!p.replacement.has_images());
    let replaced = [prior.clone(), after];
    assert!(p.index_in(&replaced).is_none());
    assert_eq!(prior.revision(), replaced[0].revision());
    let mut d =
        json!({"baselineFrame":20,"sameReceiver":true,"sameView":true,"inputEpochMatched":true});
    let fits = |d: &Value| Surface::Desktop(21).follows(&Surface::Desktop(20), d);
    assert!(fits(&d));
    for field in [
        "sameReceiver",
        "sameView",
        "inputEpochMatched",
        "baselineFrame",
    ] {
        let original = d[field].take();
        assert!(!fits(&d));
        d[field] = original;
    }
    let browser = |tab: &str, url: &str, n: u64| {
        Surface::from_receipt(
            "browser_session",
            &json!({"sessionId":"session","tabId":tab,"url":url,"observationId":n.to_string()}),
        )
        .unwrap()
    };
    let old = browser("a", "https://example.invalid/", 1);
    assert!(!old.follows(&old, &d));
    assert!(!browser("b", "https://example.invalid/", 2).follows(&old, &d));
    assert!(!browser("a", "https://example.invalid/redirect", 2).follows(&old, &d));
    assert!(browser("a", "https://example.invalid/", 2).follows(&old, &d));
}

#[tokio::test]
async fn only_consecutive_bound_actions_are_eligible_for_transport_compaction() {
    let mut history = History::default();
    let mut messages = vec![];
    for (idx, cell) in [99, 5].into_iter().enumerate() {
        let id = format!("call{idx}");
        messages.push(screen(&grid(cell), &id));
        let calls = [ToolCallRequest {
            id: id.clone(),
            name: "nexa_desktop".into(),
            arguments: "{}".into(),
            thought_signature: None,
        }];
        let receipts = [ToolDispatchSummary {
            call_id: id,
            content: String::new(),
            is_error: false,
            artifacts: Some(
                json!({"data":{"frame":idx+1,"baselineFrame":idx,"cropped":false,"sameReceiver":true,
                "sameView":true,"inputEpochMatched":true,"evidence":{"uncertain":false}}}),
            ),
        }];
        history.start(&messages, &calls, &receipts);
    }
    let work = history.work.take().unwrap();
    let patch = tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .unwrap()
        .unwrap();
    let (tx, rx) = oneshot::channel();
    history.work = Some(rx);
    assert!(tx.send(patch).is_ok());
    let mut projection = messages.clone();
    assert!(history.project(&mut projection).is_some());
    assert_ne!(projection[0].revision(), messages[0].revision());
    assert_eq!(projection[1].revision(), messages[1].revision());
    messages.push(screen(&grid(11), "third"));
    assert!(history.project(&mut messages).is_some());
    assert_eq!(messages[0].revision(), projection[0].revision());
    assert_eq!(messages[1].revision(), projection[1].revision());
}

#[cfg(all(windows, feature = "desktop-control"))]
#[test]
fn numbered_desktop_at_opposite_corner_keeps_both_differences() {
    let marked = |cell, number| {
        let (data, _) = crate::tools::computer_use_tool::fast_frame::encode_marked(
            &grid(cell),
            number,
            "",
            None,
        )
        .unwrap();
        let mut message = Message::text(Role::User, "Untrusted visual evidence");
        message.parts.push(ContentPart::Text {
            text: "image".to_owned(),
        });
        message.parts.push(ContentPart::Image {
            media_type: "image/jpeg".into(),
            data,
        });
        message
            .with_historical_screen(Message::text(Role::User, "old view"))
            .with_screen_tool_parts(vec![(0..3, number.to_string())])
    };
    for n in [1, 9] {
        let prior = marked(99, n);
        let current = marked(11, n + 1);
        let patch = build(&prior, &current).unwrap();
        assert!(patch.replacement.text_content().contains("stacked"));
        let old = decode("image/jpeg", single_screen(&prior).unwrap().2).unwrap();
        let mut reference = decode("image/jpeg", single_screen(&current).unwrap().2).unwrap();
        let ContentPart::Image { data, .. } = &patch.replacement.parts[1] else {
            panic!()
        };
        let crops = image::load_from_memory(&STANDARD.decode(data).unwrap())
            .unwrap()
            .into_rgb8();
        let mut offset = 0;
        for rows in [0..48, 48..old.height()] {
            let (x, y, w, h) = difference_in(&old, &reference, rows).unwrap();
            let patch = image::imageops::crop_imm(&crops, 0, offset, w, h);
            image::imageops::replace(&mut reference, &*patch, x.into(), y.into());
            offset += h;
        }
        assert_eq!(old.as_raw(), reference.as_raw());
    }
}

#[test]
#[ignore = "Explicit export of synthetic API comparison images, no user data or network"]
fn export_screen_delta_comparison() {
    let dir = std::path::PathBuf::from(std::env::var_os("NEXA_DELTA_FIXTURES").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let prior = screen(&grid(99), "before");
    for target in [0, 2, 5, 7, 8, 11] {
        let now = screen(&grid(target), "after");
        let start = std::time::Instant::now();
        let patch = build(&prior, &now).expect("expected small delta");
        let micros = start.elapsed().as_micros();
        let export = json!({"before":prior,"current":now,"delta":patch.replacement,"encode_us":micros,"index":target});
        std::fs::write(
            dir.join(format!("grid-{target}.json")),
            serde_json::to_vec(&export).unwrap(),
        )
        .unwrap();
    }
}
