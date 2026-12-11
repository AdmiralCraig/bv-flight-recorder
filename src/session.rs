//! One recording, from the start key to the stop key.

use crate::reader::{Fix, apart, attitude, to_board};
use crate::readout::SYSTEM_ZONE;
use crate::spin::{Point, Spin, spin};
use crate::timeline::{Sample, Timeline};

/// How long the pilot must be out of the ship before it counts as lost, so a misread line does not end a flight.
const LOST_AFTER: f64 = 1.0;

/// How long after that the recording is over, with no way back.
const OVER_AFTER: f64 = 3.0;

/// Longest gap, in metres a second, that is still a ship flying and not a misread digit.
const MAX_SPEED: f64 = 3000.0;

pub struct Session {
    pub started: f64,
    pub zone: Option<String>,
    samples: Vec<Sample>,
    /// For each sample, the view angles and the two positions the body's turn is worked out from.
    views: Vec<Option<[f64; 3]>>,
    turns: Vec<Option<Point>>,
    last: Option<(f64, [f64; 3])>,
    /// Jumps in a row that no ship could make.
    jumps: u32,
    /// Fixes thrown away: another zone, or a jump no ship could make.
    pub dropped: u32,
    /// When the pilot was first seen out of the ship, while that has not stopped.
    out_since: Option<f64>,
    /// When the ship was lost: the time of its last position.
    pub lost: Option<f64>,
}

impl Session {
    /// `now` is Unix seconds.
    pub fn new(now: f64) -> Self {
        Session { started: now, zone: None, samples: Vec::new(), views: Vec::new(), turns: Vec::new(), last: None, jumps: 0, dropped: 0, out_since: None, lost: None }
    }

    /// The ship is lost and has stayed lost, as of `t`: there is nothing more to record.
    pub fn over(&self, t: f64) -> bool {
        self.lost.is_some() && self.out_since.is_some_and(|s| t - s >= OVER_AFTER)
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Add what the read-out showed at `t` (Unix seconds). Returns whether it was kept.
    pub fn push(&mut self, t: f64, fix: &Fix) -> bool {
        if fix.out {
            // The view has left the ship: it blew up, or the pilot got out. Where the view drifts is not the flight.
            if let Some((lt, _)) = self.last {
                if t - *self.out_since.get_or_insert(t) >= LOST_AFTER && self.lost.is_none() {
                    self.lost = Some(round(lt, 1000.0));
                }
            }
            return false;
        }
        self.out_since = None;
        if let (Some(_), Some((lt, lp))) = (self.lost, self.last) {
            // Back in a ship. Right where the last one was, it was never lost. Anywhere else is another ship.
            let dist = (0..3).map(|k| (fix.pos[k] - lp[k]).powi(2)).sum::<f64>().sqrt();
            if fix.zone != self.zone || dist > MAX_SPEED * (t - lt).max(0.05) {
                return false;
            }
            self.lost = None;
        }
        if let Some((lt, lp)) = self.last {
            if t <= lt {
                return false;
            }
            // The read-out only changes when the game updates it, so the same numbers twice is one fix.
            if lp == fix.pos {
                return false;
            }
            if fix.zone != self.zone {
                self.dropped += 1;
                return false;
            }
            let dist = (0..3).map(|k| (fix.pos[k] - lp[k]).powi(2)).sum::<f64>().sqrt();
            if dist > MAX_SPEED * (t - lt).max(0.05) {
                // One wild jump is a misread digit. Three in a row means the ship really is somewhere else.
                self.jumps += 1;
                if self.jumps < 3 {
                    self.dropped += 1;
                    return false;
                }
            }
            self.jumps = 0;
        } else {
            self.zone = fix.zone.clone();
        }
        self.last = Some((t, fix.pos));
        let p = to_board(fix.pos);
        self.samples.push(Sample { t: round(t, 1000.0), p: [round(p[0], 100.0), round(p[1], 100.0), round(p[2], 100.0)], q: None });
        self.views.push(fix.view);
        self.turns.push(fix.system.map(|s| (t, [fix.pos[0], fix.pos[1]], [s[0], s[1]])));
        true
    }

    /// How the body the positions are measured against turned during the recording. Open space does not turn.
    pub fn spin(&self) -> Option<Spin> {
        if self.zone.as_deref() == Some(SYSTEM_ZONE) {
            return Some(Spin { angle: 0.0, rate: 0.0, miss: 0.0 });
        }
        spin(&self.turns.iter().flatten().copied().collect::<Vec<_>>())
    }

    /// The recording as a file. Attitudes are left out when the body's turn could not be worked out.
    pub fn timeline(&self, name: &str, hull: &str, team: &str) -> Timeline {
        let mut samples = self.samples.clone();
        if let Some(spin) = self.spin() {
            let mut q: Vec<Option<[f64; 4]>> =
                self.views.iter().zip(&samples).map(|(v, s)| v.map(|v| attitude(v, spin.at(s.t)))).collect();
            // One attitude far from both its neighbours, which agree with each other, is a misread digit.
            for i in 1..q.len().saturating_sub(1) {
                if let (Some(a), Some(b), Some(c)) = (q[i - 1], q[i], q[i + 1]) {
                    if apart(a, c) < 20.0 && apart(a, b) > 45.0 {
                        q[i] = None;
                    }
                }
            }
            for (s, q) in samples.iter_mut().zip(q) {
                s.q = q.map(|q| q.map(|v| round(v, 10000.0)));
            }
        }
        Timeline::single(name, hull, team, self.zone.clone(), samples, self.lost)
    }
}

fn round(v: f64, k: f64) -> f64 {
    (v * k).round() / k
}

/// `2026-12-09_21-04-33` for Unix seconds, in UTC.
pub fn stamp(unix: f64) -> String {
    let s = unix.max(0.0) as u64;
    let (days, rem) = (s / 86400, s % 86400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}_{:02}-{:02}-{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// A file name that is safe on Windows whatever the pilot typed as a name.
pub fn file_name(pilot: &str, unix: f64) -> String {
    let safe: String = pilot.trim().chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_')).take(24).collect();
    format!("{}_{}.json", if safe.is_empty() { "pilot" } else { &safe }, stamp(unix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(x: f64) -> Fix {
        Fix { zone: Some("Stanton".into()), pos: [x, 0.0, 0.0], system: None, view: None, out: false, ship: None }
    }

    #[test]
    fn keeps_moving_fixes_and_skips_repeats() {
        let mut s = Session::new(100.0);
        assert!(s.push(100.0, &fix(0.0)));
        assert!(!s.push(100.1, &fix(0.0)));
        assert!(s.push(100.2, &fix(20.0)));
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn drops_a_misread_then_accepts_a_real_move() {
        let mut s = Session::new(0.0);
        s.push(0.0, &fix(0.0));
        assert!(!s.push(0.1, &fix(90000.0)));
        assert!(s.push(0.2, &fix(25.0)));
        assert_eq!(s.dropped, 1);
    }

    #[test]
    fn drops_another_zone() {
        let mut s = Session::new(0.0);
        s.push(0.0, &fix(0.0));
        let other = Fix { zone: Some("Hurston".into()), pos: [5.0, 0.0, 0.0], system: None, view: None, out: false, ship: None };
        assert!(!s.push(0.1, &other));
    }

    #[test]
    fn a_lost_ship_ends_the_flight() {
        let out = |x: f64| Fix { out: true, ..fix(x) };
        let mut s = Session::new(0.0);
        s.push(0.0, &fix(0.0));
        s.push(0.1, &fix(20.0));
        // One frame out of the ship is a misread.
        assert!(!s.push(0.2, &out(21.0)));
        assert!(s.push(0.3, &fix(60.0)));
        assert_eq!(s.lost, None);
        for i in 0..15 {
            assert!(!s.push(0.4 + 0.1 * i as f64, &out(61.0 + i as f64)));
        }
        assert_eq!(s.lost, Some(0.3));
        assert!(!s.over(2.0) && s.over(3.5));
        // A new ship somewhere else is not part of this flight.
        assert!(!s.push(30.0, &fix(900000.0)));
        assert_eq!(s.len(), 3);
        let json = serde_json::to_value(s.timeline("Blue 1", "gladius", "blue")).unwrap();
        assert_eq!(json["ships"][0]["lost"], 0.3);

        // Back in the same ship, it was never lost.
        let mut s = Session::new(0.0);
        s.push(0.0, &fix(0.0));
        for i in 0..15 {
            s.push(0.1 + 0.1 * i as f64, &out(1.0));
        }
        assert!(s.lost.is_some());
        assert!(s.push(2.0, &fix(300.0)));
        assert_eq!(s.lost, None);
        assert!(serde_json::to_value(s.timeline("Blue 1", "gladius", "blue")).unwrap()["ships"][0].get("lost").is_none());
    }

    #[test]
    fn file_is_what_the_whiteboard_reads() {
        let mut s = Session::new(1_800_000_000.0);
        s.push(1_800_000_000.0, &fix(0.0));
        s.push(1_800_000_000.1234, &Fix { zone: Some("Stanton".into()), pos: [3.0, 40.0, 5.0], system: None, view: Some([0.0, 0.0, 0.0]), out: false, ship: None });
        let json = serde_json::to_value(s.timeline("Blue 1", "gladius", "blue")).unwrap();
        assert_eq!(json["format"], "bvpd-timeline");
        assert_eq!(json["clock"], "utc");
        assert_eq!(json["ships"][0]["team"], "blue");
        assert_eq!(json["ships"][0]["samples"][1]["p"], serde_json::json!([-3.0, 5.0, 40.0]));
        assert_eq!(json["ships"][0]["samples"][1]["t"], 1_800_000_000.123);
        // Near a body, attitudes need the body's turn, and nothing here gives it.
        assert!(json["ships"][0]["samples"][1].get("q").is_none());
    }

    #[test]
    fn attitudes_in_open_space_and_over_a_turning_body() {
        let view = Some([0.0, 0.0, 0.0]);
        let mut open = Session::new(0.0);
        for i in 0..3 {
            open.push(i as f64, &Fix { zone: Some(SYSTEM_ZONE.into()), pos: [0.0, 50.0 * i as f64, 0.0], system: None, view, out: false, ship: None });
        }
        let json = serde_json::to_value(open.timeline("Blue 1", "gladius", "blue")).unwrap();
        assert_eq!(json["ships"][0]["samples"][2]["q"], serde_json::json!([0.0, 0.0, 0.0, 1.0]));

        // A moon a quarter turn round: a ship looking along the star system's forward looks along the moon's right.
        let mut moon = Session::new(0.0);
        for i in 0..100 {
            let (t, pos) = (i as f64 * 0.1, [200.0 * i as f64 * 0.1, 5.0 * i as f64, 0.0]);
            let system = Some([7.0e9 - pos[1], 3.0e9 + pos[0], 0.0]);
            // The middle sample is a misread.
            let view = if i == 50 { Some([80.0, 0.0, 170.0]) } else { view };
            moon.push(t, &Fix { zone: Some("OOC_Stanton_2a_Cellin".into()), pos, system, view, out: false, ship: None });
        }
        let json = serde_json::to_value(moon.timeline("Blue 1", "gladius", "blue")).unwrap();
        let q: Vec<f64> = serde_json::from_value(json["ships"][0]["samples"][10]["q"].clone()).unwrap();
        let nose = crate::reader::turned([q[0], q[1], q[2], q[3]], [0.0, 0.0, 1.0]);
        assert!((nose[0] + 1.0).abs() < 1e-3, "{nose:?}");
        assert!(json["ships"][0]["samples"][50].get("q").is_none());
    }

    #[test]
    fn names() {
        assert_eq!(stamp(1_796_850_273.0), "2026-12-09_21-04-33");
        assert_eq!(file_name(" Blue/..\\1 ", 0.0), "Blue1_1970-01-01_00-00-00.json");
        assert_eq!(file_name("", 0.0), "pilot_1970-01-01_00-00-00.json");
    }
}
