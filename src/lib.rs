//! BlightVeil flight recorder: the parts that do not depend on Windows.
//!
//! The recorder watches the game's own on-screen position read-out and writes the pilot's
//! flight as a recorded flight file for Pilot Development (docs/timeline-format.md).
//! It never touches the game: it only looks at the picture, the way a streaming tool does.

pub mod glyphs;
pub mod reader;
pub mod readout;
pub mod session;
pub mod spin;
pub mod tall;
pub mod timeline;
pub mod update;
