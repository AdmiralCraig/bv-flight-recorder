//! Turning a picture of the game into a position.
//!
//! The game draws a debug read-out (`r_DisplayInfo`) with the player's position. A [`Reader`]
//! finds that text in a captured frame and returns the numbers. [`Pending`] is a stand-in that
//! reads nothing.

/// One captured picture: `width * height` pixels, four bytes each (red, green, blue, alpha), rows top to bottom.
pub struct Frame<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// What the read-out said at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Fix {
    /// The game's name for the space the position is measured in.
    pub zone: Option<String>,
    /// Position in the game's own axes, metres.
    pub pos: [f64; 3],
    /// The same place in the star system's space, metres, when the read-out shows it.
    pub system: Option<[f64; 3]>,
    /// The view's pitch, roll and yaw in degrees, measured against the star system.
    pub view: Option<[f64; 3]>,
    /// The view is not in a ship: the position is where the view is, and the ship is gone or left behind.
    pub out: bool,
    /// The game's name for the ship the pilot sits in, as it read. Letters that did not read are `?`.
    pub ship: Option<String>,
}

pub trait Reader: Send {
    /// The position shown in this frame, or `None` when the read-out is hidden or unreadable.
    fn read(&mut self, frame: &Frame) -> Option<Fix>;
    /// False while this is a stand-in that can never read anything.
    fn ready(&self) -> bool {
        true
    }
}

/// Stand-in until the glyph reader is built.
pub struct Pending;

impl Reader for Pending {
    fn read(&mut self, _frame: &Frame) -> Option<Fix> {
        None
    }
    fn ready(&self) -> bool {
        false
    }
}

/// Game axes to whiteboard axes.
///
/// The game is z up (x right, y forward) and right-handed; the whiteboard is y up (z forward,
/// x left). This is a pure rotation, so left turns stay left turns. The handedness was checked
/// against a flown test: strafe right, strafe up, fly forward.
pub fn to_board(p: [f64; 3]) -> [f64; 3] {
    [-p[0], p[2], p[1]]
}

/// The ship's attitude as a whiteboard quaternion `[x, y, z, w]` (nose +z, canopy +y).
///
/// `view` is the read-out's pitch, roll and yaw in degrees. The game builds the view from them as
/// yaw about up, then roll about forward, then pitch about right, which a flown test confirmed:
/// a yaw kept the up axis to 0.4 degrees, a pitch kept the right axis, a roll kept the nose to 1.7.
/// `turn` is how far the body the positions are measured against has turned, in radians.
pub fn attitude(view: [f64; 3], turn: f64) -> [f64; 4] {
    let [pitch, roll, yaw] = view.map(f64::to_radians);
    let ((sp, cp), (sr, cr), (sy, cy)) = (pitch.sin_cos(), roll.sin_cos(), (yaw - turn).sin_cos());
    // Columns of Rz(yaw) * Ry(roll) * Rx(pitch): where the ship's right, forward and up point, in game axes.
    let right = [cy * cr, sy * cr, -sr];
    let forward = [cy * sr * sp - sy * cp, sy * sr * sp + cy * cp, cr * sp];
    let up = [cy * sr * cp + sy * sp, sy * sr * cp - cy * sp, cr * cp];
    // The same three as the whiteboard's left, up and nose.
    let (x, y, z) = (to_board(right.map(|v| -v)), to_board(up), to_board(forward));
    let m = [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]];
    let trace = m[0][0] + m[1][1] + m[2][2];
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s, s / 4.0]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
        [s / 4.0, (m[0][1] + m[1][0]) / s, (m[0][2] + m[2][0]) / s, (m[2][1] - m[1][2]) / s]
    } else if m[1][1] > m[2][2] {
        let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
        [(m[0][1] + m[1][0]) / s, s / 4.0, (m[1][2] + m[2][1]) / s, (m[0][2] - m[2][0]) / s]
    } else {
        let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
        [(m[0][2] + m[2][0]) / s, (m[1][2] + m[2][1]) / s, s / 4.0, (m[1][0] - m[0][1]) / s]
    }
}

/// A vector turned by a quaternion `[x, y, z, w]`.
pub fn turned(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let u = [q[0], q[1], q[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let t = cross(u, v).map(|c| 2.0 * c);
    let c = cross(u, t);
    [v[0] + q[3] * t[0] + c[0], v[1] + q[3] * t[1] + c[1], v[2] + q[3] * t[2] + c[2]]
}

/// Degrees between two attitudes.
pub fn apart(a: [f64; 4], b: [f64; 4]) -> f64 {
    let dot: f64 = (0..4).map(|k| a[k] * b[k]).sum();
    (2.0 * dot.abs().min(1.0).acos()).to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9)
    }

    #[test]
    fn axes_are_a_rotation() {
        let (x, y, z) = (to_board([1.0, 0.0, 0.0]), to_board([0.0, 1.0, 0.0]), to_board([0.0, 0.0, 1.0]));
        // x cross y must equal z after the change of axes, or the scene would be mirrored.
        let cross = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
        assert_eq!(cross, z);
        assert_eq!(z, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn level_flight_along_the_games_forward() {
        let q = attitude([0.0, 0.0, 0.0], 0.0);
        assert!(near(turned(q, [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]));
        assert!(near(turned(q, [0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]));
    }

    #[test]
    fn pitch_roll_and_yaw_turn_the_right_way() {
        // Pitch up lifts the nose.
        assert!(turned(attitude([30.0, 0.0, 0.0], 0.0), [0.0, 0.0, 1.0])[1] > 0.49);
        // Yaw is anticlockwise from above in the game, so a negative yaw swings the nose right, which is -x on the board.
        assert!(turned(attitude([0.0, 0.0, -90.0], 0.0), [0.0, 0.0, 1.0])[0] < -0.99);
        // Roll right drops the right wing: the canopy leans right.
        assert!(turned(attitude([0.0, 90.0, 0.0], 0.0), [0.0, 1.0, 0.0])[0] < -0.99);
        // A body that has turned as far as the ship has yawed leaves the ship facing forward in its space.
        assert!(near(turned(attitude([0.0, 0.0, 40.0], 40f64.to_radians()), [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]));
    }

    /// The flown test: the read-out before and after a yaw right, a pitch up and a roll right.
    #[test]
    fn the_flown_test() {
        let q: Vec<[f64; 4]> = [[-29.0, 12.0, -105.0], [-17.0, -27.0, 178.0], [10.0, -27.0, 178.0], [18.0, 60.0, -160.0]]
            .map(|v| attitude(v, 0.3))
            .to_vec();
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let (left, up, nose) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        // Yaw right: the canopy stays put and the nose swings to where the right wing was.
        assert!(dot(turned(q[0], up), turned(q[1], up)) > 0.999);
        assert!(dot(turned(q[1], nose), turned(q[0], left)) < -0.95);
        // Pitch up: the wings stay put and the nose rises toward where the canopy was.
        assert!(dot(turned(q[1], left), turned(q[2], left)) > 0.999);
        assert!(dot(turned(q[2], nose), turned(q[1], up)) > 0.4);
        // Roll right: the nose stays put and the canopy leans to where the right wing was.
        assert!(dot(turned(q[2], nose), turned(q[3], nose)) > 0.999);
        assert!(dot(turned(q[3], up), turned(q[2], left)) < -0.95);
    }
}
