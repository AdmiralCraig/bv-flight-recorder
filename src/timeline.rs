//! The recorded flight file, as described in docs/timeline-format.md.

use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

pub const FORMAT: &str = "bvpd-timeline";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub format: String,
    pub version: u32,
    /// `utc` when sample times are Unix seconds, so files from several pilots line up by the clock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock: Option<String>,
    /// The game's name for the space the positions are measured in. Files only line up within one zone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    pub ships: Vec<ShipTrack>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShipTrack {
    pub name: String,
    pub hull: String,
    /// `blue` or `red`.
    pub team: String,
    /// The guns the ship carries, one of [`GUNS`]. The replay needs the speed of their bolts to work out
    /// where the pilot had to aim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun: Option<String>,
    /// When the ship was lost (destroyed, or the pilot left it), on the samples' clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<f64>,
    pub samples: Vec<Sample>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Seconds.
    pub t: f64,
    /// Metres, y up.
    pub p: [f64; 3],
    /// Attitude as a quaternion `[x, y, z, w]` (nose +z, canopy +y). Absent when the read-out gave
    /// none: the whiteboard then points the nose along the travel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub q: Option<[f64; 4]>,
}

impl Timeline {
    pub fn single(name: &str, hull: &str, team: &str, zone: Option<String>, samples: Vec<Sample>, lost: Option<f64>) -> Self {
        Timeline {
            format: FORMAT.into(),
            version: 1,
            clock: Some("utc".into()),
            zone,
            ships: vec![ShipTrack { name: name.into(), hull: hull.into(), team: team.into(), gun: None, lost, samples }],
        }
    }

    /// Write through a temporary file so a crash mid-write never leaves half a recording.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("json.part");
        fs::write(&tmp, serde_json::to_vec(self).map_err(io::Error::other)?)?;
        fs::rename(&tmp, path)
    }
}

/// Hulls the whiteboard can draw, as `(id, label)`.
pub const HULLS: &[(&str, &str)] = &[
    ("gladius", "Gladius"),
    ("arrow", "Arrow"),
    ("hornet", "Hornet"),
    ("buccaneer", "Buccaneer"),
    ("wolf", "L-21 Wolf"),
    ("wolf22", "L-22 Alpha Wolf"),
    ("meteor", "Meteor"),
    ("m80", "M80"),
    ("mantis", "Mantis"),
    ("perseus", "Perseus"),
    ("polaris", "Polaris"),
    ("idris", "Idris"),
];

/// Guns the whiteboard knows the bolt speed of, by family, as `(id, label)`.
pub const GUNS: &[(&str, &str)] = &[
    ("panther", "CF Repeaters"),
    ("ndb", "NDBs"),
    ("m5a", "M Cannons"),
    ("relentless", "Relentless Gatlings"),
    ("axiom", "Axiom Repeaters"),
];

/// The guns a hull can carry, the one it leaves the factory with first. The Wolves' guns are built in:
/// either Wolf takes the other's, and neither they nor any other hull can swap with the rest.
pub fn guns_for(hull: &str) -> &'static [&'static str] {
    match hull {
        "wolf" => &["relentless", "axiom"],
        "wolf22" => &["axiom", "relentless"],
        _ => &["panther", "ndb", "m5a"],
    }
}

/// The gun to record for a hull: the one picked if the hull can carry it, else the hull's own.
pub fn gun_of(hull: &str, picked: &str) -> &'static str {
    let fits = guns_for(hull);
    fits.iter().find(|g| **g == picked).unwrap_or(&fits[0])
}

/// What each hull is called inside the game's own name for the ship, such as `ANVL_Arrow_200000004073`.
const HULL_WORDS: &[(&str, &str)] = &[
    ("gladius", "gladius"),
    ("arrow", "arrow"),
    ("hornet", "hornet"),
    ("buccaneer", "buccaneer"),
    ("wolf", "wolf"),
    ("wolf22", "alphawolf"),
    ("meteor", "meteor"),
    ("m80", "m80"),
    ("mantis", "mantis"),
    ("perseus", "perseus"),
    ("polaris", "polaris"),
    ("idris", "idris"),
];

/// The hull a ship's name in the read-out stands for, if it is one the whiteboard can draw.
///
/// The name comes from a picture, so a letter may be missing (`?`). One missing letter in the
/// hull's word is allowed, as long as only one hull fits.
pub fn hull_of(ship: &str) -> Option<&'static str> {
    let name: Vec<char> = ship.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == '?').collect();
    let fits = |word: &str| {
        let word: Vec<char> = word.chars().collect();
        name.windows(word.len()).any(|w| {
            let unread = w.iter().filter(|c| **c == '?').count();
            unread <= 1 && w.iter().zip(&word).all(|(a, b)| a == b || *a == '?')
        })
    };
    let mut found: Vec<&str> = HULL_WORDS.iter().filter(|h| fits(h.1)).map(|h| h.0).collect();
    // An Alpha Wolf's name holds the plain Wolf's word too.
    if found.contains(&"wolf22") {
        found.retain(|h| *h != "wolf");
    }
    (found.len() == 1).then(|| found[0])
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_hull_only_takes_its_own_guns() {
        assert_eq!(gun_of("wolf", "panther"), "relentless");
        assert_eq!(gun_of("wolf", "axiom"), "axiom");
        assert_eq!(gun_of("wolf22", "ndb"), "axiom");
        assert_eq!(gun_of("gladius", "axiom"), "panther");
        assert_eq!(gun_of("gladius", "ndb"), "ndb");
    }

    use super::*;

    #[test]
    fn every_hull_has_a_word() {
        for (id, _) in HULLS {
            assert!(HULL_WORDS.iter().any(|h| h.0 == *id), "{id}");
        }
    }

    #[test]
    fn hulls_from_ship_names() {
        assert_eq!(hull_of("ANVL Arrow 200000004073"), Some("arrow"));
        assert_eq!(hull_of("AEGS_Gladius_Valiant_9772"), Some("gladius"));
        assert_eq!(hull_of("ANVL Hornet F7A Mk2 200000442745"), Some("hornet"));
        assert_eq!(hull_of("KRIG L22 AlphaWolf 1"), Some("wolf22"));
        assert_eq!(hull_of("KRIG_L22_Alpha?olf_200000444422"), Some("wolf22"));
        assert_eq!(hull_of("KRIG L21 Wolf 7"), Some("wolf"));
        assert_eq!(hull_of("AEGS Idris P 5"), Some("idris"));
        // Letters the reader could not make out.
        assert_eq!(hull_of("??VL Arrow 200000004073"), Some("arrow"));
        assert_eq!(hull_of("RSI ?eteor 977248627190"), Some("meteor"));
        assert_eq!(hull_of("DRA? ?uccaneer 12"), Some("buccaneer"));
        assert_eq!(hull_of("?RIG L21 ?olf 3"), Some("wolf"));
        // Too little read, or a ship the whiteboard does not have.
        assert_eq!(hull_of("RSI ??teor 1"), None);
        assert_eq!(hull_of("AEGS Sabre 200000000001"), None);
        assert_eq!(hull_of(""), None);
    }
}
