//! Reads the position out of the game's debug read-out (`r_DisplayInfo 3`).
//!
//! The read-out is white fixed-width text, right-aligned in the top right corner of the game
//! window. Every character sits in its own cell, so reading it is a matter of finding the rows
//! and comparing each cell with the known character shapes in [`crate::glyphs`].
//!
//! The character shapes were taken from screenshots at 2560 by 1440. The game sizes the text by the
//! height of its window, so the corner of a higher window is first brought down to the size it
//! would have at 1440 high.

use crate::glyphs::{GLYPHS, ROWS};
use crate::reader::{Fix, Frame, Reader};

/// Width of one character, in pixels.
const ADVANCE: f32 = 7.5;
/// Pixels of a cell that are compared.
const CELL_W: i32 = 8;
/// The text is pure white with soft edges. A pixel this bright on every channel is text.
const INK: u8 = 232;
/// Resizing the picture softens the text, so in a resized corner each character is tried at these levels.
const SOFT_INKS: [u8; 4] = [208, 176, 144, 112];
/// How hard a resized corner is sharpened.
const SHARPEN: f32 = 2.0;
/// Height of the window the character shapes were taken from.
const BASE_H: f32 = 1440.0;
/// Frames in a row that may read next to nothing before the text is looked for afresh.
const FORGET: u32 = 20;
/// Clean letters and digits, over all rows, that show the text has been found.
const ENOUGH: i32 = 30;
/// The corner of the window that is searched, in pixels at 1440 high.
const REGION_W: usize = 720;
const REGION_H: usize = 440;
/// Most pixels a cell may differ from a shape and still be read as that character.
const MAX_MISS: u32 = 10;
/// Characters at the right-hand end of a line used to decide whether a text row starts at a given height.
const PROBE: i32 = 14;

/// The corner of one frame at the size it would have at 1440 high, each pixel as bright as its dimmest channel.
struct Corner {
    w: usize,
    h: usize,
    light: Vec<u8>,
    /// The levels of brightness at which a pixel may count as text, highest first.
    inks: &'static [u8],
}

impl Corner {
    /// `scale` is how many pixels of the frame make one pixel at 1440 high.
    fn of(frame: &Frame, scale: f32) -> Option<Corner> {
        let (fw, fh) = (frame.width as usize, frame.height as usize);
        if fw < 64 || fh < 64 || frame.rgba.len() < fw * fh * 4 {
            return None;
        }
        let w = REGION_W.min((fw as f32 / scale) as usize);
        let h = REGION_H.min((fh as f32 / scale) as usize);
        let dimmest = |x: usize, y: usize| {
            let p = &frame.rgba[(y * fw + x) * 4..];
            p[0].min(p[1]).min(p[2])
        };
        let mut light = Vec::with_capacity(w * h);
        if scale == 1.0 {
            for y in 0..h {
                light.extend((fw - w..fw).map(|x| dimmest(x, y)));
            }
            return Some(Corner { w, h, light, inks: &[INK] });
        }
        // Each pixel is the average of the patch of the frame it covers. A patch is never narrower
        // than one pixel, so an enlarged picture is blended between neighbours, not copied in blocks.
        let half = scale.max(1.0) / 2.0;
        let taps = |centre: f32, limit: usize| -> Vec<(usize, f32)> {
            let (from, to) = ((centre - half).max(0.0), (centre + half).min(limit as f32));
            (from as usize..limit.min(to.ceil() as usize))
                .map(|i| (i, (to.min(i as f32 + 1.0) - from.max(i as f32)).max(0.0)))
                .filter(|t| t.1 > 0.0)
                .collect()
        };
        // Measured from the right edge, where the text is pinned.
        let cols: Vec<_> = (0..w).map(|x| taps(fw as f32 - (w - x) as f32 * scale + scale / 2.0, fw)).collect();
        for y in 0..h {
            let rows = taps(y as f32 * scale + scale / 2.0, fh);
            for col in &cols {
                let (mut sum, mut weight) = (0.0, 0.0);
                for &(sy, wy) in &rows {
                    for &(sx, wx) in col {
                        sum += dimmest(sx, sy) as f32 * wy * wx;
                        weight += wy * wx;
                    }
                }
                light.push(if weight > 0.0 { (sum / weight + 0.5) as u8 } else { 0 });
            }
        }
        // Resizing blurs thin strokes into their surroundings. Push each pixel away from the average of its neighbours.
        let soft = light.clone();
        let at = |x: i32, y: i32| soft[y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize] as f32;
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let around = (at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1)) / 4.0;
                light[y as usize * w + x as usize] = (at(x, y) + SHARPEN * (at(x, y) - around)).clamp(0.0, 255.0) as u8;
            }
        }
        Some(Corner { w, h, light, inks: &SOFT_INKS })
    }

    /// The cell `k` characters from the right-hand end of the row whose capitals start at `top`,
    /// with pixels at least as bright as `ink` counted as text.
    fn cell(&self, right: f32, top: i32, k: i32, ink: u8) -> u128 {
        let x0 = (right - ADVANCE * (k + 1) as f32 + 0.5).floor() as i32;
        let (w, h) = (self.w as i32, self.h as i32);
        let mut bits = 0u128;
        for y in top - 2..top - 2 + ROWS as i32 {
            for x in x0..x0 + CELL_W {
                let on = x >= 0 && x < w && y >= 0 && y < h && self.light[(y * w + x) as usize] >= ink;
                bits = bits << 1 | on as u128;
            }
        }
        bits
    }
}

/// A cell with nothing in its middle six columns is a space, whatever spills in from its neighbours.
fn blank(cell: u128) -> bool {
    let mut core = 0u128;
    for _ in 0..ROWS {
        core = core << 8 | 0b0111_1110;
    }
    cell & core == 0
}

pub struct Readout {
    /// Every known shape, also moved one pixel left and right: the text does not land on whole pixels.
    shapes: Vec<(char, u128)>,
    /// How the text was last found, so the next frame need not search again.
    found: Option<Setup>,
    /// The size of the last frame. Another size means another window, and the search starts over.
    size: (u32, u32),
    /// Frames in a row that read next to nothing since the text was found.
    misses: u32,
    /// While searching: which of the ways of looking comes next, and the best of this round so far.
    trial: usize,
    best: Option<(i32, Setup)>,
}

/// One way of looking for the text.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Setup {
    /// Pixels of the frame to one pixel at 1440 high.
    scale: f32,
    /// Distance from the right edge of the corner to the right edge of the text.
    inset: f32,
}

/// Every way of looking for the text in a frame of this size, likeliest first. One is tried a frame,
/// so that searching costs no more beside the game than reading does.
fn ways(frame: &Frame) -> Vec<(f32, Vec<f32>)> {
    let insets: Vec<f32> = (4..=20).map(|i| i as f32 * 0.5).collect();
    // The game sizes the text by the window's height. Text at its 1440 size is kept as a second
    // guess, in case some window mode does otherwise.
    let by_height = frame.height as f32 / BASE_H;
    let mut out = Vec::new();
    // Lower windows are left alone: their characters have too few pixels to tell apart, and enlarging
    // them reads wrong digits, which is worse than reading none.
    if by_height >= 1.01 {
        // A resized corner is slower to read, so its distances are spread over several frames.
        out.extend(insets.chunks(3).map(|c| (by_height, c.to_vec())));
    }
    out.push((1.0, insets));
    out
}

impl Default for Readout {
    fn default() -> Self {
        Self::new()
    }
}

impl Readout {
    pub fn new() -> Self {
        let mut shapes = Vec::with_capacity(GLYPHS.len() * 3);
        for (ch, rows) in GLYPHS {
            for shift in [0i8, -1, 1] {
                let mut bits = 0u128;
                for &r in rows {
                    let r = match shift {
                        -1 => r << 1,
                        1 => r >> 1,
                        _ => r,
                    };
                    bits = bits << 8 | r as u128;
                }
                shapes.push((*ch, bits));
            }
        }
        Readout { shapes, found: None, size: (0, 0), misses: 0, trial: 0, best: None }
    }

    /// The character in a cell and how many pixels it differs by. Unreadable cells come back as `?`.
    fn classify(&self, cell: u128) -> (char, u32) {
        let (mut best, mut miss) = ('?', u32::MAX);
        for &(ch, shape) in &self.shapes {
            let d = (cell ^ shape).count_ones();
            if d < miss {
                (best, miss) = (ch, d);
            }
        }
        if miss > MAX_MISS { ('?', miss) } else { (best, miss) }
    }

    /// The character `k` places from the right-hand end of a row. A resized corner has no one level
    /// of brightness that suits every stroke, so each character is read at the level that fits it best.
    fn read(&self, corner: &Corner, right: f32, top: i32, k: i32) -> (char, u32) {
        let lowest = *corner.inks.last().unwrap_or(&INK);
        if blank(corner.cell(right, top, k, lowest)) {
            return (' ', 0);
        }
        let mut best = ('?', u32::MAX);
        for &ink in corner.inks {
            let cell = corner.cell(right, top, k, ink);
            if blank(cell) {
                continue;
            }
            let got = self.classify(cell);
            if got.1 < best.1 {
                best = got;
            }
            if best.1 <= 3 {
                break;
            }
        }
        best
    }

    /// Heights at which a row of text starts, top to bottom, each with how many letters and digits read cleanly there.
    fn rows(&self, mask: &Corner, right: f32) -> Vec<(i32, i32)> {
        let mut found: Vec<(i32, i32)> = Vec::new();
        // The best fit so far in the run of heights being looked at: its height, its score and its letters and digits.
        let (mut run_best, mut run_end): (Option<(i32, i32, i32)>, i32) = (None, -10);
        for top in 2..mask.h as i32 - ROWS as i32 + 2 {
            // Clean, well matched characters score for the row; unreadable ones count against it.
            // Letters and digits are counted apart: specks of anything pass for dots and dashes.
            let (mut score, mut solid) = (0, 0);
            for k in 0..PROBE {
                let (ch, miss) = self.read(mask, right, top, k);
                if ch == '?' {
                    score -= 1;
                } else if ch != ' ' && miss <= 3 {
                    score += 1;
                    solid += ch.is_ascii_alphanumeric() as i32;
                }
            }
            if score >= 5 {
                if top - run_end > 2 {
                    found.extend(run_best.take().map(|b| (b.0, b.2)));
                }
                if run_best.is_none_or(|b| score > b.1) {
                    run_best = Some((top, score, solid));
                }
                run_end = top;
            }
        }
        found.extend(run_best.map(|b| (b.0, b.2)));
        found
    }

    fn line(&self, mask: &Corner, right: f32, top: i32) -> String {
        let mut out = Vec::new();
        let mut gap = 0;
        for k in 0..(mask.w as f32 / ADVANCE) as i32 {
            let (ch, _) = self.read(mask, right, top, k);
            gap = if ch == ' ' { gap + 1 } else { 0 };
            if gap > 3 {
                break;
            }
            out.push(ch);
        }
        out.iter().rev().collect::<String>().trim().to_string()
    }

    /// Every line of the read-out that could be found, top to bottom.
    pub fn lines(&mut self, frame: &Frame) -> Vec<String> {
        if (frame.width, frame.height) != self.size {
            self.size = (frame.width, frame.height);
            (self.found, self.misses, self.trial, self.best) = (None, 0, 0, None);
        }
        let ways = ways(frame);
        let (scale, insets) = match self.found {
            Some(s) => (s.scale, vec![s.inset]),
            None => ways[self.trial % ways.len()].clone(),
        };
        let Some(corner) = Corner::of(frame, scale) else { return Vec::new() };
        let mut best: (i32, f32, Vec<(i32, i32)>) = (0, insets[0], Vec::new());
        for inset in insets {
            let rows = self.rows(&corner, corner.w as f32 - inset);
            let total: i32 = rows.iter().map(|r| r.1).sum();
            if total > best.0 {
                best = (total, inset, rows);
            }
        }
        let (total, inset, rows) = best;
        if self.found.is_some() {
            // A bright sky can hide the text for a while without it having moved.
            self.misses = if total >= ENOUGH { 0 } else { self.misses + 1 };
            if self.misses >= FORGET {
                (self.found, self.misses) = (None, 0);
            }
        } else {
            if total > self.best.map_or(0, |b| b.0) {
                self.best = Some((total, Setup { scale, inset }));
            }
            self.trial += 1;
            // After a full round, keep the way that read most.
            if self.trial >= ways.len() {
                self.found = self.best.filter(|b| b.0 >= ENOUGH).map(|b| b.1);
                (self.trial, self.best) = (0, None);
            }
        }
        rows.iter().map(|&(top, _)| self.line(&corner, corner.w as f32 - inset, top)).collect()
    }
}

fn zone_line(line: &str) -> Option<(String, [f64; 3])> {
    let rest = &line[line.find("Zone:")? + 5..];
    let (name, pos) = rest.split_once("Pos:")?;
    let name = name.split_whitespace().collect::<Vec<_>>().join("_");
    if name.is_empty() || name.contains('?') {
        return None;
    }
    let mut out = [0.0; 3];
    let mut parts = pos.split_whitespace();
    for v in &mut out {
        let part = parts.next()?;
        let (number, scale) = match part.strip_suffix("km") {
            Some(n) => (n, 1000.0),
            None => (part.strip_suffix('m')?, 1.0),
        };
        *v = number.parse::<f64>().ok()? * scale;
    }
    parts.next().is_none().then_some((name, out))
}

fn three(text: &str) -> Option<[f64; 3]> {
    let mut out = [0.0; 3];
    let mut parts = text.split_whitespace();
    for v in &mut out {
        *v = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Pick the position out of the read-out's lines.
///
/// Near a planet or moon the game gives the position in that body's own space, which turns with
/// it, so ships that are still against the ground are still in the recording. Out in open space
/// only the star system's space is left.
/// The zone name given to positions in the star system's own space.
pub const SYSTEM_ZONE: &str = "SolarSystem";

pub fn fix_from(lines: &[String]) -> Option<Fix> {
    // The zone lines above the star system's, outermost last: the ship, then the body it flies near, if any.
    let mut inner: Vec<Option<(String, [f64; 3])>> = Vec::new();
    let mut system: Option<[f64; 3]> = None;
    let (mut planet, mut camera, mut view) = (None, None, None);
    // The first zone line as it read, clean or not: the name of the ship, when the pilot is in one.
    let mut first: Option<String> = None;
    // Any sign of the lines that only show near a planet or moon, readable or not.
    let mut near_body = false;
    // The line that places the view near a body. It goes when the view leaves the ship.
    let mut camera_line = false;
    for line in lines {
        // A map with no planet or moon at all says so, in a line that is not a sign of one.
        if line.contains("o Current Planet") {
            continue;
        }
        near_body |= line.contains("CamPos") || line.contains("Planet") || line.contains("Radius:");
        if let (Some(at), Some(end)) = (line.find("CamDir:"), line.find("FOV")) {
            // Pitch, roll and yaw in whole degrees. Roll is the one that stops at 90: past it the game
            // shows the same attitude with pitch and yaw turned over. Anything outside is a misread.
            view = line.get(at + 7..end).and_then(three).filter(|v| v[0].abs() <= 180.0 && v[1].abs() <= 90.0 && v[2].abs() <= 180.0);
        } else if let Some(at) = line.find("CamPos Planet Zone:") {
            camera_line = true;
            camera = three(&line[at + 19..]);
        } else if let Some(at) = line.find("Planet:") {
            let name = line[at + 7..].split('(').next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join("_");
            planet = (!name.is_empty() && !name.contains('?')).then_some(name);
        } else if line.contains("Zone:") && line.contains("Pos:") {
            let read = zone_line(line);
            let name = line[line.find("Zone:").unwrap() + 5..].trim_start();
            if name.starts_with("SolarSystem") {
                system = read.map(|r| r.1);
            } else if !name.starts_with("Root") && system.is_none() {
                if inner.is_empty() {
                    first = name.split("Pos:").next().map(|n| n.trim().to_string());
                }
                inner.push(read);
            }
        }
    }
    // With the ship gone its line goes too, and what is left is where the view drifts.
    if near_body && inner.len() == 1 && !camera_line {
        let (zone, pos) = inner.pop()??;
        return Some(Fix { zone: Some(zone), pos, system, view, out: true, ship: None });
    }
    if !near_body && inner.is_empty() && planet.is_none() && lines.iter().any(|l| l.contains("CamDir:")) {
        return system.map(|pos| Fix { zone: Some(SYSTEM_ZONE.into()), pos, system, view, out: true, ship: None });
    }
    // The first zone is the ship the pilot sits in. The next one out is the space it flies through.
    let ship = first;
    match (inner.into_iter().nth(1), camera, planet) {
        (Some(Some((zone, pos))), _, _) => Some(Fix { zone: Some(zone), pos, system, view, out: false, ship }),
        // The body's line did not read (something drawn over it), but the camera's place in the same space did.
        (_, Some(pos), Some(zone)) => Some(Fix { zone: Some(zone), pos, system, view, out: false, ship }),
        // The star system's space is only right in open space. Near a body it would show the body's own
        // motion, so a frame where the body's lines are there but unreadable gives nothing.
        (None, None, None) if !near_body => system.map(|pos| Fix { zone: Some(SYSTEM_ZONE.into()), pos, system, view, out: false, ship }),
        _ => None,
    }
}

impl Reader for Readout {
    fn read(&mut self, frame: &Frame) -> Option<Fix> {
        fix_from(&self.lines(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|l| l.to_string()).collect()
    }

    const SHIP: &str = "Zone: RSI Meteor 977248627190 Pos: -0.00m 9.72m 1.51m";
    const SYSTEM: &str = "Zone: SolarSystem 929911385844 Pos: -18966374.4126km -2669479.1733km 5776.1743km";
    const ROOT: &str = "Zone: Root Pos: -18966374.4126km -2669479.1733km 5776.1743km";

    #[test]
    fn near_a_body_uses_the_body() {
        let fix = fix_from(&lines(&[SHIP, "Zone: OOC Stanton 2 Crusader Pos: 6147.5089km -507.6713km 5776.1743km", SYSTEM, ROOT])).unwrap();
        assert_eq!(fix.zone.as_deref(), Some("OOC_Stanton_2_Crusader"));
        for (got, want) in fix.pos.iter().zip([6147508.9, -507671.3, 5776174.3]) {
            assert!((got - want).abs() < 1e-6);
        }
    }

    #[test]
    fn reads_the_view_and_the_star_system_position() {
        let body = "Zone: OOC Stanton 2a Cellin Pos: 9882.07m -421.1710km 201.2175km";
        let fix = fix_from(&lines(&["CamDir: -29  12 -107 FOV: 68 Focal: 3.00 FStop: 64.0", SHIP, body, SYSTEM, ROOT])).unwrap();
        assert_eq!(fix.view, Some([-29.0, 12.0, -107.0]));
        assert_eq!(fix.system.map(|s| s[0].round()), Some(-18966374413.0));
        // A view no ship could have is a misread.
        let fix = fix_from(&lines(&["CamDir: -29  12 -707 FOV: 68 Focal: 3.00 FStop: 64.0", SHIP, body, SYSTEM, ROOT])).unwrap();
        assert_eq!(fix.view, None);
    }

    #[test]
    fn reads_the_view_when_flying_inverted() {
        let body = "Zone: OOC Stanton 2a Cellin Pos: 9882.07m -421.1710km 201.2175km";
        let fix = fix_from(&lines(&["CamDir: -164  12 -107 FOV: 68 Focal: 3.00 FStop: 64.0", SHIP, body, SYSTEM, ROOT])).unwrap();
        assert_eq!(fix.view, Some([-164.0, 12.0, -107.0]));
        let fix = fix_from(&lines(&["CamDir:  10 112 -107 FOV: 68 Focal: 3.00 FStop: 64.0", SHIP, body, SYSTEM, ROOT])).unwrap();
        assert_eq!(fix.view, None);
    }

    /// The read-out a moment after the ship blew up: its own line is gone and so is the camera's.
    #[test]
    fn a_destroyed_ship_leaves_the_view_out() {
        let dead = [
            "CamDir:   0  90  104 FOV: 68 Focal: 10.00 FStop: 64.0",
            "Zone: OOC Stanton 2a Cellin Pos: 11.5797km -419.8532km 199.8345km",
            "Zone: SolarSystem 200000000001 Pos: -18987741.4191km -2708610.3704km 199.8345km",
            "Zone: Root Pos: -18987741.4191km -2708610.3704km 199.8345km",
            "Planet:OOC Stanton 2a Cellin (Load Complete)",
            "Radius: 260000.000000 ElevationUnderCam: 535.671875 Altitude 204592.890735",
        ];
        let fix = fix_from(&lines(&dead)).unwrap();
        assert!(fix.out);
        assert_eq!(fix.zone.as_deref(), Some("OOC_Stanton_2a_Cellin"));
        // In the ship, the same place is a fix like any other.
        let alive = [
            "CamDir:   4   0  115 FOV: 68 Focal: 3.00 FStop: 64.0",
            "Zone: ANVL Arrow 200000442745 Pos: -0.01m 5.51m 0.55m",
            dead[1], dead[2], dead[3], dead[4],
            "CamPos Planet Zone: 11189.640442 -419912.064444 199805.804876",
            dead[5],
        ];
        assert!(!fix_from(&lines(&alive)).unwrap().out);
        // In open space only the star system is left.
        let fix = fix_from(&lines(&[dead[0], dead[2], dead[3]])).unwrap();
        assert!(fix.out);
        assert!(!fix_from(&lines(&[alive[0], alive[1], dead[2], dead[3]])).unwrap().out);
    }

    #[test]
    fn falls_back_to_the_camera_line() {
        let fix = fix_from(&lines(&[
            SHIP,
            "Zone: OOC St??ton 2 Crusader Pos: 6147.50?9km -507.6713km 5776.1743km",
            SYSTEM,
            ROOT,
            "Planet:OOC Stanton 2 Crusader (working) (Load Complete)",
            "CamPos Planet Zone: 6147508.930683 -507671.308876 5776174.252954",
        ]))
        .unwrap();
        assert_eq!(fix.zone.as_deref(), Some("OOC_Stanton_2_Crusader"));
        assert_eq!(fix.pos[0], 6147508.930683);
    }

    #[test]
    fn open_space_uses_the_star_system() {
        let fix = fix_from(&lines(&[SHIP, SYSTEM, ROOT])).unwrap();
        assert_eq!(fix.zone.as_deref(), Some("SolarSystem"));
        assert_eq!(fix.pos[2], 5776174.3);
    }

    /// A custom match on a map with no planet (Jericho), as the read-out showed it.
    #[test]
    fn a_map_with_no_planet() {
        let jericho = [
            "CamDir: -53  -8  -12 FOV: 68 Focal: 3.00 FStop: 64.0",
            "Zone: ANVL Arrow 200000004073 Pos: -0.00m 5.50m 0.54m",
            "Zone: SolarSystem 200000000581 Pos: 20243750.9929km 33468394.2587km -17085.3525km",
            "Zone: Root Pos: 20243750.9929km 33468394.2587km -17085.3525km",
            "No Current Planet",
        ];
        let fix = fix_from(&lines(&jericho)).unwrap();
        assert!(!fix.out);
        assert_eq!(fix.zone.as_deref(), Some("SolarSystem"));
        assert!((fix.pos[0] - 20243750992.9).abs() < 1e-3);
        assert_eq!(fix.view, Some([-53.0, -8.0, -12.0]));
        assert_eq!(fix.ship.as_deref(), Some("ANVL Arrow 200000004073"));
        // The same with letters the reader could not make out.
        let rough = [jericho[0], "Zone: ??VL Arrow 200000004073 Pos: -0.00m 5.50m 0.54m", jericho[2], jericho[3], "Ho Current Planet"];
        let fix = fix_from(&lines(&rough)).unwrap();
        assert!(!fix.out && (fix.pos[0] - 20243750992.9).abs() < 1e-3);
        // With the ship gone, what is left is the view.
        assert!(fix_from(&lines(&[jericho[0], jericho[2], jericho[3], jericho[4]])).unwrap().out);
    }

    #[test]
    fn names_the_ship() {
        let fix = fix_from(&lines(&[SHIP, "Zone: OOC Stanton 2 Crusader Pos: 6147.5089km -507.6713km 5776.1743km", SYSTEM, ROOT])).unwrap();
        assert_eq!(fix.ship.as_deref(), Some("RSI Meteor 977248627190"));
    }

    #[test]
    fn an_unreadable_body_is_not_replaced_by_the_star_system() {
        assert!(fix_from(&lines(&[SHIP, SYSTEM, ROOT, "Pla?et:OOC????", "CamPos Planet Zone: 6157411.???? 5783625.224256"])).is_none());
        assert!(fix_from(&lines(&[SHIP, "Zone: OOC ????? Pos: 1km 2km ?km", SYSTEM, ROOT])).is_none());
        assert!(fix_from(&[]).is_none());
    }
}
