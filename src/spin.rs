//! How far a planet or moon has turned.
//!
//! Near a body the read-out gives the position twice: in the body's own space, which turns with
//! it, and in the star system's space, which does not. The view angles are given against the star
//! system. To put them in the body's space, where the positions are, the body's turn has to be
//! taken out. Both spaces share an up axis, so the turn is one angle, found by fitting
//!
//! ```text
//! system = centre + rotate(angle + rate * t) * body
//! ```
//!
//! to every sample of a recording, with the body's centre fixed.

/// One sample: seconds, then east and north in the body's space and in the star system's, metres.
pub type Point = (f64, [f64; 2], [f64; 2]);

/// The turn of a body through a recording, in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spin {
    /// Angle at `t = 0`.
    pub angle: f64,
    /// Radians a second, anticlockwise seen from above.
    pub rate: f64,
    /// How far the fit misses the samples, metres.
    pub miss: f64,
}

impl Spin {
    pub fn at(&self, t: f64) -> f64 {
        self.angle + self.rate * t
    }
}

/// Fastest turn looked for: once in about 50 minutes. The game's bodies take hours.
const MAX_RATE: f64 = 2e-3;
/// A fit that misses by more than this many metres is not trusted.
const MAX_MISS: f64 = 3.0;
/// The samples must cover at least this many metres for the angle to mean anything.
const MIN_SPREAD: f64 = 30.0;

/// Sum of squared misses for one rate, with the best angle for it.
fn fit(points: &[Point], rate: f64) -> (f64, f64) {
    let n = points.len() as f64;
    let turned: Vec<[f64; 2]> = points
        .iter()
        .map(|&(t, b, _)| {
            let (s, c) = (rate * t).sin_cos();
            [c * b[0] - s * b[1], s * b[0] + c * b[1]]
        })
        .collect();
    let mean = |k: usize, of: &dyn Fn(usize) -> [f64; 2]| (0..points.len()).map(|i| of(i)[k]).sum::<f64>() / n;
    let body = |i: usize| turned[i];
    let system = |i: usize| points[i].2;
    let (bm, sm) = ([mean(0, &body), mean(1, &body)], [mean(0, &system), mean(1, &system)]);
    // With both sets centred, the best angle is the angle of the sum of system * conj(body).
    let (mut re, mut im, mut size) = (0.0, 0.0, 0.0);
    for i in 0..points.len() {
        let (b, s) = ([turned[i][0] - bm[0], turned[i][1] - bm[1]], [points[i].2[0] - sm[0], points[i].2[1] - sm[1]]);
        re += s[0] * b[0] + s[1] * b[1];
        im += s[1] * b[0] - s[0] * b[1];
        size += b[0] * b[0] + b[1] * b[1] + s[0] * s[0] + s[1] * s[1];
    }
    ((size - 2.0 * re.hypot(im)).max(0.0), im.atan2(re))
}

/// The body's turn through these samples, or `None` when they do not pin it down.
pub fn spin(points: &[Point]) -> Option<Spin> {
    if points.len() < 20 {
        return None;
    }
    // A few hundred samples spread over the recording are as good as all of them.
    let step = points.len().div_ceil(400);
    let (t0, _, s0) = points[0];
    let some: Vec<Point> = points
        .iter()
        .step_by(step)
        .map(|&(t, b, s)| (t - t0, b, [s[0] - s0[0], s[1] - s0[1]]))
        .collect();
    let spread = some.iter().map(|p| p.2[0].hypot(p.2[1])).fold(0.0, f64::max);
    if spread < MIN_SPREAD {
        return None;
    }
    const STEPS: usize = 200;
    let at = |k: usize| MAX_RATE * k as f64 / STEPS as f64;
    let best = (0..=STEPS).min_by(|&a, &b| fit(&some, at(a)).0.total_cmp(&fit(&some, at(b)).0))?;
    // Close in on the lowest point between the neighbours of the best step.
    let (mut lo, mut hi) = (at(best.saturating_sub(1)), at((best + 1).min(STEPS)));
    for _ in 0..60 {
        let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if fit(&some, a).0 < fit(&some, b).0 { hi = b } else { lo = a }
    }
    let rate = (lo + hi) / 2.0;
    let (sum, angle) = fit(&some, rate);
    let miss = (sum / some.len() as f64).sqrt();
    (miss <= MAX_MISS).then_some(Spin { angle: angle - rate * t0, rate, miss })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ship flying a made-up path over a body turning at `rate` from `angle`.
    fn flight(angle: f64, rate: f64, still: bool) -> Vec<Point> {
        (0..600)
            .map(|i| {
                let t = 1_796_921_717.0 + i as f64 * 0.1;
                let k = if still { 0.0 } else { i as f64 * 0.1 };
                let body = [10_000.0 + 180.0 * k + 300.0 * (k / 7.0).sin(), -421_000.0 + 90.0 * k - 4.0 * k * k];
                let (s, c) = (angle + rate * t).sin_cos();
                let round = |v: f64| (v * 10.0).round() / 10.0;
                let system = [round(-1.8988e10 + c * body[0] - s * body[1]), round(-2.709e9 + s * body[0] + c * body[1])];
                (t, [round(body[0]), round(body[1])], system)
            })
            .collect()
    }

    fn close(a: f64, b: f64) -> f64 {
        let d = (a - b).rem_euclid(std::f64::consts::TAU);
        d.min(std::f64::consts::TAU - d).to_degrees()
    }

    #[test]
    fn finds_the_turn_of_a_moving_ship() {
        let points = flight(1.3, 3.92e-4, false);
        let found = spin(&points).unwrap();
        let t = points[300].0;
        assert!(close(found.at(t), 1.3 + 3.92e-4 * t) < 0.1, "{found:?}");
        assert!(found.miss < 0.5);
    }

    #[test]
    fn finds_the_turn_of_a_ship_sitting_still() {
        let points = flight(-2.0, 3.92e-4, true);
        let found = spin(&points).unwrap();
        let t = points[300].0;
        assert!(close(found.at(t), -2.0 + 3.92e-4 * t) < 1.0, "{found:?}");
    }

    #[test]
    fn a_body_that_does_not_turn() {
        let points = flight(0.7, 0.0, false);
        let found = spin(&points).unwrap();
        assert!(close(found.at(points[0].0), 0.7) < 0.1, "{found:?}");
    }

    #[test]
    fn refuses_what_it_cannot_tell() {
        assert!(spin(&flight(0.7, 0.0, true)).is_none());
        assert!(spin(&flight(0.7, 3.92e-4, false)[..5]).is_none());
        // Positions that do not belong together.
        let mut points = flight(0.7, 3.92e-4, false);
        for (i, p) in points.iter_mut().enumerate() {
            p.2[0] += (i as f64 * 1.7).sin() * 400.0;
        }
        assert!(spin(&points).is_none());
    }
}
