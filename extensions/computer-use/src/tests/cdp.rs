use std::sync::{Arc, Mutex};

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use pi_ext_sdk::CancellationToken;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

use crate::act::UiAction;
use crate::outline::Outline;
use crate::runtime::Runtime;
use crate::state::{Capture, Observation, Target};
use crate::{page, page_act};

const JPEG: [u8; 22] = [
    0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 17, 8, 0, 200, 1, 44, 3, 0, 0, 0, 0,
];

fn reply(request: &Value) -> Value {
    let expression = request["params"]["expression"].as_str().unwrap_or_default();
    match request["method"].as_str().unwrap_or_default() {
        "Runtime.evaluate" if expression.contains("MAX_NODES") => json!({ "result": { "value": {
            "title": "Shop", "url": "https://a.test/", "viewport": { "w": 800, "h": 600 },
            "root": { "role": "web_area", "label": "Shop", "path": [], "children": [
                { "role": "button", "label": "Buy", "canPress": true, "path": [0],
                  "frame": { "x": 10, "y": 10, "w": 50, "h": 20 }, "children": [] },
                { "role": "text_field", "label": "Search", "canSetValue": true, "path": [1], "children": [] }
            ] }
        } } }),
        "Runtime.evaluate" if expression.contains("getBoundingClientRect") => {
            json!({ "result": { "value": [35.0, 20.0] } })
        }
        "Runtime.evaluate" if expression.contains("const candidates = ") => {
            let (_, candidates) = expression.split_once("const candidates = ").unwrap();
            let (candidates, _) = candidates.split_once(';').unwrap();
            let points: Value = serde_json::from_str(candidates).unwrap();
            json!({ "result": { "value": points[0] } })
        }
        "Runtime.evaluate" => json!({ "result": { "value": true } }),
        "Page.captureScreenshot" => {
            json!({ "data": base64::engine::general_purpose::STANDARD.encode(JPEG) })
        }
        _ => json!({}),
    }
}

/// Serves one page socket, records each request, and answers by method.
async fn mock_page(log: Arc<Mutex<Vec<Value>>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let request: Value = serde_json::from_str(text.as_str()).unwrap();
                    log.lock().unwrap().push(request.clone());
                    socket
                        .send(Message::Text(
                            json!({ "method": "Page.frameNavigated", "params": {} })
                                .to_string()
                                .into(),
                        ))
                        .await
                        .unwrap();
                    let answer = json!({ "id": request["id"], "result": reply(&request) });
                    socket
                        .send(Message::Text(answer.to_string().into()))
                        .await
                        .unwrap();
                }
            });
        }
    });
    port
}

#[tokio::test]
async fn page_look_and_act_over_cdp() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let port = mock_page(log.clone()).await;
    let cancel = CancellationToken::new();
    let target = Target {
        app: "Chrome (managed)".into(),
        page_id: Some("P1".into()),
        cdp_port: Some(port),
        ..Target::default()
    };
    let (looked, root, image) = page::look(&target, "fused", &cancel).await.unwrap();
    assert_eq!(
        (looked.window_title.as_str(), looked.frame_points.w),
        ("Shop", 800.0)
    );
    assert_eq!(root.find("@e2").unwrap().label.as_deref(), Some("Buy"));
    let image = image.unwrap();
    assert_eq!((image.width, image.height), (300, 200));

    let observation = Observation {
        target: looked,
        capture: Capture {
            state_id: "b1".into(),
            width: 300,
            height: 200,
            ..Capture::default()
        },
        outline: Outline {
            look_id: "l".into(),
            root,
        },
    };
    let actions: Vec<UiAction> = serde_json::from_value(json!([
        { "action": "press", "ref": "@e2" },
        { "action": "typeText", "text": "hi中👋\n" },
        { "action": "keypress", "keys": ["cmd+a"] },
        { "action": "click", "x": 180, "y": 100, "jitterPx": 0 }
    ]))
    .unwrap();
    let rt = Runtime::default();
    let outcomes = page_act::act(&rt, &observation, &actions, &cancel)
        .await
        .unwrap();
    assert!(
        outcomes.iter().all(|o| o["outcome"] == "worked"),
        "{outcomes:?}"
    );

    let exact_len = log.lock().unwrap().len();
    let click_ref = serde_json::from_value(json!({ "action": "click", "ref": "@e2" })).unwrap();
    let moved = page_act::act(&rt, &observation, &[click_ref], &cancel)
        .await
        .unwrap();
    assert_eq!(moved[0]["outcome"], "worked", "{moved:?}");

    let direct_start = log.lock().unwrap().len();
    let direct_click = serde_json::from_value(json!({
        "action": "click", "x": 120, "y": 100, "moveMouse": false, "jitterPx": 20
    }))
    .unwrap();
    let direct = page_act::act(&rt, &observation, &[direct_click], &cancel)
        .await
        .unwrap();
    assert_eq!(direct[0]["outcome"], "worked", "{direct:?}");

    let replacement_start = log.lock().unwrap().len();
    let replacements = serde_json::from_value::<Vec<UiAction>>(json!([
        { "action": "setText", "ref": "@e3", "text": "中😀" },
        { "action": "setText", "ref": "@e3", "text": "" }
    ]))
    .unwrap();
    let outcomes = page_act::act(&rt, &observation, &replacements, &cancel)
        .await
        .unwrap();
    assert!(
        outcomes
            .iter()
            .all(|outcome| outcome["outcome"] == "worked")
    );

    let log = log.lock().unwrap();
    let replacement = &log[replacement_start..];
    let first_move = replacement
        .iter()
        .find(|call| call["params"]["type"] == "mouseMoved")
        .unwrap();
    assert!(first_move["params"]["x"].as_f64().unwrap() > 300.0);
    let input_order: Vec<_> = replacement
        .iter()
        .filter_map(|call| {
            let params = &call["params"];
            match (params["type"].as_str(), params["text"].as_str()) {
                (Some("mouseReleased"), _) => Some("click"),
                (Some("rawKeyDown"), _) if params["key"] == "Backspace" => Some("clear"),
                (_, Some(text)) => Some(text),
                _ => None,
            }
        })
        .collect();
    assert_eq!(input_order, ["click", "中", "😀", "click", "clear"]);
    assert_eq!(
        rt.page_pointers().get(&(port, "P1".into())),
        Some(&(35.0, 20.0))
    );

    let methods: Vec<&str> = log.iter().map(|r| r["method"].as_str().unwrap()).collect();
    assert_eq!(
        &methods[..2],
        ["Runtime.evaluate", "Page.captureScreenshot"]
    );
    assert_eq!(log[2]["params"]["expression"], "window.__piCu.press(0)");
    assert_eq!(log[3]["params"]["key"], "h");
    assert_eq!(log[4]["params"]["type"], "keyUp");
    assert_eq!(log[5]["params"]["key"], "i");
    assert_eq!(log[6]["params"]["type"], "keyUp");
    for (index, text) in ["中", "👋", "\n"].into_iter().enumerate() {
        assert_eq!(log[7 + index]["method"], "Input.insertText");
        assert_eq!(log[7 + index]["params"], json!({ "text": text }));
    }
    assert_eq!(
        (
            log[10]["params"]["key"].as_str(),
            log[10]["params"]["modifiers"].as_u64()
        ),
        (Some("a"), Some(4))
    );
    assert_eq!(log[10]["params"]["text"], Value::Null);
    let press = log
        .iter()
        .find(|r| r["params"]["type"] == "mousePressed")
        .unwrap();
    assert_eq!(
        (press["params"]["x"].as_f64(), press["params"]["y"].as_f64()),
        (Some(480.0), Some(300.0))
    );
    let moved: Vec<_> = log[exact_len..direct_start]
        .iter()
        .filter(|call| call["method"] == "Input.dispatchMouseEvent")
        .map(|call| &call["params"])
        .collect();
    assert!(moved.len() > 5);
    assert!(moved[0]["x"].as_f64().unwrap() > 465.0);
    let hit = moved[moved.len() - 2];
    let offset = (hit["x"].as_f64().unwrap() - 35.0).hypot(hit["y"].as_f64().unwrap() - 20.0);
    assert!((1.49..=3.001).contains(&offset));
    assert_eq!(moved.last().unwrap()["buttons"], 0);
    let direct = &log[direct_start..replacement_start];
    assert_eq!(direct.len(), 3);
    for (event, kind) in direct
        .iter()
        .zip(["mouseMoved", "mousePressed", "mouseReleased"])
    {
        assert_eq!(event["method"], "Input.dispatchMouseEvent");
        assert_eq!(event["params"]["type"], kind);
        assert_eq!(event["params"]["x"].as_f64(), Some(320.0));
        assert_eq!(event["params"]["y"].as_f64(), Some(300.0));
    }
}

#[tokio::test]
async fn stale_browser_ref_fails_before_cdp() {
    let cancel = CancellationToken::new();
    let observation = Observation {
        target: Target {
            page_id: Some("P1".into()),
            cdp_port: Some(1),
            ..Target::default()
        },
        capture: Capture::default(),
        outline: Outline::default(),
    };
    let actions: Vec<UiAction> =
        serde_json::from_value(json!([{ "action": "press", "ref": "@e1" }])).unwrap();
    let error = page_act::act(&Runtime::default(), &observation, &actions, &cancel)
        .await
        .unwrap_err();
    assert!(
        error.message().starts_with("Outline ref '@e1' is stale"),
        "{}",
        error.message()
    );
}

#[tokio::test]
async fn navigation_reports_a_load_timeout() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let port = mock_page(log.clone()).await;
    let target = Target {
        page_id: Some("P1".into()),
        cdp_port: Some(port),
        ..Target::default()
    };
    let error = page::navigate_with_timeout(
        &target,
        "https://example.test/",
        &CancellationToken::new(),
        std::time::Duration::from_millis(30),
    )
    .await
    .unwrap_err();
    assert!(error.message().contains("did not finish loading"));
    let log = log.lock().unwrap();
    assert_eq!(log[0]["method"], "Page.navigate");
    assert_eq!(log[1]["params"]["expression"], "document.readyState");
}
