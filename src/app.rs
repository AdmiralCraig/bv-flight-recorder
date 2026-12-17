//! The Windows program: watch the game window, record while asked to, show a small status window.

use std::error::Error;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fs, thread};

use bv_recorder::reader::{Frame, Reader};
use bv_recorder::readout::Readout;
use bv_recorder::session::{Session, file_name, stamp};
use bv_recorder::timeline::{GUNS, HULLS, gun_of, guns_for, hull_of};
use bv_recorder::update::{LATEST, RELEASES, newer};
use eframe::egui;
use serde::{Deserialize, Serialize};
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::encoder::ImageFormat;
use windows_capture::graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl};
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, MinimumUpdateIntervalSettings,
    SecondaryWindowSettings, Settings,
};
use windows_capture::monitor::Monitor;
use windows_capture::window::Window;

/// The game window's title and its window class. Either one identifies it.
const GAME_TITLE: &str = "Star Citizen";
const GAME_CLASS: &str = "CryENGINE";
/// How often the picture is looked at while recording.
const SAMPLE_EVERY: Duration = Duration::from_millis(100);
/// A capture that was giving pictures and then gives none for this long is started again.
const STALL: Duration = Duration::from_secs(5);
/// How long a recording may run without a position before the pilot is told.
const BLIND: Duration = Duration::from_secs(5);
/// How long a recording goes without a position before a picture of the game is kept to show why.
const BLIND_FOR: Duration = Duration::from_secs(1);
/// The most such pictures kept in one recording.
const BLIND_FRAMES: u32 = 6;

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Prefs {
    pilot: String,
    hull: String,
    /// `blue` or `red`: which side this pilot flies for, so replays know who shoots at whom.
    #[serde(default = "blue")]
    team: String,
    /// One of [`GUNS`]: what the ship fires, so replays know where the pilot had to aim.
    #[serde(default = "panther")]
    gun: String,
}

fn blue() -> String {
    "blue".into()
}

fn panther() -> String {
    "panther".into()
}

struct Shared {
    prefs: Prefs,
    session: Option<Session>,
    /// The game window is being watched.
    game: bool,
    /// A reader that can actually read is installed.
    reader: bool,
    last_fix: Option<Instant>,
    /// The hull last read from the game's own name for the ship, so the choice is only made for the pilot once a ship.
    seen_hull: Option<&'static str>,
    want_frame: bool,
    /// Pictures kept in this recording because the read-out could not be read.
    blind_frames: u32,
    /// Titles of the windows that are open, for picking the game by hand when it is not found.
    titles: Vec<String>,
    /// A window title picked by hand.
    pick: Option<String>,
    /// The picked window changed: drop the running capture and start again.
    restart: bool,
    /// Pictures received since the capture started.
    frames: u64,
    /// What is being watched, in words.
    source: String,
    /// The last capture failure. Stays on show, because the note line is overwritten by everything else.
    trouble: String,
    note: String,
    home: PathBuf,
    /// A newer release than this one, once GitHub has been asked.
    update: Option<String>,
}

type Hub = Arc<Mutex<Shared>>;

fn lock(hub: &Hub) -> MutexGuard<'_, Shared> {
    hub.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn Beep(freq: u32, millis: u32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetClassNameW(window: *mut std::ffi::c_void, name: *mut u16, max: i32) -> i32;
}

/// The window's class name. Asks the window, never the program behind it.
fn class_of(window: &Window) -> String {
    let mut name = [0u16; 256];
    let n = unsafe { GetClassNameW(window.as_raw_hwnd(), name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(sound: *const u8, module: *mut std::ffi::c_void, flags: u32) -> i32;
}

static STARTED: &[u8] = include_bytes!("../assets/started.wav");
static STOPPED: &[u8] = include_bytes!("../assets/stopped.wav");
static LOST: &[u8] = include_bytes!("../assets/lost.wav");
static NO_TELEMETRY: &[u8] = include_bytes!("../assets/no_telemetry.wav");
static ERROR: &[u8] = include_bytes!("../assets/error.wav");

/// Say it, without waiting for the end. The tones are for a machine that will not play the clip.
fn say(clip: &'static [u8], tones: &'static [u32]) {
    // Played from memory, in the background, with no stand-in sound if it fails.
    const FROM_MEMORY_ASYNC_NO_DEFAULT: u32 = 0x4 | 0x1 | 0x2;
    if unsafe { PlaySoundW(clip.as_ptr(), std::ptr::null_mut(), FROM_MEMORY_ASYNC_NO_DEFAULT) } == 0 {
        beep(tones);
    }
}

fn beep(tones: &'static [u32]) {
    thread::spawn(move || {
        for &f in tones {
            unsafe { Beep(f, 90) };
        }
    });
}

/// Start a recording, or stop the running one and write its file.
fn toggle(hub: &Hub) {
    let started = {
        let mut s = lock(hub);
        switch(&mut s, false);
        s.session.as_ref().map(|x| x.started)
    };
    // A recording that sees no position is a wasted flight, so say so while there is time to fix it.
    if let Some(started) = started {
        let (hub, began) = (hub.clone(), Instant::now());
        thread::spawn(move || {
            thread::sleep(BLIND);
            let mut s = lock(&hub);
            let same = s.session.as_ref().is_some_and(|x| x.started == started);
            if same && !s.last_fix.is_some_and(|t| t >= began) {
                s.note = "No position is being read. Type r_DisplayInfo 3 in the game console.".into();
                say(NO_TELEMETRY, &[440, 440, 440]);
            }
        });
    }
}

/// `lost` is the recording ending itself because the ship is gone.
fn switch(s: &mut Shared, lost: bool) {
    match s.session.take() {
        None => {
            s.session = Some(Session::new(now()));
            s.blind_frames = 0;
            s.note = "Recording.".into();
            say(STARTED, &[880, 1320]);
        }
        Some(done) => {
            if done.len() < 2 {
                s.note = "Nothing saved: no position was read while recording.".into();
                say(ERROR, &[330, 220]);
                return;
            }
            let dir = s.home.join("recordings");
            let path = dir.join(file_name(&s.prefs.pilot, done.started));
            let name = if s.prefs.pilot.trim().is_empty() { "Pilot" } else { s.prefs.pilot.trim() };
            let mut timeline = done.timeline(name, &s.prefs.hull, &s.prefs.team);
            for ship in &mut timeline.ships {
                ship.gun = Some(gun_of(&ship.hull, &s.prefs.gun).to_string());
            }
            let nose = if timeline.ships[0].samples.iter().any(|x| x.q.is_some()) {
                "with nose direction"
            } else {
                "without nose direction, which could not be worked out"
            };
            let saved = fs::create_dir_all(&dir).and_then(|_| timeline.save(&path));
            match &saved {
                Ok(()) if lost => say(LOST, &[1320, 880, 660]),
                Ok(()) => say(STOPPED, &[1320, 880]),
                Err(_) => say(ERROR, &[330, 220]),
            }
            let lost = if done.lost.is_some() { ", ending with the ship lost," } else { "" };
            let blind = match s.blind_frames {
                0 => String::new(),
                n => format!(" The read-out was lost {n} time(s): a picture of each is in the frames folder."),
            };
            s.note = match saved {
                Ok(()) => format!("Saved {} fixes {nose}{lost} to {}.{blind}", done.len(), path.display()),
                Err(e) => format!("Could not save the recording: {e}"),
            };
        }
    }
}

/// Receives each picture of the game window.
struct Watcher {
    hub: Hub,
    reader: Box<dyn Reader>,
    scratch: Vec<u8>,
    /// When a picture was last read, to keep to the sampling rate where Windows cannot do it for us.
    looked: Instant,
    /// The clock time of the first picture and Windows' own stamp on it, in ten-millionths of a second.
    anchor: Option<(f64, i64)>,
    /// Since when no position has been read in this recording, and whether a picture of that gap is already kept.
    blind: Option<(Instant, bool)>,
}

impl GraphicsCaptureApiHandler for Watcher {
    type Flags = Hub;
    type Error = Box<dyn Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let reader: Box<dyn Reader> = Box::new(Readout::new());
        {
            let mut s = lock(&ctx.flags);
            s.game = true;
            s.frames = 0;
            s.reader = reader.ready();
        }
        Ok(Watcher { hub: ctx.flags, reader, scratch: Vec::new(), looked: Instant::now(), anchor: None, blind: None })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut windows_capture::frame::Frame,
        _control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let (want_frame, recording, home) = {
            let mut s = lock(&self.hub);
            s.frames += 1;
            (std::mem::take(&mut s.want_frame), s.session.is_some(), s.home.clone())
        };
        if want_frame {
            let dir = home.join("frames");
            let path = dir.join(format!("frame_{}.png", stamp(now())));
            let saved = fs::create_dir_all(&dir)
                .map_err(|e| e.to_string())
                .and_then(|_| frame.save_as_image(&path, ImageFormat::Png).map_err(|e| e.to_string()));
            if saved.is_err() {
                say(ERROR, &[330, 220]);
            }
            lock(&self.hub).note = match saved {
                Ok(()) => format!("Saved {}", path.display()),
                Err(e) => format!("Could not save the frame: {e}"),
            };
        }
        if !recording {
            self.blind = None;
            return Ok(());
        }
        if self.looked.elapsed() < SAMPLE_EVERY.mul_f32(0.8) {
            return Ok(());
        }
        self.looked = Instant::now();
        // Windows stamps each picture when it was drawn, which is steadier than the moment it reaches us.
        // Its stamps count from an arbitrary start, so the first one is tied to the clock.
        let at = match frame.timestamp() {
            Ok(stamp) => {
                let (clock, first) = *self.anchor.get_or_insert((now(), stamp.Duration));
                clock + (stamp.Duration - first) as f64 / 1e7
            }
            Err(_) => now(),
        };
        let fix = {
            let buffer = frame.buffer()?;
            let (width, height) = (buffer.width(), buffer.height());
            let rgba = buffer.as_nopadding_buffer(&mut self.scratch);
            self.reader.read(&Frame { rgba, width, height })
        };
        let mut s = lock(&self.hub);
        // Blind is a picture with no position in it, or one whose position had to be thrown away.
        let mut missed = fix.is_none();
        if let Some(fix) = &fix {
            s.last_fix = Some(Instant::now());
            // The read-out names the ship, so the pilot does not have to. Set once a ship, so a choice made by hand after that stands.
            if let Some(hull) = fix.ship.as_deref().and_then(hull_of).filter(|h| s.seen_hull != Some(*h)) {
                s.seen_hull = Some(hull);
                s.prefs.hull = hull.into();
            }
            if let Some(session) = s.session.as_mut() {
                let dropped = session.dropped;
                session.push(at, fix);
                missed = session.dropped != dropped;
            }
        }
        // A pilot whose ship is gone has other things on their mind than the stop button.
        if s.session.as_ref().is_some_and(|x| x.over(at)) {
            switch(&mut s, true);
            s.note = format!("Ship lost, so the recording ended itself. {}", s.note);
        }
        // A gap in a recording cannot be explained afterwards, so keep one picture of each long one to show
        // what could not be read. Only a few a recording: each is a whole screen.
        if !missed {
            self.blind = None;
            return Ok(());
        }
        let (since, kept) = *self.blind.get_or_insert((Instant::now(), false));
        if kept || since.elapsed() < BLIND_FOR || s.session.is_none() || s.blind_frames >= BLIND_FRAMES {
            return Ok(());
        }
        self.blind = Some((since, true));
        let dir = s.home.join("frames");
        drop(s);
        let path = dir.join(format!("lost_{}.png", stamp(now())));
        if fs::create_dir_all(&dir).is_ok() && frame.save_as_image(&path, ImageFormat::Png).is_ok() {
            lock(&self.hub).blind_frames += 1;
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        lock(&self.hub).game = false;
        Ok(())
    }
}

fn settings<T: TryInto<windows_capture::settings::GraphicsCaptureItemType>>(item: T, hub: &Hub) -> Settings<Hub, T> {
    // Older versions of Windows lack some of these options, and asking for one that is missing stops
    // the capture from starting at all. Ask only for what this machine has.
    let has = |check: fn() -> Result<bool, windows_capture::graphics_capture_api::Error>| check().unwrap_or(false);
    Settings::new(
        item,
        if has(GraphicsCaptureApi::is_cursor_settings_supported) { CursorCaptureSettings::WithoutCursor } else { CursorCaptureSettings::Default },
        if has(GraphicsCaptureApi::is_border_settings_supported) { DrawBorderSettings::WithoutBorder } else { DrawBorderSettings::Default },
        SecondaryWindowSettings::Default,
        if has(GraphicsCaptureApi::is_minimum_update_interval_supported) {
            MinimumUpdateIntervalSettings::Custom(SAMPLE_EVERY)
        } else {
            MinimumUpdateIntervalSettings::Default
        },
        DirtyRegionSettings::Default,
        ColorFormat::Rgba8,
        hub.clone(),
    )
}

/// Every window title, and the game window: the one picked by hand, or the largest that looks like
/// the game. The launch picture is a small window of its own with the same title, so size decides.
/// Only titles and classes are looked at. The game's process is never opened.
fn find(pick: &Option<String>) -> (Vec<String>, Option<Window>) {
    let all = Window::enumerate().unwrap_or_default();
    let titles = all.iter().filter_map(|w| w.title().ok()).filter(|t| !t.trim().is_empty()).collect();
    let game = all
        .into_iter()
        .filter(|w| {
            let title = w.title().unwrap_or_default();
            match pick {
                Some(p) => &title == p,
                None => title.trim() == GAME_TITLE || class_of(w) == GAME_CLASS,
            }
        })
        .max_by_key(|w| w.width().unwrap_or(0).max(0) as i64 * w.height().unwrap_or(0).max(0) as i64);
    (titles, game)
}

enum Ended {
    /// The window closed or the capture failed.
    Over,
    /// The pictures stopped, or the game now has a different window.
    Moved,
    /// Another window was picked by hand.
    Repick,
    /// The capture ran but no picture ever came.
    Silent,
}

/// Watch one thing until it ends. `window` is the game window this is for, and `patience` is how
/// long to wait for the first picture.
fn capture<T>(item: T, window: Window, hub: &Hub, patience: Option<Duration>) -> Ended
where
    T: TryInto<windows_capture::settings::GraphicsCaptureItemType> + Send + 'static,
{
    let control = match Watcher::start_free_threaded(settings(item, hub)) {
        Ok(c) => c,
        Err(e) => {
            let mut s = lock(hub);
            s.note = format!("Could not watch the game: {e}");
            s.trouble = s.note.clone();
            return Ended::Over;
        }
    };
    let began = Instant::now();
    let size = (window.width().unwrap_or(0), window.height().unwrap_or(0));
    let mut last = (0, Instant::now());
    let mut checked = Instant::now();
    let ended = loop {
        thread::sleep(Duration::from_millis(300));
        if control.is_finished() {
            break Ended::Over;
        }
        let pick = {
            let mut s = lock(hub);
            if std::mem::take(&mut s.restart) {
                break Ended::Repick;
            }
            if s.frames == 0 && patience.is_some_and(|p| began.elapsed() > p) {
                break Ended::Silent;
            }
            if s.frames != last.0 {
                last = (s.frames, Instant::now());
            }
            s.pick.clone()
        };
        if last.0 > 0 && last.1.elapsed() > STALL {
            break Ended::Moved;
        }
        // The game swaps its launch picture for the real window without closing the first one.
        if checked.elapsed() > Duration::from_secs(2) {
            checked = Instant::now();
            if find(&pick).1 != Some(window) {
                break Ended::Moved;
            }
            // The same window grown to full size still sends pictures of the size it started at.
            if (window.width().unwrap_or(0), window.height().unwrap_or(0)) != size {
                break Ended::Moved;
            }
        }
    };
    if let Err(e) = control.stop() {
        let mut s = lock(hub);
        s.note = format!("The capture stopped: {e}");
        s.trouble = s.note.clone();
    }
    lock(hub).game = false;
    ended
}

/// Find the game window and keep a capture running on it for as long as the recorder is open.
fn watch(hub: Hub) {
    thread::spawn(move || {
        loop {
            let pick = {
                let mut s = lock(&hub);
                s.restart = false;
                s.pick.clone()
            };
            let (titles, game) = find(&pick);
            lock(&hub).titles = titles;
            if let Some(window) = game {
                let screen: Option<Monitor> = window.monitor();
                let name = format!("\"{}\", {} by {}", window.title().unwrap_or_default(), window.width().unwrap_or(0), window.height().unwrap_or(0));
                lock(&hub).source = format!("window {name}");
                let mut ended = capture(window, window, &hub, Some(Duration::from_secs(4)));
                // A game in exclusive full screen gives no picture through its window. Its screen does.
                if let (Ended::Silent, Some(screen)) = (&ended, screen) {
                    lock(&hub).source = format!("whole screen, because window {name} gave no picture");
                    ended = capture(screen, window, &hub, None);
                }
                if matches!(ended, Ended::Repick | Ended::Moved) {
                    continue;
                }
            } else {
                lock(&hub).source.clear();
            }
            // Wake early when another window is picked.
            for _ in 0..10 {
                thread::sleep(Duration::from_millis(300));
                if lock(&hub).restart {
                    break;
                }
            }
        }
    });
}

// BlightVeil style guide colours, the same ones the whiteboard uses.
const DEEP: egui::Color32 = egui::Color32::from_rgb(0x0b, 0x0d, 0x11);
const INK: egui::Color32 = egui::Color32::from_rgb(0x11, 0x13, 0x18);
const FIELD: egui::Color32 = egui::Color32::from_rgb(0x18, 0x1b, 0x22);
const LINE: egui::Color32 = egui::Color32::from_rgb(0x26, 0x2a, 0x33);
const MINT: egui::Color32 = egui::Color32::from_rgb(0xb7, 0xdf, 0xd9);
const VEIL: egui::Color32 = egui::Color32::from_rgb(0xa0, 0x17, 0x3e);
const SIGNAL: egui::Color32 = egui::Color32::from_rgb(0xc2, 0x1e, 0x4d);
const PAPER: egui::Color32 = egui::Color32::from_rgb(0xe8, 0xe8, 0xe1);
const MUTED: egui::Color32 = egui::Color32::from_rgb(0x92, 0x97, 0x9e);

/// The BlightVeil word mark and symbol, as plain pixels (four bytes each) so no picture decoder is needed.
const LOCKUP: (&[u8], [usize; 2]) = (include_bytes!("../assets/lockup.rgba"), [130, 56]);
const SYMBOL: (&[u8], u32) = (include_bytes!("../assets/symbol.rgba"), 64);

fn theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = DEEP;
    v.window_fill = INK;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = INK;
    v.override_text_color = Some(PAPER);
    v.weak_text_color = Some(MUTED);
    v.hyperlink_color = MINT;
    v.selection.bg_fill = VEIL;
    v.selection.stroke = egui::Stroke::new(1.0, PAPER);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, LINE);
    for (w, edge) in [(&mut v.widgets.inactive, LINE), (&mut v.widgets.hovered, MINT), (&mut v.widgets.active, MINT), (&mut v.widgets.open, MINT)] {
        w.bg_fill = FIELD;
        w.weak_bg_fill = FIELD;
        w.bg_stroke = egui::Stroke::new(1.0, edge);
    }
    ctx.set_visuals(v);
}

struct App {
    hub: Hub,
    saved: Prefs,
    lockup: egui::TextureHandle,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let mut s = lock(&self.hub);
        let (mut do_toggle, mut do_frame, mut do_open) = (false, false, false);
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Image::from_texture(&self.lockup).fit_to_exact_size(egui::vec2(65.0, 28.0)));
                ui.label(egui::RichText::new("FLIGHT RECORDER").color(MINT).strong().size(16.0));
            });
            ui.add_space(8.0);
            egui::Grid::new("prefs").num_columns(2).show(ui, |ui| {
                ui.label("Pilot name");
                ui.add_enabled(s.session.is_none(), egui::TextEdit::singleline(&mut s.prefs.pilot).char_limit(24));
                ui.end_row();
                ui.label("Ship");
                let label = HULLS.iter().find(|h| h.0 == s.prefs.hull).map_or("Gladius", |h| h.1);
                egui::ComboBox::from_id_salt("hull").selected_text(label).show_ui(ui, |ui| {
                    for (id, name) in HULLS {
                        ui.selectable_value(&mut s.prefs.hull, id.to_string(), *name);
                    }
                });
                ui.end_row();
                ui.label("");
                ui.weak("Set from the game when a recording starts.");
                ui.end_row();
                ui.label("Guns");
                // Only the guns this hull can carry are offered, and a pick that no longer fits gives way.
                let fits = guns_for(&s.prefs.hull);
                if !fits.contains(&s.prefs.gun.as_str()) {
                    s.prefs.gun = fits[0].to_string();
                }
                let name = |id: &str| GUNS.iter().find(|g| g.0 == id).map_or("", |g| g.1);
                egui::ComboBox::from_id_salt("gun").selected_text(name(&s.prefs.gun)).show_ui(ui, |ui| {
                    for id in fits {
                        ui.selectable_value(&mut s.prefs.gun, id.to_string(), name(id));
                    }
                });
                ui.end_row();
                ui.label("Team");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut s.prefs.team, "blue".to_string(), "Blue");
                    ui.selectable_value(&mut s.prefs.team, "red".to_string(), "Red");
                });
                ui.end_row();
            });
            ui.separator();
            ui.label(if s.game { "Game: found" } else { "Game: not found" });
            if !s.source.is_empty() {
                ui.weak(format!("Watching {}", s.source));
                ui.weak(format!("Pictures received: {}", s.frames));
            }
            if !s.trouble.is_empty() && s.frames == 0 {
                ui.colored_label(SIGNAL, &s.trouble);
            }
            let before = s.pick.clone();
            let shown = s.pick.clone().unwrap_or_else(|| "Find the game automatically".into());
            let titles = s.titles.clone();
            egui::ComboBox::from_id_salt("pick").width(330.0).selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut s.pick, None, "Find the game automatically");
                for t in titles {
                    ui.selectable_value(&mut s.pick, Some(t.clone()), t);
                }
            });
            if s.pick != before {
                s.restart = true;
            }
            let seen = s.last_fix.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
            ui.label(if !s.reader {
                "Position: this build cannot read the position yet"
            } else if seen {
                "Position: reading"
            } else if s.session.is_some() {
                "Position: not visible. Type r_DisplayInfo 3 in the game console."
            } else {
                "Position: checked while recording"
            });
            ui.add_space(6.0);
            let button = match &s.session {
                Some(session) => format!("Stop recording ({} fixes)", session.len()),
                None => "Start recording".into(),
            };
            // Red while a recording is running.
            let fill = if s.session.is_some() { VEIL } else { FIELD };
            do_toggle = ui.add(egui::Button::new(button).fill(fill)).clicked();
            do_frame = ui.add_enabled(s.game, egui::Button::new("Save a test frame")).clicked();
            do_open = ui.button("Open the recorder folder").clicked();
            ui.add_space(6.0);
            ui.label(&s.note);
            ui.add_space(6.0);
            match s.update.clone() {
                Some(version) => {
                    ui.horizontal(|ui| {
                        ui.colored_label(MINT, format!("Version {version} is out. You have {}.", env!("CARGO_PKG_VERSION")));
                        if ui.button("Get it").clicked() {
                            // Windows opens a web address handed to it in the pilot's own browser. The window
                            // toolkit's way of doing this is not in this build, and did nothing.
                            if std::process::Command::new("explorer").arg(RELEASES).spawn().is_err() {
                                ui.ctx().copy_text(RELEASES.into());
                                s.note = format!("Could not open the browser. The address is copied: {RELEASES}");
                            }
                        }
                    });
                }
                None => {
                    ui.weak(format!("Version {}", env!("CARGO_PKG_VERSION")));
                }
            }
        });
        if do_frame {
            s.want_frame = true;
        }
        if s.prefs != self.saved {
            self.saved = s.prefs.clone();
            if let Ok(json) = serde_json::to_vec_pretty(&self.saved) {
                let _ = fs::write(s.home.join("bv-recorder.json"), json);
            }
        }
        let home = s.home.clone();
        drop(s);
        if do_toggle {
            toggle(&self.hub);
        }
        if do_open {
            let _ = std::process::Command::new("explorer").arg(home).spawn();
        }
    }
}

/// Ask GitHub once what the latest release is called. The only time the recorder uses the network,
/// and nothing about the pilot or the game goes with the question.
fn check_for_update(hub: Hub) {
    thread::spawn(move || {
        let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
        let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(Duration::from_secs(10))).build().into();
        let answer = agent.get(LATEST).header("User-Agent", "bv-flight-recorder").call().and_then(|mut r| r.body_mut().read_to_string());
        if let Some(version) = answer.ok().and_then(|a| newer(&a, env!("CARGO_PKG_VERSION"))) {
            lock(&hub).update = Some(version);
        }
    });
}

pub fn run() -> eframe::Result {
    // Everything the recorder writes goes beside the program, so removing the folder removes it all.
    let home = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("."));
    let prefs = fs::read(home.join("bv-recorder.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Prefs>(&b).ok())
        .filter(|p| HULLS.iter().any(|h| h.0 == p.hull))
        .map(|p| if GUNS.iter().any(|g| g.0 == p.gun) { p } else { Prefs { gun: panther(), ..p } })
        .unwrap_or(Prefs { pilot: String::new(), hull: "gladius".into(), team: blue(), gun: panther() });
    let hub: Hub = Arc::new(Mutex::new(Shared {
        prefs: prefs.clone(),
        session: None,
        game: false,
        reader: false,
        last_fix: None,
        seen_hull: None,
        want_frame: false,
        blind_frames: 0,
        titles: Vec::new(),
        pick: None,
        restart: false,
        frames: 0,
        source: String::new(),
        trouble: String::new(),
        note: "Start recording begins a recording. Press it again to stop.".into(),
        home,
        update: None,
    }));
    watch(hub.clone());
    check_for_update(hub.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([400.0, 520.0])
            .with_resizable(false)
            .with_icon(egui::IconData { rgba: SYMBOL.0.to_vec(), width: SYMBOL.1, height: SYMBOL.1 }),
        ..Default::default()
    };
    eframe::run_native(
        "BlightVeil Flight Recorder",
        options,
        Box::new(move |cc| {
            theme(&cc.egui_ctx);
            let lockup = cc.egui_ctx.load_texture("lockup", egui::ColorImage::from_rgba_unmultiplied(LOCKUP.1, LOCKUP.0), egui::TextureOptions::LINEAR);
            Ok(Box::new(App { hub, saved: prefs, lockup }))
        }),
    )
}
