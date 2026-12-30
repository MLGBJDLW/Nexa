use super::*;
use image::Rgb;
use serde_json::json;

fn frame(c: [u8; 3], circle: bool) -> RgbImage {
    RgbImage::from_fn(560, 350, |x, y| {
        let (dx, dy) = (x.abs_diff(210), y.abs_diff(185));
        let inside = if circle {
            dx * dx + dy * dy <= 64 * 64
        } else {
            dx <= 64 && dy <= 64
        };
        Rgb(if y < 38 {
            [0, 0, 249]
        } else if inside {
            c
        } else {
            [225, 235, 240]
        })
    })
}

#[test]
fn independent_fill_requires_the_exact_shape_color_point_and_stable_scene() {
    let red = Target::parse("请在当前画面中单击红色方块一次。").unwrap();
    let old = frame([230, 20, 36], false);
    let new = frame([25, 181, 55], false);
    let region = locate(&old, 38, red).unwrap();
    let verify = |image: &RgbImage, x| changed_fill(&old, image, red, &region, 38, (x, 530));
    assert_eq!(verify(&new, 375), Some(Color::Green));
    assert_eq!(verify(&new, 960), None);
    assert_eq!(verify(&old, 375), None);
    let mut overlay = new.clone();
    for x in 351..531 {
        for y in 139..187 {
            overlay.put_pixel(x, y, Rgb([0; 3]));
        }
    }
    assert_eq!(verify(&overlay, 375), None);
    let mut cursor = old.clone();
    for x in 205..216 {
        for y in 180..191 {
            cursor.put_pixel(x, y, Rgb([25, 181, 55]));
        }
    }
    assert_eq!(verify(&cursor, 375), None);
    let mut two = old.clone();
    for x in 380..472 {
        for y in 98..190 {
            two.put_pixel(x, y, Rgb([230, 20, 36]));
        }
    }
    assert!(locate(&two, 38, red).is_none());
    let circle = frame([232, 36, 30], true);
    assert!(locate(&circle, 38, red).is_none());
    assert!(locate(
        &circle,
        38,
        Target::parse("Click the red circle once.").unwrap()
    )
    .is_some());
    assert!(locate(
        &old,
        38,
        Target::parse("Click the blue square once.").unwrap()
    )
    .is_none());
    for words in [
        "Click the square and confirm payment",
        "点击上面那个",
        "Click the blue icon once",
        "不要点击红色方块",
        "点击蓝色方块，再点右侧按钮",
    ] {
        assert!(Target::parse(words).is_none(), "{words}");
    }
}

#[test]
fn grid_checks_use_the_full_labeled_image_and_reject_cross_frame_points() {
    let target = Target::parse("Click the red square once.").unwrap();
    let image = frame([235, 22, 30], false);
    let region = locate(&image, 38, target).unwrap();
    let proof = Check {
        target,
        revision: 1,
        frame: 7,
        band: 38,
        prepared: None,
        before: Some(Before { image, region }),
    };
    assert!(!proof.conflicts(&json!({"frame":7,"x":375,"y":530})));
    assert!(proof.conflicts(&json!({"frame":8,"x":375,"y":530})));
    assert!(proof.conflicts(&json!({"frame":7,"x":210,"y":185})));
    assert!(proof.conflicts(&json!({"frame":7,"x":780,"y":530})));
}

#[test]
fn partial_delivery_unrelated_frame_or_receiver_never_verifies_a_click() {
    let args = json!({"action":"click","frame":7,"x":321,"y":560});
    let data = json!({"sourceFrame":7,"baselineFrame":7,"frame":8,"sameView":true,"sameReceiver":true,
        "inputEpochMatched":true,"foregroundChanged":false,"targetRegionChanged":true,"screenChanged":true,
        "status":"input_delivered","evidence":{"delivery":"delivered","uncertain":false,"effectObserved":true},
        "pointerDispatch":{"action":"click","button":"left","buttonDown":1,"buttonUp":1,"incompleteBatch":false,"requestedDelivered":true}});
    assert!(eligible(&data, &args, 7));
    assert!(!eligible(&data, &args, 6));
    for path in [
        "/pointerDispatch/button",
        "/pointerDispatch/buttonDown",
        "/pointerDispatch/buttonUp",
        "/pointerDispatch/incompleteBatch",
        "/pointerDispatch/requestedDelivered",
        "/inputEpochMatched",
        "/sameReceiver",
        "/sameView",
        "/evidence/uncertain",
        "/evidence/effectObserved",
        "/evidence/delivery",
        "/screenChanged",
        "/targetRegionChanged",
        "/foregroundChanged",
        "/baselineFrame",
        "/frame",
        "/sourceFrame",
    ] {
        let mut incomplete = data.clone();
        *incomplete.pointer_mut(path).unwrap() = Value::Null;
        assert!(!eligible(&incomplete, &args, 7), "{path}");
    }
}
