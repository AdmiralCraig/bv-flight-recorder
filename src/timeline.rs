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
            ships: vec![ShipTrack { name: name.into(), hull: hull.into(), team: team.into(), lost, samples }],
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
    ("wolf", "Wolf"),
    ("meteor", "Meteor"),
    ("m80", "M80"),
    ("mantis", "Mantis"),
    ("perseus", "Perseus"),
    ("polaris", "Polaris"),
    ("idris", "Idris"),
];
