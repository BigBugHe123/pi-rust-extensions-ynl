use std::time::Duration;

use pi_ext_sdk::{CancellationToken, Error, Result};
use pi_pointer_motion::{Position, input_gap, landing_candidates, trajectory};
use serde_json::{Value, json};

use crate::act::{UiAction, stale_ref};
use crate::cdp::Page;
use crate::outline::Rect;
use crate::page::open;
use crate::platform::{expand_keys, image_to_screen};
use crate::runtime::{Runtime, input_pause};
use crate::state::Observation;

pub struct KeyEvent {
    pub key: String,
    pub code: String,
    pub vk: u32,
    pub text: Option<String>,
}

pub fn key_event(name: &str) -> Option<KeyEvent> {
    let named = |key: &str, code: &str, vk: u32| KeyEvent {
        key: key.into(),
        code: code.into(),
        vk,
        text: None,
    };
    Some(match name {
        "enter" | "return" => KeyEvent {
            text: Some("\r".into()),
            ..named("Enter", "Enter", 13)
        },
        "tab" => named("Tab", "Tab", 9),
        "escape" | "esc" => named("Escape", "Escape", 27),
        "backspace" => named("Backspace", "Backspace", 8),
        "delete" | "forwarddelete" => named("Delete", "Delete", 46),
        "space" => KeyEvent {
            text: Some(" ".into()),
            ..named(" ", "Space", 32)
        },
        "up" | "arrowup" => named("ArrowUp", "ArrowUp", 38),
        "down" | "arrowdown" => named("ArrowDown", "ArrowDown", 40),
        "left" | "arrowleft" => named("ArrowLeft", "ArrowLeft", 37),
        "right" | "arrowright" => named("ArrowRight", "ArrowRight", 39),
        "home" => named("Home", "Home", 36),
        "end" => named("End", "End", 35),
        "pageup" => named("PageUp", "PageUp", 33),
        "pagedown" => named("PageDown", "PageDown", 34),
        other if other.len() == 1 => {
            let ch = other.chars().next()?;
            let upper = ch.to_ascii_uppercase();
            let code = if ch.is_ascii_digit() {
                format!("Digit{ch}")
            } else if ch.is_ascii_alphabetic() {
                format!("Key{upper}")
            } else {
                String::new()
            };
            KeyEvent {
                key: other.into(),
                code,
                vk: u32::from(upper),
                text: Some(other.into()),
            }
        }
        other
            if other.starts_with('f')
                && other[1..]
                    .parse::<u32>()
                    .is_ok_and(|n| (1..=12).contains(&n)) =>
        {
            let n: u32 = other[1..].parse().ok()?;
            named(&other.to_uppercase(), &other.to_uppercase(), 111 + n)
        }
        _ => return None,
    })
}

/// CDP modifier bits: Alt 1, Ctrl 2, Meta 4, Shift 8.
pub fn modifier_bit(name: &str) -> Option<u32> {
    match name {
        "alt" | "option" | "opt" => Some(1),
        "ctrl" | "control" => Some(2),
        "cmd" | "command" | "meta" | "super" => Some(4),
        "shift" => Some(8),
        _ => None,
    }
}

async fn keys(page: &mut Page, raw: &[String], cancel: &CancellationToken) -> Result<()> {
    let keys = expand_keys(raw);
    let bits: Vec<u32> = keys
        .iter()
        .take(keys.len().saturating_sub(1))
        .filter_map(|k| modifier_bit(k))
        .collect();
    let chord = keys.len() >= 2 && bits.len() == keys.len() - 1;
    let (modifiers, list) = if chord {
        (bits.iter().sum(), &keys[keys.len() - 1..])
    } else {
        (0, &keys[..])
    };
    for (index, name) in list.iter().enumerate() {
        if index > 0 {
            input_pause(cancel, input_gap()).await?;
        }
        let event = key_event(name).ok_or_else(|| Error::msg(format!("Unknown key '{name}'")))?;
        dispatch_key(page, event, modifiers).await?;
    }
    Ok(())
}

async fn dispatch_key(page: &mut Page, event: KeyEvent, modifiers: u32) -> Result<()> {
    let text = if modifiers & 7 == 0 { event.text } else { None };
    let down = json!({ "type": if text.is_some() { "keyDown" } else { "rawKeyDown" }, "key": event.key, "code": event.code,
        "windowsVirtualKeyCode": event.vk, "modifiers": modifiers, "text": text });
    page.call("Input.dispatchKeyEvent", down).await?;
    let up = json!({ "type": "keyUp", "key": event.key, "code": event.code,
        "windowsVirtualKeyCode": event.vk, "modifiers": modifiers });
    page.call("Input.dispatchKeyEvent", up).await?;
    Ok(())
}

async fn type_text(page: &mut Page, text: &str, cancel: &CancellationToken) -> Result<()> {
    for (index, ch) in text.chars().enumerate() {
        if index > 0 {
            input_pause(cancel, input_gap()).await?;
        }
        let value = ch.to_string();
        if let Some(event) = match ch {
            ' ' => key_event("space"),
            ch if ch.is_ascii_graphic() => key_event(&value),
            _ => None,
        } {
            dispatch_key(page, event, 0).await?;
        } else {
            page.call("Input.insertText", json!({ "text": value }))
                .await?;
        }
    }
    Ok(())
}

async fn mouse(
    page: &mut Page,
    kind: &str,
    (x, y): (f64, f64),
    button: &str,
    count: u32,
) -> Result<()> {
    let buttons = match (kind, button) {
        ("mouseReleased", _) | (_, "none") => 0,
        (_, "right") => 2,
        (_, "middle") => 4,
        _ => 1,
    };
    let params = json!({ "type": kind, "x": x, "y": y, "button": button, "clickCount": count, "buttons": buttons });
    page.call("Input.dispatchMouseEvent", params)
        .await
        .map(|_| ())
}

async fn mouse_down(page: &mut Page, at: Position, button: &str, count: u32) -> Result<()> {
    let result = mouse(page, "mousePressed", at, button, count).await;
    if result.is_err() {
        // The press may have reached Chrome before the call failed or was cancelled.
        let _ = tokio::time::timeout(
            Duration::from_millis(500),
            mouse(page, "mouseReleased", at, button, count),
        )
        .await;
    }
    result
}

struct Pointer<'a> {
    last: Option<Position>,
    rt: &'a Runtime,
    key: Option<(u16, String)>,
    viewport: Rect,
    cancel: &'a CancellationToken,
}

impl Pointer<'_> {
    async fn move_to(&mut self, page: &mut Page, at: Position, button: &str) -> Result<()> {
        mouse(page, "mouseMoved", at, button, 0).await?;
        self.last = Some(at);
        if let Some(key) = &self.key {
            self.rt.page_pointers().insert(key.clone(), at);
        }
        Ok(())
    }

    async fn glide_to(&mut self, page: &mut Page, end: Position, correction: f64) -> Result<()> {
        let frame = self.viewport;
        if frame.w < 1.0 || frame.h < 1.0 {
            return self.move_to(page, end, "none").await;
        }
        let clip = |(x, y): Position| (x.clamp(0.0, frame.w - 1.0), y.clamp(0.0, frame.h - 1.0));
        let start = clip(self.last.unwrap_or_else(|| frame.center()));
        for sample in trajectory(start, end, correction) {
            tokio::select! {
                biased;
                () = self.cancel.cancelled() => return Err(Error::msg("Operation aborted.")),
                () = tokio::time::sleep(Duration::from_millis(u64::from(sample.delay_ms))) => {}
            }
            let at = if sample.point == end {
                end
            } else {
                clip(sample.point)
            };
            self.move_to(page, at, "none").await?;
        }
        Ok(())
    }
}

fn element_index(base: &Observation, reference: &str) -> Result<usize> {
    let node = base
        .outline
        .root
        .find(reference.trim())
        .ok_or_else(|| Error::msg(stale_ref(reference)))?;
    node.path.first().copied().ok_or_else(|| {
        Error::msg(format!(
            "Outline ref '{reference}' is the page root; choose an element ref."
        ))
    })
}

async fn center(page: &mut Page, index: usize) -> Result<(f64, f64)> {
    let expression = format!(
        "(() => {{ const el = window.__piCuNodes && window.__piCuNodes[{index}]; if (!el || !el.isConnected) throw new Error('Browser element is stale. Observe the page again.'); el.scrollIntoView({{ block: 'center', inline: 'center' }}); const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }})()"
    );
    let value = page.evaluate(&expression).await?;
    serde_json::from_value(value)
        .map_err(|_| Error::msg("Browser element has no usable coordinates."))
}

async fn matching_point(
    page: &mut Page,
    index: Option<usize>,
    center: Position,
    candidates: &[Position],
) -> Result<Option<Position>> {
    let expression = format!(
        r#"(() => {{
        const index = {index};
        const at = ([x, y]) => {{
            let hit = document.elementFromPoint(x, y);
            while (hit?.shadowRoot) {{
                const child = hit.shadowRoot.elementFromPoint(x, y);
                if (!child || child === hit) break;
                hit = child;
            }}
            return hit;
        }};
        const target = index === null ? at({center}) : window.__piCuNodes?.[index];
        if (!target?.isConnected) return null;
        const candidates = {candidates};
        return candidates.find(point => {{
            let hit = at(point);
            if (index === null) return hit === target;
            while (hit) {{
                if (hit === target) return true;
                hit = hit.assignedSlot || hit.parentElement || hit.getRootNode().host;
            }}
            return false;
        }}) ?? null;
    }})()"#,
        index = json!(index),
        center = json!(center),
        candidates = json!(candidates)
    );
    serde_json::from_value(page.evaluate(&expression).await?)
        .map_err(|_| Error::msg("Browser returned an invalid pointer location."))
}

async fn click_point(
    page: &mut Page,
    pointer: &mut Pointer<'_>,
    index: Option<usize>,
    center: Position,
    jitter: Option<f64>,
) -> Result<Option<Position>> {
    let mut landing = center;
    if let Some(jitter) = jitter {
        if jitter > 0.0 {
            let candidates = landing_candidates(center, jitter);
            landing = matching_point(page, index, center, &candidates)
                .await?
                .unwrap_or(center);
        }
        let correction = ((landing.0 - center.0).hypot(landing.1 - center.1) * 0.5).min(1.2);
        pointer.glide_to(page, landing, correction).await?;
    } else if index.is_none() {
        pointer.move_to(page, center, "none").await?;
    }

    if index.is_some() || landing != center {
        let points = [landing, center];
        let candidates = if landing == center {
            &points[..1]
        } else {
            &points[..]
        };
        let Some(confirmed) = matching_point(page, index, center, candidates).await? else {
            return Ok(None);
        };
        if jitter.is_none() || confirmed != landing {
            pointer.move_to(page, confirmed, "none").await?;
        }
        landing = confirmed;
    }
    Ok(Some(landing))
}

async fn click_to_focus(page: &mut Page, pointer: &mut Pointer<'_>, index: usize) -> Result<()> {
    let center = center(page, index).await?;
    let at = click_point(page, pointer, Some(index), center, Some(0.0))
        .await?
        .ok_or_else(|| Error::msg("The target moved or is covered. Observe the page again."))?;
    if pointer.cancel.is_cancelled() {
        return Err(Error::msg("Operation aborted."));
    }
    mouse_down(page, at, "left", 1).await?;
    mouse(page, "mouseReleased", at, "left", 1).await
}

fn point(base: &Observation, x: f64, y: f64) -> Result<(f64, f64)> {
    let capture = &base.capture;
    if capture.width == 0
        || x < 0.0
        || y < 0.0
        || x > f64::from(capture.width)
        || y > f64::from(capture.height)
    {
        return Err(Error::msg(format!(
            "Coordinates ({x},{y}) are outside the latest page image ({}x{}). Observe with mode fused or visual and retry.",
            capture.width, capture.height
        )));
    }
    Ok(image_to_screen(
        &base.target.frame_points,
        capture.width,
        capture.height,
        x,
        y,
    ))
}

async fn one(
    page: &mut Page,
    pointer: &mut Pointer<'_>,
    base: &Observation,
    action: &UiAction,
) -> Result<()> {
    if pointer.cancel.is_cancelled() {
        return Err(Error::msg("Operation aborted."));
    }
    let reference = action.reference.as_deref().filter(|r| !r.trim().is_empty());
    let index = reference.map(|r| element_index(base, r)).transpose()?;
    let button = action.button.as_deref().unwrap_or("left");
    let count = action.click_count.unwrap_or(1.0).round().clamp(1.0, 3.0) as u32;
    match (action.action.as_str(), index) {
        ("press", Some(i)) => page
            .evaluate(&format!("window.__piCu.press({i})"))
            .await
            .map(|_| ()),
        ("click", _) | ("press", None) => {
            let at = match (index, action.x, action.y) {
                (Some(i), _, _) => center(page, i).await?,
                (None, Some(x), Some(y)) => point(base, x, y)?,
                _ => {
                    return Err(Error::msg(format!(
                        "{} requires either ref or both x and y.",
                        action.action
                    )));
                }
            };
            let jitter = action.click_motion().map_err(Error::msg)?;
            let landing = click_point(page, pointer, index, at, jitter).await?;
            if pointer.cancel.is_cancelled() {
                return Err(Error::msg("Operation aborted."));
            }
            let Some(at) = landing else {
                if let Some(i) = index.filter(|_| button == "left" && count == 1) {
                    page.evaluate(&format!("window.__piCu.press({i})")).await?;
                    return Ok(());
                }
                return Err(Error::msg(
                    "The target moved or is covered. Observe the page again.",
                ));
            };
            mouse_down(page, at, button, count).await?;
            mouse(page, "mouseReleased", at, button, count).await
        }
        ("setText", Some(i)) => {
            click_to_focus(page, pointer, i).await?;
            // Restored observations can refer to nodes installed by an older helper.
            let script = format!(
                r#"(() => {{
                    const el = window.__piCuNodes?.[{i}];
                    if (!el?.isConnected) throw new Error("Browser element is stale. Observe the page again.");
                    if (!el.isContentEditable && (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) || el.disabled || el.readOnly)) return false;
                    if (el.getRootNode().activeElement !== el) return false;
                    if (el.isContentEditable) {{
                        const selection = el.ownerDocument.getSelection();
                        if (!selection) return false;
                        selection.selectAllChildren(el);
                    }} else {{
                        el.select();
                    }}
                    return true;
                }})()"#
            );
            let selected = page.evaluate(&script).await?;
            if selected != json!(true) {
                return Err(Error::msg("Could not focus the editable browser element."));
            }
            let text = action.text.as_deref().unwrap_or_default();
            if text.is_empty() {
                keys(page, &["backspace".into()], pointer.cancel).await
            } else {
                type_text(page, text, pointer.cancel).await
            }
        }
        ("setText", None) => Err(Error::msg("setText requires an editable ref.")),
        ("typeText" | "keypress", focus) => {
            if let Some(i) = focus {
                click_to_focus(page, pointer, i).await?;
                let focused = page.evaluate(&format!(
                    "(() => {{ const el = window.__piCuNodes?.[{i}]; return !!el && el.getRootNode().activeElement === el; }})()"
                )).await?;
                if focused != json!(true) {
                    return Err(Error::msg("Could not focus the browser element."));
                }
            }
            if action.action == "keypress" {
                return keys(
                    page,
                    action.keys.as_deref().unwrap_or_default(),
                    pointer.cancel,
                )
                .await;
            }
            type_text(
                page,
                action.text.as_deref().unwrap_or_default(),
                pointer.cancel,
            )
            .await
        }
        ("scroll", _) => {
            let at = match index {
                Some(i) => center(page, i).await?,
                None => base.target.frame_points.center(),
            };
            pointer.glide_to(page, at, 0.0).await?;
            let delta = |v: Option<f64>| v.unwrap_or(0.0).clamp(-10_000.0, 10_000.0);
            let params = json!({ "type": "mouseWheel", "x": at.0, "y": at.1, "deltaX": delta(action.scroll_x), "deltaY": delta(action.scroll_y) });
            page.call("Input.dispatchMouseEvent", params)
                .await
                .map(|_| ())
        }
        ("drag", _) => {
            let path = action.path.as_deref().unwrap_or_default();
            if path.len() < 2 {
                return Err(Error::msg("drag.path must contain at least two points."));
            }
            let points: Vec<(f64, f64)> = path
                .iter()
                .map(|p| point(base, p.x, p.y))
                .collect::<Result<_>>()?;
            pointer.glide_to(page, points[0], 0.0).await?;
            mouse_down(page, points[0], "left", 1).await?;
            let mut moved = Ok(());
            for at in &points[1..] {
                moved = pointer.move_to(page, *at, "left").await;
                if moved.is_err() {
                    break;
                }
            }
            let released = mouse(
                page,
                "mouseReleased",
                pointer.last.unwrap_or(points[0]),
                "left",
                1,
            )
            .await;
            moved.and(released)
        }
        ("moveMouse", _) => {
            let (Some(x), Some(y)) = (action.x, action.y) else {
                return Err(Error::msg("moveMouse requires x and y."));
            };
            pointer.glide_to(page, point(base, x, y)?, 0.0).await
        }
        (other, _) => Err(Error::msg(format!(
            "Browser transactions do not support '{other}'."
        ))),
    }
}

/// Runs actions in order through CDP input; stops at the first failure.
pub async fn act(
    rt: &Runtime,
    base: &Observation,
    actions: &[UiAction],
    cancel: &CancellationToken,
) -> Result<Vec<Value>> {
    if actions.is_empty() || actions.len() > 20 {
        return Err(Error::msg("act_ui.actions must contain 1 to 20 actions."));
    }
    for action in actions {
        if let Some(reference) = action.reference.as_deref().filter(|r| !r.trim().is_empty()) {
            element_index(base, reference)?;
        }
        if action.action == "click" {
            action.click_motion().map_err(Error::msg)?;
        }
    }
    let mut page = open(&base.target, cancel).await?;
    let key = base.target.cdp_port.zip(base.target.page_id.clone());
    let mut pointer = Pointer {
        last: key
            .as_ref()
            .and_then(|key| rt.page_pointers().get(key).copied()),
        rt,
        key,
        viewport: base.target.frame_points,
        cancel,
    };
    let mut outcomes = Vec::new();
    for (index, action) in actions.iter().enumerate() {
        let result = match rt.wait_for_input(cancel).await {
            Ok(()) => {
                let result = one(&mut page, &mut pointer, base, action).await;
                rt.finish_input();
                result
            }
            Err(err) => Err(err),
        };
        match result {
            Ok(()) => {
                outcomes.push(json!({ "index": index, "op": action.action, "outcome": "worked" }))
            }
            Err(err) => {
                outcomes.push(json!({ "index": index, "op": action.action, "outcome": "didnt", "error": err.message() }));
                break;
            }
        }
    }
    Ok(outcomes)
}
