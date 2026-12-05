use pi_ext_sdk::ToolSpec;
use serde_json::json;

use crate::pointer::{DEFAULT_JITTER_PX, MAX_JITTER_PX};
use crate::snapshot::include_snapshot;
use crate::specs::{b, n, point_props, s, schema, tool, with_target};

pub fn input_specs() -> Vec<ToolSpec> {
    let mut click = vec![
        (
            "uid",
            s("Preferred click target. Use an element uid from chrome_snapshot or chrome_find."),
        ),
        (
            "selector",
            s("Click the first element matching this CSS selector."),
        ),
        (
            "x",
            n(
                "Approximate target center in CSS pixels from the left edge of the viewport. Pass with y.",
            ),
        ),
        (
            "y",
            n(
                "Approximate target center in CSS pixels from the top edge of the viewport. Pass with x.",
            ),
        ),
        (
            "moveMouse",
            json!({ "type": "boolean", "default": true,
                "description": "Move smoothly from the tab's last pointer position. Set false for an immediate click at the given coordinates or element center."
            }),
        ),
        (
            "jitterPx",
            json!({ "type": "number", "default": DEFAULT_JITTER_PX, "minimum": 0, "maximum": MAX_JITTER_PX,
                "description": "Maximum landing offset in CSS pixels when moveMouse is true. The tool chooses a nearby point that hits the same target, or uses the center. Set 0 for exact placement with a smooth approach."
            }),
        ),
        (
            "domFallback",
            json!({ "type": "boolean", "default": true,
                "description": "If mouse input fails, use a DOM click for uid or selector targets. Set false to require mouse input."
            }),
        ),
    ];
    click.extend(include_snapshot());
    let mut typing = vec![
        ("text", json!({ "type": "string" })),
        ("uid", json!({ "type": "string" })),
        ("selector", json!({ "type": "string" })),
        ("replace", json!({ "type": "boolean" })),
        (
            "perCharacter",
            json!({ "type": "boolean", "default": true, "description": "Send text one character at a time. Set false to insert the whole string at once." }),
        ),
        ("pressEnter", json!({ "type": "boolean" })),
    ];
    typing.extend(include_snapshot());
    let mut fill = vec![
        ("text", json!({ "type": "string" })),
        ("uid", json!({ "type": "string" })),
        ("selector", json!({ "type": "string" })),
        (
            "perCharacter",
            json!({ "type": "boolean", "default": true, "description": "Send text one character at a time. Set false to insert the whole string at once." }),
        ),
        ("submit", b("Press Enter after.")),
    ];
    fill.extend(include_snapshot());
    let mut key = vec![
        ("key", s("Enter, ArrowDown, a character, etc.")),
        (
            "modifiers",
            json!({ "type": "object", "properties": {
            "shiftKey": { "type": "boolean" }, "ctrlKey": { "type": "boolean" },
            "altKey": { "type": "boolean" }, "metaKey": { "type": "boolean" } } }),
        ),
    ];
    key.extend(include_snapshot());
    let mut scroll = point_props();
    scroll.extend([
        ("deltaY", n("Pixels; positive is down")),
        ("deltaX", n("Pixels; positive is right")),
        ("steps", json!({ "type": "number" })),
    ]);
    vec![
        tool(
            "chrome_click",
            "Chrome Click",
            "Click an element or viewport point. Prefer uid or selector when available. For coordinates, pass both x and y near the target center and let the tool choose the offset. Smooth pointer movement is enabled by default.",
            "Click Chrome elements by uid, selector, or viewport point.",
            schema(with_target(click), &[]),
        ),
        tool(
            "chrome_type",
            "Chrome Type",
            "Type text with key input at the end of the field. replace=true replaces the contents.",
            "Type text into Chrome.",
            schema(with_target(typing), &["text"]),
        ),
        tool(
            "chrome_fill",
            "Chrome Fill",
            "Replace the value of a text field or contenteditable element.",
            "Fill a Chrome form field.",
            schema(with_target(fill), &["text"]),
        ),
        tool(
            "chrome_key",
            "Chrome Key",
            "Press one key.",
            "Press keys in Chrome.",
            schema(with_target(key), &["key"]),
        ),
        tool(
            "chrome_hover",
            "Chrome Hover",
            "Move the mouse over a uid, selector, or point.",
            "Hover a Chrome element.",
            schema(with_target(point_props()), &[]),
        ),
        tool(
            "chrome_scroll",
            "Chrome Scroll",
            "Scroll the page, or the element at a uid or selector, with wheel events.",
            "Scroll a Chrome page.",
            schema(with_target(scroll), &[]),
        ),
        tool(
            "chrome_upload_file",
            "Chrome Upload File",
            "Attach local files to an <input type=file>.",
            "Attach files to a Chrome file input.",
            schema(
                with_target(vec![
                    ("uid", json!({ "type": "string" })),
                    ("selector", json!({ "type": "string" })),
                    (
                        "paths",
                        json!({ "type": "array", "items": { "type": "string" }, "description": "Relative to the project folder" }),
                    ),
                ]),
                &["paths"],
            ),
        ),
    ]
}
