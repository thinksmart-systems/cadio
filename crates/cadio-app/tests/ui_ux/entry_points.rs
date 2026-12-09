//! The theme is a command, and one command is one outcome however it is reached.

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::session::driver::Driver;

fn window(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn call(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    })
}

#[gpui_kit::test]
fn the_theme_switches_by_command_and_says_which_way_it_went(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let before = call(cx, &view, "observe.ui", json!({})).expect("the interface is observable");
    assert_eq!(before["theme"], json!("dark"), "{before}");

    // Through the bar's own control, which now runs the command instead of acting behind it.
    call(cx, &view, "system.press", json!({ "name": "appbar:theme" })).expect("the toggle runs");
    cx.update(|window, cx| window.render_frame(cx));
    let after = call(cx, &view, "observe.ui", json!({})).expect("the interface is observable");
    assert_eq!(
        after["theme"],
        json!("light"),
        "the press switched the presentation"
    );

    // And back, through the command a caller would send.
    call(cx, &view, "ui.toggle_theme", json!({})).expect("the command runs");
    cx.update(|window, cx| window.render_frame(cx));
    let again = call(cx, &view, "observe.ui", json!({})).expect("the interface is observable");
    assert_eq!(
        again["theme"],
        json!("dark"),
        "the command switched it back"
    );
}

/// One command, three entry points: the bar's tile, the palette's row, and a caller with a driver.
/// The same command must leave the same document however it was asked for.
#[gpui_kit::test]
fn one_command_leaves_one_document_from_the_bar_the_palette_and_a_caller(cx: &mut TestAppContext) {
    // The geometry, every field of it: what an entry point could possibly change. Identity, name and
    // placement are the document's own business — a second body is numbered and set beside the first —
    // and the last two assertions below are there to say exactly that.
    let geometry = |feature: &Value| -> Value {
        let mut feature = feature.clone();
        if let Some(object) = feature.as_object_mut() {
            for key in ["id", "name", "placement"] {
                object.remove(key);
            }
        }
        feature
    };

    // The bar.
    let (view, cx) = window(cx);
    call(
        cx,
        &view,
        "system.press",
        json!({ "name": "toolbar:doc.create_body" }),
    )
    .expect("the tile runs");
    let bar = call(cx, &view, "observe.document", json!({})).expect("a document");
    let bar = bar["features"].as_array().expect("features").clone();

    // The palette, on the same window and the same document.
    call(
        cx,
        &view,
        "ui.palette_run",
        json!({ "command": "doc.create_body" }),
    )
    .expect("the palette row runs");
    let palette = call(cx, &view, "observe.document", json!({})).expect("a document");
    let palette = palette["features"].as_array().expect("features").clone();

    // A caller with a driver of its own.
    let mut driver = Driver::new();
    let called: Value =
        serde_json::from_str(&driver.request(r#"{"id":"doc.create_body","params":{}}"#))
            .expect("a response");
    assert_eq!(called["ok"], json!(true), "{called}");
    let caller: Value =
        serde_json::from_str(&driver.request(r#"{"id":"observe.document","params":{}}"#))
            .expect("a response");
    let caller = caller["result"]["features"]
        .as_array()
        .expect("features")
        .clone();

    assert_eq!(bar.len(), 1, "{bar:?}");
    assert_eq!(palette.len(), 2, "{palette:?}");
    assert_eq!(caller.len(), 1, "{caller:?}");

    // The first body is one body whichever way it was asked for: every field but the id.
    let mut bar_first = bar[0].clone();
    let mut palette_first = palette[0].clone();
    let mut caller_first = caller[0].clone();
    for feature in [&mut bar_first, &mut palette_first, &mut caller_first] {
        feature.as_object_mut().expect("an object").remove("id");
    }
    assert_eq!(
        palette_first, bar_first,
        "the palette's body is the bar's, field for field"
    );
    assert_eq!(
        caller_first, bar_first,
        "the caller's body is the bar's, field for field"
    );

    // The second body is the same body too, and differs only where the document says so: its name is
    // the next number and its placement sets it beside the first, which is what adding a body does.
    assert_eq!(
        geometry(&palette[1]),
        geometry(&palette[0]),
        "the second body is the same body"
    );
    assert_eq!(
        palette[1]["name"],
        json!("Body f2"),
        "the document numbers it"
    );
    let placed = palette[1]["placement"]["x"].as_f64().expect("a placement");
    assert!(
        placed > 0.0,
        "the document sets it beside the first, not on it: {placed}"
    );
    assert_eq!(caller.len(), 1, "{caller:?}");
    let mut same = caller[0].clone();
    same["id"] = bar[0]["id"].clone();
    assert_eq!(same, bar[0], "the caller's body is the bar's");
}
