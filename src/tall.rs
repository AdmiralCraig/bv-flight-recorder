//! Reads the read-out in a window higher than 1440.
//!
//! The game draws the read-out in DejaVu Sans Mono, sized by the height of its window. The shapes in
//! [`crate::glyphs`] are that type as it looks at 1440 high, and a picture of another height does
//! not shrink into them well enough to trust: a 4 comes out as a 1. So for higher windows the
//! characters are drawn here from the type itself, at the size the window shows them, and each cell
//! of the picture is compared with every one of them in shades of grey.

use crate::reader::Frame;
use ab_glyph::{Font, FontRef, PxScale, point};

/// DejaVu Sans Mono, under its own free licence (assets/DejaVu-LICENSE.txt).
const FONT: &[u8] = include_bytes!("../assets/DejaVuSansMono.ttf");

/// Height of the window the sizes below are given for.
const BASE_H: f32 = 1440.0;
/// Width of one character at 1440 high, in pixels.
const ADVANCE: f32 = 7.5;
/// The game sets its characters wider apart than the type does on its own. This is the size of the type
/// against the size its spacing would suggest, as measured from a screenshot 2160 high.
const TYPE_SIZE: f32 = 0.91;
/// The corner of the window that is searched, in pixels at 1440 high.
const REGION_W: f32 = 720.0;
const REGION_H: f32 = 440.0;
/// The text does not land on whole pixels. Each character is drawn at this many places across a pixel and down one.
const ACROSS: i32 = 4;
const DOWN: i32 = 2;
/// A cell with nothing this bright in it is a space.
const LIT: u8 = 150;
/// How alike a cell and a character must be, from 0 to 1, for the cell to read as that character.
const ALIKE: f32 = 0.7;
/// How alike they must be for the character to count as cleanly read.
const CLEAN: f32 = 0.8;
/// Characters at the right-hand end of a line used to decide whether a row of text sits at a given height.
const PROBE: i32 = 14;
/// What a row's last characters must score for it to be a row of the read-out.
const ROW: i32 = 5;
/// How bright a pixel must be to count toward finding the rows.
const INK: u8 = 180;
/// The scale the shapes are kept at.
const UNIT: f32 = 4096.0;
/// Clean letters and digits, over all rows, that show the text has been found.
const ENOUGH: i32 = 24;
/// Frames in a row that may read next to nothing before the text is looked for afresh.
const FORGET: u32 = 20;
/// Looking for a row where none is known is the slow part. This many places are looked at a frame.
const LOOKS: usize = 3;
/// And this many while the text has not been found at all, when nothing else is being read.
const SEARCH_LOOKS: usize = 16;
/// Frames a place is left alone for after no row was found there.
const REST: u32 = 20;

/// The corner of a frame at its own size, each pixel as bright as its dimmest channel.
struct Grey {
    wide: usize,
    tall: usize,
    light: Vec<u8>,
}

impl Grey {
    fn of(frame: &Frame, scale: f32) -> Option<Grey> {
        let (fw, fh) = (frame.width as usize, frame.height as usize);
        if fw < 64 || fh < 64 || frame.rgba.len() < fw * fh * 4 {
            return None;
        }
        let (wide, tall) = (fw.min((REGION_W * scale) as usize), fh.min((REGION_H * scale) as usize));
        let mut light = Vec::with_capacity(wide * tall);
        for y in 0..tall {
            let row = &frame.rgba[(y * fw + fw - wide) * 4..(y * fw + fw) * 4];
            light.extend(row.chunks_exact(4).map(|p| p[0].min(p[1]).min(p[2])));
        }
        Some(Grey { wide, tall, light })
    }
}

/// Every character of the read-out as a window of one height shows it.
struct Type {
    /// Width of one character, in pixels of the frame.
    advance: f32,
    /// The size of the cell a character is compared in, and how many of its rows are above the line the letters stand on.
    wide: usize,
    high: usize,
    above: usize,
    /// How far below the top of a capital the letters' line is.
    capital: f32,
    chars: Vec<char>,
    /// The shapes, one after another: for each place across and down a pixel, every character.
    shapes: Vec<i16>,
}

impl Type {
    /// `scale` is how many pixels of the frame make one pixel at 1440 high.
    fn new(scale: f32) -> Type {
        let font = FontRef::try_from_slice(FONT).expect("the type is part of the program");
        let units = font.units_per_em().unwrap_or(2048.0);
        let advance = ADVANCE * scale;
        let em = advance * units / font.h_advance_unscaled(font.glyph_id('0')) * TYPE_SIZE;
        let size = PxScale::from(em * font.height_unscaled() / units);
        let capital = em * 0.729;
        let (above, below) = ((em * 0.8).ceil() as usize, (em * 0.25).ceil() as usize + 1);
        let (wide, high) = (advance.ceil() as usize, above + below);
        let chars: Vec<char> = (33u8..=126).map(char::from).collect();
        let mut shapes = Vec::with_capacity((ACROSS * DOWN) as usize * chars.len() * wide * high);
        for across in 0..ACROSS {
            for down in 0..DOWN {
                for &ch in &chars {
                    let mut cell = vec![0f32; wide * high];
                    let at = point(across as f32 / ACROSS as f32, above as f32 + down as f32 / DOWN as f32);
                    if let Some(outline) = font.outline_glyph(font.glyph_id(ch).with_scale_and_position(size, at)) {
                        let bounds = outline.px_bounds();
                        outline.draw(|x, y, cover| {
                            let (x, y) = (bounds.min.x as i32 + x as i32, bounds.min.y as i32 + y as i32);
                            if x >= 0 && (x as usize) < wide && y >= 0 && (y as usize) < high {
                                cell[y as usize * wide + x as usize] += cover;
                            }
                        });
                    }
                    // Kept with its average taken off and its size evened out, so that how alike a cell and
                    // a shape are does not depend on how bright the text or what is behind it is.
                    let mean = cell.iter().sum::<f32>() / cell.len() as f32;
                    let norm = cell.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>().sqrt().max(1e-6);
                    shapes.extend(cell.iter().map(|v| ((v - mean) / norm * UNIT) as i16));
                }
            }
        }
        Type { advance, wide, high, above, capital, chars, shapes }
    }

    /// The character whose left edge is at `x` and whose letters stand on the line at `base`, and how
    /// alike the cell and it are. A cell that is like nothing comes back as `?`.
    fn read(&self, grey: &Grey, x: f32, base: f32) -> (char, f32) {
        let (xq, yq) = ((x * ACROSS as f32 + 0.5).floor() as i32, (base * DOWN as f32 + 0.5).floor() as i32);
        let (left, across) = (xq.div_euclid(ACROSS), xq.rem_euclid(ACROSS));
        let (top, down) = (yq.div_euclid(DOWN) - self.above as i32, yq.rem_euclid(DOWN));
        let size = self.wide * self.high;
        let mut cell = [0u8; 4096];
        if left < 0 || top < 0 || left as usize + self.wide > grey.wide || top as usize + self.high > grey.tall || size > cell.len() {
            return (' ', 0.0);
        }
        let mut lit = 0u8;
        for r in 0..self.high {
            let from = (top as usize + r) * grey.wide + left as usize;
            let row = &grey.light[from..from + self.wide];
            cell[r * self.wide..(r + 1) * self.wide].copy_from_slice(row);
            // What spills in from the characters either side does not make this one.
            lit = lit.max(row[1..self.wide - 1].iter().copied().max().unwrap_or(0));
        }
        if lit < LIT {
            return (' ', 0.0);
        }
        let cell = &cell[..size];
        let mean = cell.iter().map(|&v| v as f32).sum::<f32>() / size as f32;
        let spread = cell.iter().map(|&v| (v as f32 - mean) * (v as f32 - mean)).sum::<f32>().sqrt().max(1.0);
        let set = ((across * DOWN + down) as usize) * self.chars.len() * size;
        let (mut best, mut most) = ('?', i32::MIN);
        for (i, &ch) in self.chars.iter().enumerate() {
            let shape = &self.shapes[set + i * size..set + (i + 1) * size];
            let dot: i32 = cell.iter().zip(shape).map(|(&g, &s)| g as i32 * s as i32).sum();
            if dot > most {
                (best, most) = (ch, dot);
            }
        }
        let alike = most as f32 / (UNIT * spread);
        if alike < ALIKE { ('?', alike) } else { (best, alike) }
    }

    /// How well the last characters of a row read with the text ending at `right` and standing on the line
    /// at `base`: a score, and how many letters and digits read cleanly.
    fn probe(&self, grey: &Grey, right: f32, base: f32) -> (i32, i32) {
        let (mut score, mut solid) = (0, 0);
        for k in 0..PROBE {
            let (ch, alike) = self.read(grey, right - self.advance * (k + 1) as f32, base);
            if ch == '?' {
                score -= 1;
            } else if ch != ' ' && alike >= CLEAN {
                score += 1;
                solid += ch.is_ascii_alphanumeric() as i32;
            }
        }
        (score, solid)
    }

    /// The best row within reach of one that ends about `right` and stands on a line about `base`. The
    /// game sets each row on a whole pixel of its own, so rows end up to half a pixel either side of each
    /// other, and where one ends moves as its numbers grow and shrink.
    fn settle(&self, grey: &Grey, right: f32, base: f32, bases: std::ops::RangeInclusive<i32>) -> Option<Row> {
        let mut best: Option<Row> = None;
        for nudge in -2..=2 {
            let right = right + nudge as f32 / ACROSS as f32;
            for step in bases.clone() {
                let base = base + step as f32 / DOWN as f32;
                let (score, solid) = self.probe(grey, right, base);
                if score >= ROW && best.as_ref().is_none_or(|b| score > b.score) {
                    best = Some(Row { base, right, score, solid });
                }
            }
        }
        best
    }

    /// The text of a row.
    fn line(&self, grey: &Grey, row: &Row) -> String {
        let mut out = Vec::new();
        let mut gap = 0;
        for k in 0..(grey.wide as f32 / self.advance) as i32 {
            let (ch, _) = self.read(grey, row.right - self.advance * (k + 1) as f32, row.base);
            gap = if ch == ' ' { gap + 1 } else { 0 };
            if gap > crate::readout::WIDEST_GAP {
                break;
            }
            out.push(ch);
        }
        out.iter().rev().collect::<String>().trim().to_string()
    }

    /// Heights at which a row of text may start: where the strip its last characters are in turns from dark to lit.
    fn starts(&self, grey: &Grey, right: f32) -> Vec<usize> {
        let from = ((right - self.advance * PROBE as f32).max(0.0) as usize).min(grey.wide);
        let to = (right.ceil() as usize + 1).min(grey.wide);
        let lit = |y: usize| grey.light[y * grey.wide + from..y * grey.wide + to].iter().filter(|&&v| v >= INK).count();
        let mut out = Vec::new();
        let mut above = lit(0);
        for y in 1..grey.tall {
            let here = lit(y);
            if here >= 4 && here >= above * 2 + 3 {
                out.push(y);
            }
            above = here;
        }
        out
    }
}

/// One row of the read-out, as it was last found.
#[derive(Clone, Copy)]
struct Row {
    /// The line the letters stand on, and where the row ends, in pixels of the corner.
    base: f32,
    right: f32,
    score: i32,
    solid: i32,
}

/// The reader for one height of window.
pub struct Tall {
    scale: f32,
    kind: Type,
    /// Where the text ends, in pixels from the right edge of the window, once it has been found.
    inset: Option<f32>,
    rows: Vec<Row>,
    /// Places where no row was found, and the frame from which each may be looked at again.
    rested: Vec<(usize, u32)>,
    /// While searching: which place for the text to end is tried next, and the best of this round so far.
    trial: usize,
    best: Option<(i32, f32, Vec<Row>)>,
    misses: u32,
    frames: u32,
}

impl Tall {
    /// Whether a frame of this height is one this way of reading is for.
    pub fn fits(height: u32) -> bool {
        height as f32 / BASE_H >= 1.01
    }

    pub fn new(height: u32) -> Tall {
        let scale = height as f32 / BASE_H;
        Tall { scale, kind: Type::new(scale), inset: None, rows: Vec::new(), rested: Vec::new(), trial: 0, best: None, misses: 0, frames: 0 }
    }

    /// Look for rows at the starts that are not within a row already known, a few a frame.
    fn look(&mut self, grey: &Grey, right: f32, most: usize) {
        let kind = &self.kind;
        let mut looked = 0;
        for y in kind.starts(grey, right) {
            let base = y as f32 + kind.capital;
            let near = |r: &Row| (r.base - base).abs() < kind.high as f32 * 0.6;
            if self.rows.iter().any(near) || self.rested.iter().any(|r| r.0 == y && r.1 > self.frames) {
                continue;
            }
            if looked == most {
                break;
            }
            looked += 1;
            match kind.settle(grey, right, base, -3..=3) {
                Some(row) => self.rows.push(row),
                None => {
                    self.rested.retain(|r| r.0 != y);
                    self.rested.push((y, self.frames + REST));
                }
            }
        }
        self.rows.sort_by(|a, b| a.base.total_cmp(&b.base));
    }

    /// Every line of the read-out that could be found, top to bottom.
    pub fn lines(&mut self, frame: &Frame) -> Vec<String> {
        let Some(grey) = Grey::of(frame, self.scale) else { return Vec::new() };
        self.frames += 1;
        self.rested.retain(|r| r.1 > self.frames);
        let Some(inset) = self.inset else {
            // One place for the text to end is tried a frame, a pixel apart: rows are found half a pixel either side.
            let (first, count) = ((2.0 * self.scale).floor(), (8.0 * self.scale).ceil() as usize + 1);
            let inset = first + (self.trial % count) as f32;
            (self.rows, self.rested) = (Vec::new(), Vec::new());
            self.look(&grey, grey.wide as f32 - inset, SEARCH_LOOKS);
            let total: i32 = self.rows.iter().map(|r| r.solid).sum();
            if total > self.best.as_ref().map_or(0, |b| b.0) {
                self.best = Some((total, inset, self.rows.clone()));
            }
            self.trial += 1;
            // After a full round, keep the place that read most.
            if self.trial >= count {
                self.trial = 0;
                if let Some((_, inset, rows)) = self.best.take().filter(|b| b.0 >= ENOUGH) {
                    (self.inset, self.rows, self.misses) = (Some(inset), rows, 0);
                    self.rested.clear();
                }
            }
            return self.rows.iter().map(|r| self.kind.line(&grey, r)).collect();
        };
        // The rows that were there last frame are nearly always still there, and in the same place.
        let kind = &self.kind;
        self.rows = std::mem::take(&mut self.rows)
            .into_iter()
            .filter_map(|row| {
                let (score, solid) = kind.probe(&grey, row.right, row.base);
                if score >= ROW.max(row.score - 1) {
                    return Some(Row { score: score.max(row.score - 1), solid, ..row });
                }
                kind.settle(&grey, row.right, row.base, -1..=1)
            })
            .collect();
        self.look(&grey, grey.wide as f32 - inset, LOOKS);
        // A bright sky can hide the text for a while without it having moved.
        let total: i32 = self.rows.iter().map(|r| r.solid).sum();
        self.misses = if total >= ENOUGH { 0 } else { self.misses + 1 };
        if self.misses >= FORGET {
            (self.inset, self.misses) = (None, 0);
        }
        self.rows.iter().map(|r| self.kind.line(&grey, r)).collect()
    }
}
