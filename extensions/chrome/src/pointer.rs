use std::time::Duration;

use anyhow::{Context, Result};
use pi_pointer_motion::{InputCadence, Position, landing_candidates, trajectory};
use rand::Rng;
use serde_json::json;

use crate::input::{click_at, mouse};
use crate::page::Page;

pub use pi_pointer_motion::{DEFAULT_JITTER_PX, MAX_JITTER_PX};

#[derive(Default)]
pub struct Cursor {
    position: Option<Position>,
    pub cadence: InputCadence,
}

impl Cursor {
    pub async fn move_to(&mut self, page: &Page, (x, y): Position) -> Result<()> {
        mouse(page, "mouseMoved", x, y, json!({})).await?;
        self.position = Some((x, y));
        Ok(())
    }

    pub async fn click_at(&mut self, page: &Page, target: Position) -> Result<()> {
        self.move_to(page, target).await?;
        click_at(page, target.0, target.1).await
    }

    pub async fn glide_to(
        &mut self,
        page: &Page,
        target: Position,
        css: Option<&str>,
        jitter_px: f64,
    ) -> Result<Position> {
        let (width, height): Position =
            serde_json::from_value(page.evaluate("[innerWidth, innerHeight]", false).await?)?;
        if !(0.0..width).contains(&target.0) || !(0.0..height).contains(&target.1) {
            self.move_to(page, target).await?;
            return Ok(target);
        }

        let landing = if jitter_px > 0.0 {
            matching_point(page, target, css, &landing_candidates(target, jitter_px))
                .await?
                .unwrap_or(target)
        } else {
            target
        };
        let correction = ((landing.0 - target.0).hypot(landing.1 - target.1) * 0.5).min(1.2);
        self.follow_path(page, (width, height), landing, correction)
            .await?;
        pause(12, 28).await;

        if landing == target {
            return Ok(landing);
        }
        // Hover handlers can change what is under either point during movement.
        let confirmed = matching_point(page, target, css, &[landing, target])
            .await?
            .context("The target moved or is covered after moving the mouse.")?;
        if confirmed != landing {
            self.move_to(page, confirmed).await?;
        }
        Ok(confirmed)
    }

    async fn follow_path(
        &mut self,
        page: &Page,
        (width, height): Position,
        landing: Position,
        correction: f64,
    ) -> Result<()> {
        let clip = |(x, y): Position| (x.clamp(0.0, width - 1.0), y.clamp(0.0, height - 1.0));
        let start = clip(self.position.unwrap_or((width / 2.0, height / 2.0)));
        for sample in trajectory(start, landing, correction) {
            if sample.delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(u64::from(sample.delay_ms))).await;
            }
            let point = if sample.point == landing {
                landing
            } else {
                clip(sample.point)
            };
            self.move_to(page, point).await?;
        }
        Ok(())
    }
}

async fn matching_point(
    page: &Page,
    target: Position,
    css: Option<&str>,
    candidates: &[Position],
) -> Result<Option<Position>> {
    let script = format!(
        r#"(() => {{
            const css = {css};
            const [x, y] = {target};
            const anchor = css === null ? document.elementFromPoint(x, y) : document.querySelector(css);
            if (!anchor) return null;
            const candidates = {candidates};
            return candidates.find(([px, py]) => {{
                const hit = document.elementFromPoint(px, py);
                return css === null ? hit === anchor : anchor.contains(hit);
            }}) ?? null;
        }})()"#,
        css = json!(css),
        target = json!(target),
        candidates = json!(candidates),
    );
    Ok(serde_json::from_value(
        page.evaluate(&script, false).await?,
    )?)
}

async fn pause(min_ms: u64, max_ms: u64) {
    let delay_ms = rand::thread_rng().gen_range(min_ms..=max_ms);
    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
}
