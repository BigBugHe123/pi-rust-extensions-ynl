use rand::Rng;

pub const DEFAULT_JITTER_PX: f64 = 3.0;
pub const MAX_JITTER_PX: f64 = 20.0;

pub type Position = (f64, f64);

#[derive(Clone, Copy)]
pub struct Sample {
    pub point: Position,
    pub delay_ms: u32,
}

fn envelope(t: f64) -> f64 {
    (4.0 * t * (1.0 - t)).powi(3)
}

/// Includes the exact endpoint. The caller bounds intermediate points to its input surface.
pub fn trajectory(start: Position, end: Position, correction: f64) -> Vec<Sample> {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let distance = dx.hypot(dy);
    if distance == 0.0 {
        return vec![Sample {
            point: end,
            delay_ms: 0,
        }];
    }

    let mut rng = rand::thread_rng();
    let steps = (5.0 + distance / 36.0).ceil().min(22.0) as usize;
    let bend = rng.gen_range(-0.12..=0.12) * distance.min(300.0);
    let correction = if rng.gen_bool(0.5) {
        correction
    } else {
        -correction
    };
    let delays: Vec<u32> = (0..steps).map(|_| rng.gen_range(7..=16)).collect();
    let total = delays.iter().sum::<u32>();
    let mut elapsed = 0;
    delays
        .into_iter()
        .map(|delay_ms| {
            elapsed += delay_ms;
            if elapsed == total {
                return Sample {
                    point: end,
                    delay_ms,
                };
            }
            let t = f64::from(elapsed) / f64::from(total);
            // Flash and Hogan (1985), point-to-point progress with zero endpoint velocity and acceleration.
            let progress = t.powi(3) * (10.0 + t * (-15.0 + 6.0 * t));
            let tail = ((t - 0.68) / 0.32).max(0.0);
            let offset = bend * envelope(progress) + correction * envelope(tail);
            Sample {
                point: (
                    start.0 + dx * progress - dy / distance * offset,
                    start.1 + dy * progress + dx / distance * offset,
                ),
                delay_ms,
            }
        })
        .collect()
}

pub fn landing_candidates(target: Position, radius_limit: f64) -> [Position; 12] {
    let mut rng = rand::thread_rng();
    std::array::from_fn(|_| {
        let angle = rng.gen_range(0.0..std::f64::consts::TAU);
        let radius = rng.gen_range(0.5..=1.0) * radius_limit;
        let (sin, cos) = angle.sin_cos();
        (target.0 + radius * cos, target.1 + radius * sin)
    })
}
