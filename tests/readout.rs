//! The reader against the reference screenshots (2560 by 1440).
//!
//! Each test picture is the top right corner of a screenshot, 640 by 400, already reduced to
//! text or not text (one bit a pixel), with every line but the position lines wiped.

use bv_recorder::reader::{Frame, Reader};
use bv_recorder::readout::Readout;

const W: usize = 640;
const H: usize = 400;

/// Put a test picture back in the top right corner of a full-size frame.
fn frame(bits: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut rgba = vec![20u8; width * height * 4];
    for y in 0..H {
        for x in 0..W {
            if bits[(y * W + x) / 8] >> (7 - (y * W + x) % 8) & 1 == 1 {
                let at = (y * width + width - W + x) * 4;
                rgba[at..at + 3].fill(255);
            }
        }
    }
    rgba
}

fn shot(n: u32) -> Vec<u8> {
    std::fs::read(format!("{}/tests/readout/shot{n}.bits", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn prints_what_it_reads() {
    for n in 1..=5 {
        let rgba = frame(&shot(n), 1280, 720);
        let mut reader = Readout::new();
        for line in reader.lines(&Frame { rgba: &rgba, width: 1280, height: 720 }) {
            println!("{n}: {line}");
        }
    }
}

/// What the camera line says in each screenshot, read by eye for the first and by the reader for the rest.
/// The third has a sunset behind the line, too bright to tell text from sky, and must give nothing.
const SHOTS: [Option<[f64; 3]>; 5] = [
    Some([6147508.930683, -507671.308876, 5776174.252954]),
    Some([6157416.939510, -476444.275688, 5783629.242390]),
    None,
    Some([6157489.721001, -477990.540298, 5784733.142368]),
    Some([6157604.637272, -480343.078382, 5786424.222250]),
];

#[test]
fn reads_every_screenshot() {
    for (n, want) in (1..).zip(SHOTS) {
        let rgba = frame(&shot(n), 1280, 720);
        let mut reader = Readout::new();
        let fix = reader.read(&Frame { rgba: &rgba, width: 1280, height: 720 });
        assert_eq!(fix.as_ref().map(|f| f.pos), want, "shot {n}");
        if let Some(fix) = fix {
            assert_eq!(fix.zone.as_deref(), Some("OOC_Stanton_2_Crusader"), "shot {n}");
        }
    }
}

/// A custom match on Jericho, a map with no planet: the position is the star system's, and the ship is named.
#[test]
fn reads_a_map_with_no_planet() {
    let rgba = frame(&shot(6), 2560, 1440);
    let mut reader = Readout::new();
    let frame = Frame { rgba: &rgba, width: 2560, height: 1440 };
    let lines = reader.lines(&frame);
    assert!(lines.iter().any(|l| l == "No Current Planet"), "{lines:?}");
    let fix = reader.read(&frame).unwrap();
    assert!(!fix.out);
    assert_eq!(fix.zone.as_deref(), Some("SolarSystem"));
    for (got, want) in fix.pos.iter().zip([20243750992.9, 33468394258.7, -17085352.5]) {
        assert!((got - want).abs() < 1e-3);
    }
    assert_eq!(fix.view, Some([-53.0, -8.0, -12.0]));
    assert_eq!(fix.ship.as_deref(), Some("ANVL Arrow 200000004073"));
    assert_eq!(bv_recorder::timeline::hull_of(fix.ship.as_deref().unwrap()), Some("arrow"));
}

/// The star system line and the root line under it always show the same place.
#[test]
fn lines_agree_with_each_other() {
    for n in 1..=5 {
        let rgba = frame(&shot(n), 1280, 720);
        let lines = Readout::new().lines(&Frame { rgba: &rgba, width: 1280, height: 720 });
        let tail = |label: &str| lines.iter().find(|l| l.contains(label)).map(|l| l[l.find("Pos:").unwrap()..].to_string());
        let system = tail("Zone: SolarSystem").unwrap_or_else(|| panic!("shot {n}: no system line"));
        assert_eq!(Some(system), tail("Zone: Root"), "shot {n}");
        assert!(lines.iter().any(|l| l.ends_with("FOV: 68 Focal: 3.00 FStop: 64.0")) || n == 1, "shot {n}");
    }
}

/// The text sits the same distance from the right edge whatever the frame size, and a frame without it reads nothing.
#[test]
fn other_frame_sizes_and_empty_frames() {
    let rgba = frame(&shot(2), 2560, 1440);
    assert_eq!(Readout::new().read(&Frame { rgba: &rgba, width: 2560, height: 1440 }).map(|f| f.pos), SHOTS[1]);
    // Fast enough to run ten times a second beside the game, both once the text is found and while still looking.
    let mut reader = Readout::new();
    let full = Frame { rgba: &rgba, width: 2560, height: 1440 };
    reader.read(&full);
    let start = std::time::Instant::now();
    for _ in 0..10 {
        reader.read(&full);
    }
    println!("found: {:?} a frame", start.elapsed() / 10);
    let blank = vec![20u8; 1280 * 720 * 4];
    let start = std::time::Instant::now();
    assert!(Readout::new().read(&Frame { rgba: &blank, width: 1280, height: 720 }).is_none());
    println!("looking: {:?} a frame", start.elapsed());
    let white = vec![255u8; 1280 * 720 * 4];
    assert!(Readout::new().read(&Frame { rgba: &white, width: 1280, height: 720 }).is_none());
}

/// A reference screenshot as the game would draw it in a window `scale` times as high: the same
/// picture stretched or shrunk, as the game's own text is, blended between neighbouring pixels.
fn resized(bits: &[u8], scale: f32) -> (Vec<u8>, usize, usize) {
    let base = frame(bits, 2560, 1440);
    let (width, height) = ((2560.0 * scale) as usize, (1440.0 * scale) as usize);
    let mut rgba = vec![20u8; width * height * 4];
    let at = |x: usize, y: usize| base[(y.min(1439) * 2560 + x.min(2559)) * 4] as f32;
    // Only the corner holds anything.
    for y in 0..((H as f32 * scale) as usize + 2).min(height) {
        for x in width - ((W as f32 * scale) as usize + 2).min(width)..width {
            let v = if scale > 1.0 {
                let (fx, fy) = (((x as f32 + 0.5) / scale - 0.5).max(0.0), ((y as f32 + 0.5) / scale - 0.5).max(0.0));
                let (x0, y0) = (fx as usize, fy as usize);
                let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
                (at(x0, y0) * (1.0 - ax) + at(x0 + 1, y0) * ax) * (1.0 - ay) + (at(x0, y0 + 1) * (1.0 - ax) + at(x0 + 1, y0 + 1) * ax) * ay
            } else {
                // Shrinking: the average of the patch each pixel covers, sampled four by four.
                let mut sum = 0.0;
                for j in 0..4 {
                    for i in 0..4 {
                        sum += at(((x as f32 + (i as f32 + 0.5) / 4.0) / scale) as usize, ((y as f32 + (j as f32 + 0.5) / 4.0) / scale) as usize);
                    }
                }
                sum / 16.0
            };
            rgba[(y * width + x) * 4..(y * width + x) * 4 + 3].fill(v as u8);
        }
    }
    (rgba, width, height)
}

/// A screenshot 5120 by 2160, as a pilot with a 5K screen sent it: the top right corner, 1080 wide, each
/// pixel as bright as its dimmest channel, and only the rows the position lines are in (0 to 111 and
/// 428 to 496). It came as a JPEG, so it is rougher than what the recorder sees.
fn tall_frame(width: usize) -> Vec<u8> {
    const WIDE: usize = 1080;
    let grey = std::fs::read(format!("{}/tests/readout/tall2160.grey", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut rgba = vec![12u8; width * 2160 * 4];
    for (i, row) in grey.chunks_exact(WIDE).enumerate() {
        let y = if i < 112 { i } else { 428 + i - 112 };
        for (x, &v) in row.iter().enumerate() {
            let at = (y * width + width - WIDE + x) * 4;
            rgba[at..at + 3].fill(v);
        }
    }
    rgba
}

/// The game sizes the text by the height of its window. A window 2160 high reads, whatever its width.
#[test]
fn reads_a_window_2160_high() {
    for width in [5120, 3840] {
        let rgba = tall_frame(width);
        let frame = Frame { rgba: &rgba, width: width as u32, height: 2160 };
        let mut reader = Readout::new();
        // The search is spread over some frames, then every frame reads.
        let found = (0..40).filter_map(|_| reader.read(&frame)).last().expect("the text is found");
        assert_eq!(found.zone.as_deref(), Some("OOC_Stanton_2a_Cellin"));
        assert_eq!(found.pos, [9411.47, -417.6303 * 1000.0, 202.2109 * 1000.0]);
        assert_eq!(found.system, Some([-18987278.0438 * 1000.0, -2708757.5409 * 1000.0, 202.2109 * 1000.0]));
        assert_eq!(found.view, Some([-32.0, 11.0, 7.0]));
        assert_eq!(found.ship.as_deref(), Some("KRIG L22 AlphaWolf 200000444422"));
        assert!(!found.out);
        let start = std::time::Instant::now();
        assert_eq!(reader.read(&frame), Some(found));
        println!("2160 high, {width} wide, once found: {:?} a frame", start.elapsed());
        for line in reader.lines(&frame) {
            println!("  {line}");
        }
    }
}

/// Below 1440 the characters have too few pixels to tell apart, and a wrong position is worse than none.
#[test]
fn lower_windows_read_nothing() {
    for n in [2, 6] {
        let (rgba, width, height) = resized(&shot(n), 0.75);
        let frame = Frame { rgba: &rgba, width: width as u32, height: height as u32 };
        let mut reader = Readout::new();
        assert!((0..8).all(|_| reader.read(&frame).is_none()), "shot {n}");
    }
}
