//! NoPilot core logic. Pure, platform-free, unit-tested on any OS.
//! The Windows shell (hooks, Raw Input, overlay, audio, brightness)
//! lives in the binary and feeds contacts into this state machine.

pub mod now_playing;
pub mod overlay;
pub mod window_map;

/// Which edge slider a contact belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Left edge: brightness.
    Brightness,
    /// Right edge: volume.
    Volume,
}

/// Normalized contact from a Precision TouchPad report.
/// `x` and `y` are 0.0..=1.0 across the pad surface.
#[derive(Debug, Clone, Copy)]
pub struct Contact {
    /// HID contact ID (Digitizer usage 0x51). A Precision TouchPad
    /// report carries several finger slots at once; the ID is the
    /// only thing that tells a continuing slide from a lift+regrab
    /// in a different slot. A new ID always re-anchors relative.
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub tip: bool,
    /// Report time, ms. 0 = unknown (tests). A position teleport
    /// after a real time gap is a regrab; the same jump between
    /// back-to-back reports is a fast continuous slide.
    pub at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// Fraction of pad width that counts as an edge strip (each side).
    pub edge_fraction: f32,
    /// Slider travel multiplier. 1.0 (default) = one full pad
    /// height of travel changes the level by 60 points, never the
    /// full 0..100 range: position on the pad is meaningless, only
    /// relative travel counts, and clutching (lift, regrab, keep
    /// sliding) is how you cover the rest.
    pub sensitivity: f32,
    /// Arm key: true = Copilot key (F23 sequence), false = hold Caps Lock.
    pub arm_copilot: bool,
    /// Now-playing row in the overlay. On by default; off means
    /// the media worker never spawns and the card keeps its
    /// original height.
    pub now_playing: bool,
    /// Center tap play/pause while armed. On by default; off
    /// keeps the row read-only. `now_playing = off` disables
    /// the tap too, whatever this says.
    pub now_playing_tap: bool,
    /// Largest center-tap travel, as a fraction of pad width
    /// (Euclidean, normalized coordinates). A tap that moves
    /// farther is a slide or a flick, never play/pause.
    pub tap_movement: f32,
    /// Center flick next/previous while armed. On by default;
    /// `now_playing = off` disables flicks too.
    pub now_playing_flicks: bool,
    /// Smallest center-flick horizontal travel, fraction of
    /// pad width (about 12 mm on a 120 mm pad). Net travel at
    /// lift, so flicking out and back skips nothing.
    pub flick_distance: f32,
    /// Overlay animations (row fade/slide and ring sweep on
    /// arm, tap ripple). Paint-time only, bounded timers while
    /// armed, nothing repaints while idle. On by default; the
    /// Windows reduced-motion setting overrides it.
    pub animations: bool,
    /// Window map: center dwell opens recent-window tiles,
    /// slide highlights, lift switches. On by default; off
    /// restores the exact pre-map dwell (cancel and lock out).
    pub window_map: bool,
    /// Still center contact this long opens the map, ms.
    /// Tap (<200) and flick (<250) resolve on lift first, so
    /// the dwell only ever claims a deliberate press.
    pub window_map_dwell_ms: u64,
    /// Most tiles shown, clamped 2..=8.
    pub window_map_tiles: usize,
    /// Slide travel per tile, fraction of pad width. Default
    /// 0.075; smaller is faster. Fast swipes are amplified on
    /// top of this (see window_map::slide_gain), slow slides
    /// stay 1:1 so one tile is still pickable.
    pub window_map_slide: f32,
    /// Last-resort Alt key tap before switching, off by
    /// default. Synthetic keys can trigger menus and chords
    /// (Win+Shift is already held for the Copilot key), so
    /// this only exists for a machine where every other
    /// switch rung is refused.
    pub window_map_alt_trick: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            edge_fraction: 0.12,
            sensitivity: 1.0,
            arm_copilot: true,
            now_playing: true,
            now_playing_tap: true,
            tap_movement: 0.03,
            now_playing_flicks: true,
            flick_distance: 0.10,
            animations: true,
            window_map: true,
            window_map_dwell_ms: 300,
            window_map_tiles: 8,
            window_map_slide: window_map::MAP_STEP_X,
            window_map_alt_trick: false,
        }
    }
}

impl Config {
    /// Parse the tiny `key = value` config file. Unknown keys are ignored,
    /// bad values keep defaults. No TOML dependency for three keys.
    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim().trim_matches('"'));
            match key {
                "edge_fraction" => {
                    if let Ok(v) = value.parse::<f32>() {
                        cfg.edge_fraction = v.clamp(0.04, 0.30);
                    }
                }
                "sensitivity" => {
                    if let Ok(v) = value.parse::<f32>() {
                        cfg.sensitivity = v.clamp(0.25, 3.0);
                    }
                }
                "arm_key" => cfg.arm_copilot = value != "caps",
                "now_playing" => cfg.now_playing = !matches!(value, "off" | "false" | "0" | "no"),
                "now_playing_tap" => {
                    cfg.now_playing_tap = !matches!(value, "off" | "false" | "0" | "no")
                }
                "animations" => cfg.animations = !matches!(value, "off" | "false" | "0" | "no"),
                "window_map" => cfg.window_map = !matches!(value, "off" | "false" | "0" | "no"),
                "window_map_dwell_ms" => {
                    if let Ok(v) = value.parse::<u64>() {
                        cfg.window_map_dwell_ms = v.clamp(200, 1000);
                    }
                }
                "window_map_tiles" => {
                    if let Ok(v) = value.parse::<usize>() {
                        cfg.window_map_tiles = v.clamp(2, 8);
                    }
                }
                "window_map_slide" => {
                    if let Ok(v) = value.parse::<f32>() {
                        if v.is_finite() {
                            cfg.window_map_slide = v.clamp(0.04, 0.20);
                        }
                    }
                }
                "window_map_alt_trick" => {
                    cfg.window_map_alt_trick = matches!(value, "on" | "true" | "1" | "yes")
                }
                "tap_movement" => {
                    if let Ok(v) = value.parse::<f32>() {
                        cfg.tap_movement = v.clamp(0.005, 0.10);
                    }
                }
                "now_playing_flicks" => {
                    cfg.now_playing_flicks = !matches!(value, "off" | "false" | "0" | "no")
                }
                "flick_distance" => {
                    if let Ok(v) = value.parse::<f32>() {
                        cfg.flick_distance = v.clamp(0.04, 0.25);
                    }
                }
                _ => {}
            }
        }
        cfg
    }
}

/// Decide which edge a contact starts in. Only the starting position
/// matters; once sliding, the finger may drift inward.
pub fn edge_at(x: f32, cfg: &Config) -> Option<Edge> {
    if x <= cfg.edge_fraction {
        Some(Edge::Brightness)
    } else if x >= 1.0 - cfg.edge_fraction {
        Some(Edge::Volume)
    } else {
        None
    }
}

/// One armed sliding gesture. Incremental relative control: each contact
/// moves the level by the finger travel since the previous contact, so
/// grabbing mid-edge never jumps the level, sliding down then back up
/// continues from where the level is (no restart, no re-anchor), and
/// reversing at the 0/1 clamp responds immediately instead of forcing
/// the finger to retrace the clamped travel first.
#[derive(Debug, Clone, Copy)]
pub struct Slide {
    pub edge: Edge,
    /// Contact ID this slide is bound to. Reports from other IDs
    /// (empty slots, a second finger, a regrab) never move it.
    pub contact_id: u32,
    last_y: f32,
    last_at_ms: u64,
    smooth_y: f32,
    pending_travel: f32,
    pub reanchors: u32,
    level: f32,
    /// Level change applied by the most recent contact (probe trace).
    pub last_delta: f32,
}

/// One full pad height of travel at sensitivity 1.0.
pub const FULL_PAD_TRAVEL: f32 = 0.60;
/// Largest finger travel one contact may apply, in pad heights.
/// Reports arrive far faster than a finger crosses a third of the
/// pad, so anything bigger is a missed lift / regrab at the other
/// end; capping it kills the restart jump instead of applying a
/// near-full-pad delta in one step.
pub const MAX_CONTACT_TRAVEL: f32 = 0.30;
/// A same-ID jump larger than this in one report is a lift+regrab
/// whose lift was missed or whose ID was reused. Re-anchor with
/// zero delta instead of applying a capped restart jump. Real
/// reports arrive many times per pad crossing, so continuous
/// finger travel per report stays well below this.
pub const REANCHOR_TRAVEL: f32 = 0.12;
/// Ignore sub-report jitter until it accumulates into real travel.
pub const JITTER_TRAVEL: f32 = 0.0015;

impl Slide {
    pub fn new(edge: Edge, contact: Contact, current_level: f32) -> Self {
        Self {
            edge,
            contact_id: contact.id,
            last_y: contact.y,
            last_at_ms: contact.at_ms,
            smooth_y: contact.y,
            pending_travel: 0.0,
            reanchors: 0,
            level: current_level.clamp(0.0, 1.0),
            last_delta: 0.0,
        }
    }

    /// Current level without moving.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Advance to the finger's current y. Relative delta only:
    /// the absolute y never maps to a level. Up (smaller y) raises
    /// the level by the travel since the previous contact.
    pub fn update(&mut self, contact: Contact, cfg: &Config) -> f32 {
        let y = contact.y;
        let raw_travel = self.last_y - y;
        let gap_ms = contact.at_ms.saturating_sub(self.last_at_ms);
        self.last_y = y;
        self.last_at_ms = contact.at_ms;
        // Missed lift / reused ID / stale first slot: position
        // teleported. Continuity means zero level change here;
        // travel after the regrab counts from the new anchor.
        if raw_travel.abs() > REANCHOR_TRAVEL && gap_ms >= 50 {
            self.smooth_y = y;
            self.pending_travel = 0.0;
            self.reanchors += 1;
            self.last_delta = 0.0;
            return self.level;
        }
        // Light smoothing kills report jitter without lagging a
        // deliberate slide: large steps pass through mostly raw,
        // tiny steps are averaged, and residual travel accumulates
        // so slow continuous movement is never swallowed.
        let alpha = if raw_travel.abs() > 0.01 { 1.0 } else { 0.55 };
        let previous_smooth = self.smooth_y;
        self.smooth_y += (y - self.smooth_y) * alpha;
        self.pending_travel += previous_smooth - self.smooth_y;
        if self.pending_travel.abs() < JITTER_TRAVEL {
            self.last_delta = 0.0;
            return self.level;
        }
        let travel = self
            .pending_travel
            .clamp(-MAX_CONTACT_TRAVEL, MAX_CONTACT_TRAVEL);
        self.pending_travel = 0.0;
        let delta = travel * FULL_PAD_TRAVEL * cfg.sensitivity;
        let before = self.level;
        self.level = (self.level + delta).clamp(0.0, 1.0);
        self.last_delta = self.level - before;
        self.level
    }
}

/// A center tap must lift strictly under this long. 200-300 ms
/// is a dead zone on purpose: too slow for music, too fast to
/// mean anything else.
pub const TAP_MAX_MS: u64 = 200;
/// A center contact still down at this point is a dwell, not a
/// tap. The dwell is reserved for Window map (place, slide,
/// lift on a tile), so it cancels the tap and locks media out
/// for the rest of that contact.
pub const TAP_DWELL_MS: u64 = 300;
/// A center flick must lift strictly under this long, travel
/// past `flick_distance` net horizontally, and stay at least
/// twice as horizontal as vertical. 250-300 ms is dead zone;
/// at 300 ms the dwell lock above takes the contact.
pub const FLICK_MAX_MS: u64 = 250;

/// One pending center tap. Bound to the contact that started in
/// the center zone; edge contacts never become taps and center
/// contacts never become sliders, so the two systems cannot
/// fight over one finger.
#[derive(Debug, Clone, Copy)]
pub struct CenterTap {
    pub contact_id: u32,
    start_x: f32,
    start_y: f32,
    start_ms: u64,
    last_x: f32,
    last_y: f32,
    /// Peak travel from the start. A tap that wandered out and
    /// came back still moved too far to be a tap.
    peak_travel: f32,
}

impl CenterTap {
    fn track(&mut self, x: f32, y: f32) {
        self.last_x = x;
        self.last_y = y;
        let dx = x - self.start_x;
        let dy = y - self.start_y;
        self.peak_travel = self.peak_travel.max((dx * dx + dy * dy).sqrt());
    }
}

/// One Window map gesture. Created at the dwell, before the
/// shell enumerates: `count` stays 0 until the shell reports
/// the frozen tile list, and a lift in that gap cancels.
/// Highlight starts on the current window so dwell+lift with
/// no slide is a no-op; sliding is relative from the anchor.
#[derive(Debug, Clone, Copy)]
pub struct MapGesture {
    pub contact_id: u32,
    last_x: f32,
    last_y: f32,
    /// Frozen tile count, 0 while enumeration is pending.
    pub count: usize,
    /// Index of the foreground window at open, or >= count
    /// when the foreground window is not in the list (desktop
    /// focused): then no tile is current and any lift switches.
    pub current: usize,
    /// Tile the slide is relative to: current when present,
    /// else the first tile.
    anchor_idx: usize,
    pub highlight: usize,
    last_ms: u64,
    /// Tick enumeration finished (shell clock). A lift
    /// queued during enumeration, or too soon after to have
    /// seen the tiles, never switches.
    opened_ms: u64,
    /// Velocity-gained slide travel from the anchor. Slow
    /// reports add their travel 1:1; fast reports add up to
    /// 2.4x, so a swipe crosses pages while a deliberate
    /// slide still picks one tile. Clamped to the grid so
    /// reversing at an edge responds at once instead of
    /// retracing overshoot, same rule as the sliders.
    eff_dx: f32,
    eff_dy: f32,
    /// Per-tile travel for this gesture, from config at
    /// dwell-open. Frozen with the tiles.
    step_x: f32,
    step_y: f32,
}

impl MapGesture {
    fn track(&mut self, x: f32, y: f32, at_ms: u64) -> usize {
        let raw_dx = x - self.last_x;
        let raw_dy = y - self.last_y;
        // Speed from this report alone. The 10 ms floor keeps
        // batched reports sharing one message timestamp from
        // reading as infinite speed; an unknown clock or a
        // long pause reads as slow and stays precise.
        let gain = if at_ms > 0 && self.last_ms > 0 && at_ms >= self.last_ms {
            let dt_ms = (at_ms - self.last_ms).max(10) as f32;
            let dist = (raw_dx * raw_dx + raw_dy * raw_dy).sqrt();
            window_map::slide_gain(dist / (dt_ms / 1000.0))
        } else {
            1.0
        };
        self.eff_dx += raw_dx * gain;
        self.eff_dy += raw_dy * gain;
        self.last_x = x;
        self.last_y = y;
        if at_ms > 0 {
            self.last_ms = at_ms;
        }
        self.recompute();
        self.highlight
    }

    /// Highlight from accumulated travel, clamped to the
    /// frozen grid. Also clamps the stored travel to the
    /// edge tile centers so edge reversal is immediate.
    fn recompute(&mut self) {
        if self.count == 0 {
            return;
        }
        let cols = window_map::MAP_COLS.min(self.count) as i32;
        let rows = window_map::map_rows(self.count) as i32;
        let anchor_col = (self.anchor_idx % window_map::MAP_COLS) as i32;
        let anchor_row = (self.anchor_idx / window_map::MAP_COLS) as i32;
        self.eff_dx = self.eff_dx.clamp(
            -anchor_col as f32 * self.step_x,
            (cols - 1 - anchor_col) as f32 * self.step_x,
        );
        self.eff_dy = self.eff_dy.clamp(
            -anchor_row as f32 * self.step_y,
            (rows - 1 - anchor_row) as f32 * self.step_y,
        );
        self.highlight = window_map::map_highlight_step(
            self.count,
            self.anchor_idx,
            self.eff_dx,
            self.eff_dy,
            self.step_x,
            self.step_y,
        );
    }
}

/// Arm/disarm state machine. Nothing fires while disarmed, ever:
/// contacts are ignored unless the arm key is held.
#[derive(Debug, Default)]
pub struct Machine {
    pub armed: bool,
    pub slide: Option<Slide>,
    pub tap: Option<CenterTap>,
    /// Window map gesture, from dwell-open until lift/cancel.
    /// Media is locked out for this contact from the dwell on.
    pub map: Option<MapGesture>,
    /// Contacts locked out until they lift, with the tick they
    /// were locked: a cancelled tap's finger, plus any second
    /// finger that touched while it was down. Two contacts
    /// never mean media, and a cancelled contact drifting into
    /// an edge must not turn into a slider mid-touch. Locks
    /// expire after a second so a missed lift report can never
    /// leave the sliders dead for the rest of the arm.
    tap_blocked: Vec<(u32, u64)>,
    /// A second finger cancelled a tap in the core: no new tap
    /// until every locked contact has lifted.
    media_locked: bool,
    /// The shell saw HID contact count above one: the second
    /// finger's ID may never be parsed, so media stays locked
    /// until the shell reports all contacts up (or a 2 s
    /// safety expiry, if that report never comes).
    multi_lock_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    None,
    /// Show overlay, freeze cursor.
    Armed,
    /// Hide overlay, restore cursor.
    Disarmed,
    /// Set this edge to this level (0.0..=1.0).
    SetLevel(Edge, f32),
    /// Center tap lifted clean: play or pause the displayed
    /// session. The shell picks the explicit direction from the
    /// status it is showing; this is never a blind toggle.
    CenterTap,
    /// Center flick lifted clean: skip next (true, flicked
    /// right) or previous (false, flicked left) on the
    /// displayed session, if it allows that direction.
    CenterFlick(bool),
    /// Center dwell reached, still within `tap_movement`: the
    /// shell enumerates windows and answers with `map_opened`
    /// or `map_failed`. Media is locked out for this contact.
    WindowMapOpen,
    /// Slide moved the highlight to this tile; repaint only.
    WindowMapHighlight(usize),
    /// Lift on a tile that is not the current window: switch
    /// to this frozen index. The shell owns the HWND list.
    WindowMapSwitch(usize),
    /// Map closed with no switch (lift on current, cancel).
    /// The shell drops tiles/icons and shrinks the card.
    WindowMapClosed,
}

impl Machine {
    pub fn arm(&mut self) -> Effect {
        if self.armed {
            return Effect::None;
        }
        self.armed = true;
        self.clear_tap_locks();
        Effect::Armed
    }

    pub fn disarm(&mut self) -> Effect {
        if !self.armed {
            return Effect::None;
        }
        self.armed = false;
        self.slide = None;
        // A tap still down at disarm is cancelled, never fired
        // late when the finger lifts after the key is released.
        self.clear_tap_locks();
        Effect::Disarmed
    }

    /// Finger lifted, with or without a final position. Precision
    /// TouchPad lift reports often carry no X/Y at all; the shell
    /// calls this so a regrab at the opposite end of the pad starts
    /// a fresh relative slide instead of continuing the old one
    /// with a full-pad delta (the clutch restart jump).
    pub fn lift(&mut self) {
        self.slide = None;
        self.clear_tap_locks();
    }

    fn clear_tap_locks(&mut self) {
        self.tap = None;
        self.map = None;
        self.tap_blocked.clear();
        self.media_locked = false;
        self.multi_lock_at_ms = None;
    }

    /// Media locked out by a multi-contact report; the shell
    /// keeps reading contact count while this is set so it can
    /// report all-contacts-up.
    pub fn media_locked(&self) -> bool {
        self.media_locked || self.multi_lock_at_ms.is_some()
    }

    /// Shell saw contact count zero: every finger is up, media
    /// unlocks. Sliders were never locked by this.
    pub fn note_all_contacts_up(&mut self) {
        self.multi_lock_at_ms = None;
        if self.tap_blocked.is_empty() {
            self.media_locked = false;
        }
    }

    /// The shell saw a second contact in the same report (HID
    /// contact count above one) while a tap was pending or a
    /// center contact was down. Cancel the tap and lock both
    /// contacts out until they lift. Edge slides are untouched:
    /// two fingers never mean media, but slider continuity is
    /// the older, device-proven behavior and stays as it was.
    pub fn note_multi_contact(&mut self, id: u32, x: f32, at_ms: u64, cfg: &Config) {
        if !self.armed || self.slide.is_some() {
            return;
        }
        if let Some(map) = self.map.take() {
            // Second finger cancels the map, same as media.
            // An edge second finger keeps its slider grab.
            self.block_tap(map.contact_id, at_ms);
            if id != map.contact_id && edge_at(x, cfg).is_none() {
                self.block_tap(id, at_ms);
            }
            self.media_locked = true;
            self.multi_lock_at_ms = Some(at_ms);
            return;
        }
        if let Some(tap) = self.tap.take() {
            self.block_tap(tap.contact_id, at_ms);
            // An edge second finger is a slider grab, not
            // media: cancel the center gesture but never lock
            // the edge contact out of its slide.
            if id != tap.contact_id && edge_at(x, cfg).is_none() {
                self.block_tap(id, at_ms);
            }
            self.multi_lock_at_ms = Some(at_ms);
        } else if edge_at(x, cfg).is_none() {
            self.block_tap(id, at_ms);
            self.multi_lock_at_ms = Some(at_ms);
        }
    }

    fn block_tap(&mut self, id: u32, at_ms: u64) {
        if let Some(entry) = self.tap_blocked.iter_mut().find(|(b, _)| *b == id) {
            entry.1 = at_ms;
        } else {
            self.tap_blocked.push((id, at_ms));
        }
    }

    fn is_blocked(&self, id: u32) -> bool {
        self.tap_blocked.iter().any(|(b, _)| *b == id)
    }

    /// Drop locks older than a second: that finger lifted and
    /// the report was missed, or it is a regrab. Either way it
    /// must not deaden the pad. The shell multi-contact lock
    /// gets two seconds, since it waits for an all-up report.
    fn prune_tap_locks(&mut self, at_ms: u64) {
        if at_ms == 0 {
            return;
        }
        self.tap_blocked
            .retain(|(_, since)| *since == 0 || at_ms < *since || at_ms - *since < 1000);
        if self.tap_blocked.is_empty() && self.multi_lock_at_ms.is_none() {
            self.media_locked = false;
        }
        if let Some(since) = self.multi_lock_at_ms {
            if since > 0 && at_ms >= since && at_ms - since >= 2000 {
                self.multi_lock_at_ms = None;
                if self.tap_blocked.is_empty() {
                    self.media_locked = false;
                }
            }
        }
    }

    fn unblock(&mut self, id: u32) {
        self.tap_blocked.retain(|(blocked, _)| *blocked != id);
        if self.tap_blocked.is_empty() && self.multi_lock_at_ms.is_none() {
            self.media_locked = false;
        }
    }

    /// Finger lifted, shell knows which contact and when, but
    /// the lift report may carry no position. Fires the tap
    /// only for the exact contact that started it, inside the
    /// time and movement limits. A lift for any other ID is a
    /// contact-ID change mid-tap: cancel, never fire. The slide
    /// clears unconditionally, matching the single-contact
    /// parser the shell has always used.
    pub fn lift_contact(
        &mut self,
        id: u32,
        at_ms: u64,
        pos: Option<(f32, f32)>,
        cfg: &Config,
    ) -> Effect {
        self.slide = None;
        self.prune_tap_locks(at_ms);
        self.unblock(id);
        if let Some(map) = self.map.take() {
            if map.contact_id != id {
                // Contact-ID change mid-map: cancel, never switch.
                self.block_tap(map.contact_id, at_ms);
                self.media_locked = true;
                return Effect::WindowMapClosed;
            }
            return self.map_lift_effect(&map, pos, at_ms);
        }
        let Some(tap) = self.tap.take() else {
            return Effect::None;
        };
        if tap.contact_id != id {
            self.block_tap(tap.contact_id, at_ms);
            self.media_locked = true;
            return Effect::None;
        }
        self.gesture_effect(&tap, at_ms, pos, cfg)
    }

    /// Resolve a lifted center contact. Tap: under 200 ms,
    /// peak travel inside `tap_movement`. Flick: under 250 ms,
    /// net horizontal travel past `flick_distance` at lift,
    /// at least twice as horizontal as vertical. Everything
    /// else (dead zone, slow drag, vertical slide, drift into
    /// an edge strip) fires nothing. Resolution happens on
    /// lift, never on threshold cross, so a fast slide that
    /// settles into a dwell cannot skip a track.
    fn gesture_effect(
        &self,
        tap: &CenterTap,
        at_ms: u64,
        pos: Option<(f32, f32)>,
        cfg: &Config,
    ) -> Effect {
        if !self.armed || !cfg.now_playing {
            return Effect::None;
        }
        // Unknown or backwards clock fails closed.
        if tap.start_ms == 0 || at_ms == 0 || at_ms < tap.start_ms {
            return Effect::None;
        }
        let (x, y) = pos.unwrap_or((tap.last_x, tap.last_y));
        if edge_at(x, cfg).is_some() {
            return Effect::None;
        }
        let duration = at_ms - tap.start_ms;
        let dx = x - tap.start_x;
        let dy = y - tap.start_y;
        let peak = tap.peak_travel.max((dx * dx + dy * dy).sqrt());
        if cfg.now_playing_tap && duration < TAP_MAX_MS && peak <= cfg.tap_movement {
            return Effect::CenterTap;
        }
        if cfg.now_playing_flicks
            && duration < FLICK_MAX_MS
            && dx.abs() > cfg.flick_distance
            && dx.abs() >= 2.0 * dy.abs()
        {
            return Effect::CenterFlick(dx > 0.0);
        }
        Effect::None
    }

    /// Lift resolution for an open map: switch only when the
    /// highlight moved off the current window and enumeration
    /// actually landed. Everything else closes quietly.
    fn map_lift_effect(&self, map: &MapGesture, pos: Option<(f32, f32)>, at_ms: u64) -> Effect {
        if !self.armed || map.count == 0 {
            return Effect::WindowMapClosed;
        }
        // Lift queued while enumeration ran, or before the
        // tiles could be seen: never switch unseen.
        if map.opened_ms > 0 && (at_ms == 0 || at_ms < map.opened_ms + 150) {
            return Effect::WindowMapClosed;
        }
        // A lift position is one more slide report: it goes
        // through the same velocity gain and grid clamp as
        // every contact before it, never a raw recompute that
        // would undo a fast swipe at the last instant.
        let mut map = *map;
        let highlight = match pos {
            Some((x, y)) => map.track(x, y, at_ms),
            None => map.highlight,
        };
        if highlight == map.current || (map.current > map.count && highlight == map.anchor_idx) {
            Effect::WindowMapClosed
        } else {
            Effect::WindowMapSwitch(highlight)
        }
    }

    /// Pending center contact, for the shell dwell timer:
    /// (contact ID, start tick). A still finger may send no
    /// more reports, so the dwell cannot rely on contacts.
    pub fn pending_center(&self) -> Option<(u32, u64)> {
        self.tap.map(|tap| (tap.contact_id, tap.start_ms))
    }

    /// Dwell check from the shell timer. Opens the map only
    /// for a contact still within `tap_movement` at the dwell
    /// threshold; a contact that wandered stays pending and
    /// lift resolves it as nothing, exactly as before.
    pub fn dwell_check(&mut self, at_ms: u64, cfg: &Config) -> Effect {
        if !self.armed || !cfg.window_map {
            return Effect::None;
        }
        let Some(tap) = self.tap else {
            return Effect::None;
        };
        if tap.start_ms == 0 || at_ms < tap.start_ms {
            return Effect::None;
        }
        if at_ms - tap.start_ms < cfg.window_map_dwell_ms {
            return Effect::None;
        }
        if tap.peak_travel > cfg.tap_movement {
            return Effect::None;
        }
        self.open_map(tap, at_ms, cfg)
    }

    fn open_map(&mut self, tap: CenterTap, at_ms: u64, cfg: &Config) -> Effect {
        self.tap = None;
        self.map = Some(MapGesture {
            contact_id: tap.contact_id,
            // Anchor where the finger dwelled, not where it
            // landed: drift inside tap_movement must not
            // preselect a tile. Travel accumulates from here.
            last_x: tap.last_x,
            last_y: tap.last_y,
            count: 0,
            current: 0,
            anchor_idx: 0,
            highlight: 0,
            // Dwell tick, not contact start: the first slide
            // report's speed is measured from the dwell, so
            // a quick first move reads as the swipe it is.
            last_ms: at_ms,
            opened_ms: 0,
            eff_dx: 0.0,
            eff_dy: 0.0,
            step_x: cfg.window_map_slide,
            step_y: cfg.window_map_slide * window_map::MAP_STEP_Y / window_map::MAP_STEP_X,
        });
        Effect::WindowMapOpen
    }

    /// Shell enumeration landed: freeze `count` tiles with the
    /// foreground window at `current` (== count: desktop
    /// focused, any lift switches; > count: foreground not
    /// listed, unmoved lift is a no-op). Highlight recomputes
    /// from wherever the finger slid during enumeration.
    pub fn map_opened(&mut self, count: usize, current: usize, opened_ms: u64) {
        if let Some(map) = &mut self.map {
            map.count = count;
            map.current = current;
            map.opened_ms = opened_ms;
            map.anchor_idx = if current < count { current } else { 0 };
            // Travel during enumeration already accumulated;
            // clamp it to the real grid and highlight.
            map.recompute();
        }
    }

    /// Enumeration failed or found nothing to switch to: the
    /// contact locks out until lift, normal card, no error
    /// surface. Sliders and media are unaffected next contact.
    pub fn map_failed(&mut self, at_ms: u64) {
        if let Some(map) = self.map.take() {
            self.block_tap(map.contact_id, at_ms);
        }
    }

    /// Feed one contact. `levels` are the current (brightness, volume).
    pub fn contact(&mut self, c: Contact, levels: (f32, f32), cfg: &Config) -> Effect {
        if !self.armed {
            return Effect::None;
        }
        if !c.tip {
            // Only the bound contact's lift ends the slide. Empty
            // slots report tip=0 in every multi-contact report;
            // letting those clear the slide (or letting a stale
            // slot's position drive it) is how continuity broke on
            // real hardware while unit tests stayed green. The
            // same rule binds the tap: only its own contact's
            // lift can fire it, an empty slot never can.
            if self.slide.map(|s| s.contact_id) == Some(c.id) {
                self.slide = None;
            }
            self.unblock(c.id);
            if let Some(map) = self.map {
                if map.contact_id == c.id {
                    self.map = None;
                    return self.map_lift_effect(&map, Some((c.x, c.y)), c.at_ms);
                }
            }
            if let Some(tap) = self.tap {
                if tap.contact_id == c.id {
                    self.tap = None;
                    return self.gesture_effect(&tap, c.at_ms, Some((c.x, c.y)), cfg);
                }
            }
            return Effect::None;
        }
        let level_of = |edge: Edge| match edge {
            Edge::Brightness => levels.0,
            Edge::Volume => levels.1,
        };
        match self.slide {
            None => {
                // No slide alive: this contact is a tap candidate,
                // a slider grab, or locked out. A locked-out
                // contact (cancelled tap, second finger) starts
                // nothing until it lifts or its lock expires.
                // Edge grabs by a fresh contact always work, so
                // a missed lift can never deaden the sliders;
                // center contacts join the lockout instead, two
                // contacts down never mean media.
                self.prune_tap_locks(c.at_ms);
                if self.is_blocked(c.id) {
                    // Still down and reporting: refresh the
                    // lock so it cannot expire under a held
                    // finger and resurrect as a fresh tap.
                    // A missed lift still recovers: no reports
                    // means prune drops the lock after 1 s.
                    if c.at_ms > 0 {
                        self.block_tap(c.id, c.at_ms);
                    }
                    return Effect::None;
                }
                if let Some(map) = self.map {
                    let gap = c.at_ms.saturating_sub(map.last_ms);
                    let jump = ((c.x - map.last_x).powi(2) + (c.y - map.last_y).powi(2)).sqrt();
                    if c.at_ms > 0 && map.last_ms > 0 && (gap >= 1000 || (gap >= 50 && jump > 0.20))
                    {
                        // Map finger lifted and the report was
                        // missed: this contact is a regrab
                        // (long silence, or a teleport no slide
                        // report sequence makes). Cancel the
                        // map and treat it as fresh: edge
                        // grabs its slider, center pends anew.
                        self.map = None;
                    } else if c.id == map.contact_id {
                        // Slide highlights, relative from the
                        // dwell anchor. Drifting into an edge
                        // strip clamps to the edge column; the
                        // contact started in the center, so it
                        // never becomes a slider mid-map.
                        let before = map.highlight;
                        let after = self
                            .map
                            .as_mut()
                            .map(|m| m.track(c.x, c.y, c.at_ms))
                            .unwrap_or(before);
                        return if after != before {
                            Effect::WindowMapHighlight(after)
                        } else {
                            Effect::None
                        };
                    } else if edge_at(c.x, cfg).is_some() {
                        // Second finger on an edge: map cancels,
                        // slider grab wins, fall through.
                        self.map = None;
                        self.block_tap(map.contact_id, c.at_ms);
                        self.media_locked = true;
                    } else {
                        // Second finger or ID change: cancel,
                        // lock both out until lift.
                        self.map = None;
                        self.block_tap(map.contact_id, c.at_ms);
                        self.block_tap(c.id, c.at_ms);
                        self.media_locked = true;
                        return Effect::WindowMapClosed;
                    }
                }
                if let Some(tap) = self.tap {
                    let tap_age = c.at_ms.saturating_sub(tap.start_ms);
                    if c.id != tap.contact_id {
                        if tap_age >= 1000 {
                            // Tap finger lifted long ago and the
                            // report was missed: this is a fresh
                            // contact, fall through to grab/tap.
                            self.tap = None;
                        } else if edge_at(c.x, cfg).is_some() {
                            // Second finger on an edge: slider
                            // grab wins. Cancel the center
                            // gesture, lock only its finger, and
                            // fall through so this contact grabs
                            // the slide immediately.
                            self.tap = None;
                            self.block_tap(tap.contact_id, c.at_ms);
                            self.media_locked = true;
                        } else {
                            // Second finger, or the contact ID
                            // changed mid-gesture. Cancel, lock
                            // both out, media locked until lift.
                            self.tap = None;
                            self.block_tap(tap.contact_id, c.at_ms);
                            self.block_tap(c.id, c.at_ms);
                            self.media_locked = true;
                            return Effect::None;
                        }
                    } else {
                        // Same contact, still down. Drift into an
                        // edge strip, travel past the tap
                        // threshold, a dwell (Window map's
                        // reservation), or an untrustworthy clock
                        // each cancel the tap and lock the
                        // contact out until lift, so it cannot
                        // become a slider or restart as a tap. A
                        // second later it is a regrab after a
                        // missed lift: fall through and grab.
                        if tap_age >= 1000 && edge_at(c.x, cfg).is_some() {
                            self.tap = None;
                        } else {
                            // Movement alone never cancels while
                            // flicks are on: the contact may still
                            // become one, and lift resolves tap vs
                            // flick vs nothing. Edge drift, a
                            // dwell, or a bad clock cancel and lock
                            // it out. Flicks off keeps the old
                            // tap-only movement cancel.
                            if let Some(pending) = &mut self.tap {
                                pending.track(c.x, c.y);
                            }
                            let peak = self.tap.map(|t| t.peak_travel).unwrap_or(0.0);
                            if tap_age >= cfg.window_map_dwell_ms
                                && cfg.window_map
                                && peak <= cfg.tap_movement
                                && edge_at(c.x, cfg).is_none()
                                && c.at_ms >= tap.start_ms
                                && c.at_ms > 0
                            {
                                // Dwell: Window map claims the
                                // contact, media locks out.
                                let pending = self.tap.take().unwrap();
                                return self.open_map(pending, c.at_ms, cfg);
                            }
                            if edge_at(c.x, cfg).is_some()
                                || c.at_ms == 0
                                || c.at_ms < tap.start_ms
                                || tap_age >= cfg.window_map_dwell_ms
                                || (!cfg.now_playing_flicks
                                    && !cfg.window_map
                                    && peak > cfg.tap_movement)
                            {
                                self.tap = None;
                                self.block_tap(c.id, c.at_ms);
                            }
                            return Effect::None;
                        }
                    }
                }
                match edge_at(c.x, cfg) {
                    Some(edge) => {
                        // Edge contacts never become taps.
                        let level = level_of(edge);
                        self.slide = Some(Slide::new(edge, c, level));
                        Effect::SetLevel(edge, level)
                    }
                    None => {
                        // Center contacts never become sliders.
                        // They pend as a tap when media is on, the
                        // clock is real, and media is not locked
                        // by a second finger; otherwise the
                        // center stays ignored, exactly as before.
                        if self.media_locked() || !self.tap_blocked.is_empty() {
                            self.block_tap(c.id, c.at_ms);
                            self.media_locked = true;
                        } else if ((cfg.now_playing
                            && (cfg.now_playing_tap || cfg.now_playing_flicks))
                            || cfg.window_map)
                            && c.at_ms > 0
                        {
                            self.tap = Some(CenterTap {
                                contact_id: c.id,
                                start_x: c.x,
                                start_y: c.y,
                                start_ms: c.at_ms,
                                last_x: c.x,
                                last_y: c.y,
                                peak_travel: 0.0,
                            });
                        }
                        Effect::None
                    }
                }
            }
            Some(mut slide) => {
                // New contact ID while a slide is alive: the finger
                // lifted and regrabbed (possibly with the lift
                // report lost, or in the same report as the lift).
                // Re-anchor at the current level and this y, so the
                // regrab position can never restart the level:
                // bottom is not 0, top is not 100, only travel
                // from here counts. Center regrab clears the slide;
                // the next edge contact grabs at the current level.
                if c.id != slide.contact_id {
                    return match edge_at(c.x, cfg) {
                        Some(edge) => {
                            let level = level_of(edge);
                            self.slide = Some(Slide::new(edge, c, level));
                            Effect::SetLevel(edge, level)
                        }
                        None => {
                            // Center contact arriving while a slide
                            // was alive is a regrab or a second
                            // finger, never a clean tap start.
                            // Lock it out until it lifts.
                            self.slide = None;
                            self.map = None;
                            self.block_tap(c.id, c.at_ms);
                            Effect::None
                        }
                    };
                }
                // Side switch: finger crossed into the opposite edge
                // strip without lifting. Switch the active edge and
                // re-anchor at the current y with that edge's current
                // level, so neither level jumps and the new edge
                // slides relative from here. Drifting through the
                // center keeps the grabbed edge.
                if let Some(other) = edge_at(c.x, cfg) {
                    if other != slide.edge {
                        let level = level_of(other);
                        self.slide = Some(Slide::new(other, c, level));
                        return Effect::SetLevel(other, level);
                    }
                }
                let level = slide.update(c, cfg);
                self.slide = Some(slide);
                Effect::SetLevel(slide.edge, level)
            }
        }
    }
}

/// Normalize a raw HID axis value against its logical range.
pub fn normalize(value: u32, logical_min: i32, logical_max: i32) -> f32 {
    if logical_max <= logical_min {
        return 0.0;
    }
    let v = value as i64 - logical_min as i64;
    let span = (logical_max - logical_min) as i64;
    (v as f32 / span as f32).clamp(0.0, 1.0)
}

// ---------- updater core (pure, tested anywhere) ----------

/// Parse "v1.2.3" / "1.2.3" into comparable parts. Missing parts are 0,
/// non-numeric suffixes on a part are ignored ("3-beta" -> 3).
pub fn parse_version(text: &str) -> [u64; 3] {
    let text = text.trim().trim_start_matches('v');
    let mut parts = [0u64; 3];
    for (i, part) in text.split('.').take(3).enumerate() {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        parts[i] = digits.parse().unwrap_or(0);
    }
    parts
}

/// True when `latest` is strictly newer than `current`.
pub fn version_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

/// Extract a top-level-ish string field from JSON without a parser.
/// Finds `"field"` then the following `:` and quoted value. Good enough
/// for the GitHub release payload fields NoPilot reads (tag_name and
/// asset download URLs, which contain no escaped quotes).
pub fn json_string_field(json: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\"");
    let start = json.find(&needle)? + needle.len();
    let rest = json[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Download URL of a named release asset: locate `"name": "<asset>"`
/// in the assets array, then the next browser_download_url after it.
pub fn release_asset_url(json: &str, asset: &str) -> Option<String> {
    let needle = format!("\"{asset}\"");
    let mut search_from = 0;
    loop {
        let at = json[search_from..].find(&needle)? + search_from;
        // The asset object lists name before its download URL; the
        // release's own name field would not match an asset filename.
        if let Some(url) = json_string_field(&json[at..], "browser_download_url") {
            return Some(url);
        }
        search_from = at + needle.len();
    }
}

/// First 64-hex-char SHA-256 digest in a checksum file's text
/// ("<hash>  nopilot.exe" or a bare hash), lowercased.
pub fn parse_sha256(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let token = token.trim().to_ascii_lowercase();
        if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(token);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        // Sensitivity scaled so one pad height = full range, keeping
        // the arithmetic in the older tests readable. The shipped
        // default (1.0 = 60 points per pad height) has its own test.
        Config {
            sensitivity: 1.0 / FULL_PAD_TRAVEL,
            ..Config::default()
        }
    }

    fn tap_at(id: u32, x: f32, y: f32, tip: bool, at_ms: u64) -> Contact {
        Contact {
            id,
            x,
            y,
            tip,
            at_ms,
        }
    }

    #[test]
    fn edges_detected_center_ignored() {
        assert_eq!(edge_at(0.0, &cfg()), Some(Edge::Brightness));
        assert_eq!(edge_at(0.12, &cfg()), Some(Edge::Brightness));
        assert_eq!(edge_at(0.5, &cfg()), None);
        assert_eq!(edge_at(0.88, &cfg()), Some(Edge::Volume));
        assert_eq!(edge_at(1.0, &cfg()), Some(Edge::Volume));
    }

    #[test]
    fn nothing_fires_disarmed() {
        let mut m = Machine::default();
        let c = Contact {
            id: 0,
            x: 0.95,
            y: 0.5,
            tip: true,
            at_ms: 0,
        };
        assert_eq!(m.contact(c, (0.5, 0.5), &cfg()), Effect::None);
    }

    #[test]
    fn slide_is_relative_and_clamped() {
        let mut m = Machine::default();
        m.arm();
        // Grab right edge at y=0.8 while volume is 0.4: no jump.
        let grab = Contact {
            id: 0,
            x: 0.95,
            y: 0.8,
            tip: true,
            at_ms: 0,
        };
        assert_eq!(
            m.contact(grab, (0.5, 0.4), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.4)
        );
        // Slide up 0.3 of pad height: volume 0.7.
        let up = Contact {
            id: 0,
            x: 0.9,
            y: 0.5,
            tip: true,
            at_ms: 0,
        };
        match m.contact(up, (0.5, 0.4), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.7).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Slide past the top: clamps at 1.0.
        let top = Contact {
            id: 0,
            x: 0.9,
            y: 0.0,
            tip: true,
            at_ms: 0,
        };
        assert_eq!(
            m.contact(top, (0.5, 0.4), &cfg()),
            Effect::SetLevel(Edge::Volume, 1.0)
        );
        // Lift ends the slide; next grab re-anchors.
        let lift = Contact {
            id: 0,
            x: 0.9,
            y: 0.0,
            tip: false,
            at_ms: 0,
        };
        assert_eq!(m.contact(lift, (0.5, 1.0), &cfg()), Effect::None);
        assert!(m.slide.is_none());
    }

    #[test]
    fn slide_down_then_up_continues_relative() {
        let mut m = Machine::default();
        m.arm();
        let at = |y: f32| Contact {
            id: 0,
            x: 0.95,
            y,
            tip: true,
            at_ms: 0,
        };
        // Grab at y=0.5, volume 0.6. No jump.
        assert_eq!(
            m.contact(at(0.5), (0.5, 0.6), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.6)
        );
        // Slide down 0.2: volume 0.4.
        match m.contact(at(0.7), (0.5, 0.6), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.4).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Slide back up 0.1 from there: continues to 0.5, does not
        // restart from the grab point or the original level.
        match m.contact(at(0.6), (0.5, 0.4), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.5).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Down to the bottom clamp, then reverse: level leaves 0
        // immediately, no dead travel retracing the clamped distance.
        // Grab near the top at level 0.2, slide down 0.5: clamps at 0
        // with 0.3 of travel to spare.
        m.contact(
            Contact {
                id: 0,
                x: 0.95,
                y: 0.6,
                tip: false,
                at_ms: 0,
            },
            (0.5, 0.5),
            &cfg(),
        );
        assert_eq!(
            m.contact(at(0.0), (0.5, 0.2), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.2)
        );
        assert_eq!(
            m.contact(at(0.5), (0.5, 0.2), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.0)
        );
        match m.contact(at(0.4), (0.5, 0.0), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.1).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Lift and re-grab (clutch) at a different y: continues from
        // the current level, relative to the new grab point.
        m.contact(
            Contact {
                id: 0,
                x: 0.95,
                y: 0.4,
                tip: false,
                at_ms: 0,
            },
            (0.5, 0.1),
            &cfg(),
        );
        assert_eq!(
            m.contact(at(0.8), (0.5, 0.1), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.1)
        );
        match m.contact(at(0.6), (0.5, 0.1), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.3).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn clutch_bottom_lift_top_drag_continues_current_level() {
        // Drag to the bottom (level 0), lift, regrab at the top of
        // the pad, drag down a little: level continues from 0 by the
        // new travel only. It must not restart from the regrab
        // position (which would jump near 1.0) or from any earlier
        // anchor.
        let mut m = Machine::default();
        m.arm();
        let at = |y: f32, tip: bool| Contact {
            id: 0,
            x: 0.95,
            y,
            tip,
            at_ms: 0,
        };
        // Grab mid-pad at volume 0.3, drag to bottom: clamps to 0.
        m.contact(at(0.5, true), (0.5, 0.3), &cfg());
        assert_eq!(
            m.contact(at(1.0, true), (0.5, 0.3), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.0)
        );
        // Lift at the bottom, regrab at the very top.
        assert_eq!(m.contact(at(1.0, false), (0.5, 0.0), &cfg()), Effect::None);
        assert_eq!(
            m.contact(at(0.0, true), (0.5, 0.0), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.0),
            "regrab at top must not jump the level"
        );
        // Drag down 0.1 from the top: continues from 0, clamps, no
        // restart. Drag back up 0.2: rises to 0.1 from current.
        assert_eq!(
            m.contact(at(0.1, true), (0.5, 0.0), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.0)
        );
        match m.contact(at(0.0, true), (0.5, 0.0), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.1).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Same clutch at the top clamp: lift at level 1, regrab at
        // bottom, drag up a little stays clamped, drag down leaves
        // 1 immediately by the travelled amount.
        m.contact(at(0.0, false), (0.5, 1.0), &cfg());
        assert_eq!(
            m.contact(at(1.0, true), (0.5, 1.0), &cfg()),
            Effect::SetLevel(Edge::Volume, 1.0)
        );
        assert_eq!(
            m.contact(at(0.9, true), (0.5, 1.0), &cfg()),
            Effect::SetLevel(Edge::Volume, 1.0)
        );
        match m.contact(at(1.0, true), (0.5, 1.0), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.9).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn side_switch_without_lift_changes_edge_no_jump() {
        // Grab left (brightness), slide, cross to the right strip
        // still touching: active edge becomes volume at its current
        // level, then slides relative. Brightness is not touched by
        // the crossing. Same back to the left.
        let mut m = Machine::default();
        m.arm();
        let at = |x: f32, y: f32| Contact {
            id: 0,
            x,
            y,
            tip: true,
            at_ms: 0,
        };
        // Brightness 0.5, volume 0.3. Grab left at y=0.5, slide up
        // 0.2: brightness 0.7.
        assert_eq!(
            m.contact(at(0.05, 0.5), (0.5, 0.3), &cfg()),
            Effect::SetLevel(Edge::Brightness, 0.5)
        );
        match m.contact(at(0.05, 0.3), (0.5, 0.3), &cfg()) {
            Effect::SetLevel(Edge::Brightness, v) => assert!((v - 0.7).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Drift through the center: still brightness, relative.
        match m.contact(at(0.5, 0.25), (0.7, 0.3), &cfg()) {
            Effect::SetLevel(Edge::Brightness, v) => assert!((v - 0.75).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Enter the right strip at the same y: switch to volume at
        // its current 0.3, no jump on either level.
        assert_eq!(
            m.contact(at(0.95, 0.25), (0.75, 0.3), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.3),
            "crossing to the right strip must switch to volume"
        );
        // Slide up 0.2 on the right: volume 0.5 relative from switch.
        match m.contact(at(0.95, 0.05), (0.75, 0.3), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.5).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Cross back left: brightness resumes at its current 0.75.
        assert_eq!(
            m.contact(at(0.05, 0.05), (0.75, 0.5), &cfg()),
            Effect::SetLevel(Edge::Brightness, 0.75)
        );
        match m.contact(at(0.05, 0.15), (0.75, 0.5), &cfg()) {
            Effect::SetLevel(Edge::Brightness, v) => assert!((v - 0.65).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn lift_without_position_then_regrab_continues() {
        // Real PTP lift reports may carry no X/Y: shell calls lift().
        // Regrab at the opposite end must continue from the current
        // level, both directions, never restart.
        let mut m = Machine::default();
        m.arm();
        let at = |y: f32| Contact {
            id: 0,
            x: 0.95,
            y,
            tip: true,
            at_ms: 0,
        };
        // Volume 0.3, drag to bottom clamp 0, lift (no position),
        // regrab at top: still 0, drag up leaves 0 by travel only.
        m.contact(at(0.5), (0.5, 0.3), &cfg());
        assert_eq!(
            m.contact(at(1.0), (0.5, 0.3), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.0)
        );
        m.lift();
        assert!(m.slide.is_none());
        assert_eq!(
            m.contact(at(0.0), (0.5, 0.0), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.0)
        );
        // Vice versa at the top clamp: level 1, lift, regrab at
        // bottom, drag down leaves 1 by travel only.
        m.lift();
        assert_eq!(
            m.contact(at(1.0), (0.5, 1.0), &cfg()),
            Effect::SetLevel(Edge::Volume, 1.0)
        );
        match m.contact(at(0.9), (0.5, 1.0), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 1.0).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        m.lift();
        assert_eq!(
            m.contact(at(0.0), (0.5, 1.0), &cfg()),
            Effect::SetLevel(Edge::Volume, 1.0)
        );
        match m.contact(at(0.1), (0.5, 1.0), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.9).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn default_sensitivity_full_pad_is_sixty_points_not_absolute() {
        // Shipped default: bottom of pad is not 0 and top is not
        // 100. Grabbing at the bottom at level 0.2 and sliding the
        // whole pad to the top lands at 0.8; grabbing at the top at
        // 0.8 and sliding to the bottom lands at 0.2. Only travel
        // counts. Steps of 0.25 pad height, like real reports.
        let cfg = Config::default();
        assert_eq!(cfg.sensitivity, 1.0);
        let mut m = Machine::default();
        m.arm();
        let at = |y: f32| Contact {
            id: 0,
            x: 0.95,
            y,
            tip: true,
            at_ms: 0,
        };
        assert_eq!(
            m.contact(at(1.0), (0.5, 0.2), &cfg),
            Effect::SetLevel(Edge::Volume, 0.2),
            "grabbing the bottom must not set level 0"
        );
        let mut level = 0.2;
        for y in [0.75, 0.5, 0.25, 0.0] {
            match m.contact(at(y), (0.5, level), &cfg) {
                Effect::SetLevel(Edge::Volume, v) => level = v,
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(
            (level - 0.8).abs() < 1e-6,
            "full pad up = +60 points, got {level}"
        );
        // Clutch: lift at the top, regrab at the bottom, keep going
        // up another half pad: continues past 0.8 toward the clamp.
        m.lift();
        assert_eq!(
            m.contact(at(1.0), (0.5, level), &cfg),
            Effect::SetLevel(Edge::Volume, level)
        );
        for y in [0.75, 0.5] {
            match m.contact(at(y), (0.5, level), &cfg) {
                Effect::SetLevel(Edge::Volume, v) => level = v,
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(level, 1.0);
        // And down from the top at 0.8 over a full pad: 0.2, not 0.
        m.lift();
        m.contact(at(0.0), (0.5, 0.8), &cfg);
        let mut level = 0.8;
        for y in [0.25, 0.5, 0.75, 1.0] {
            match m.contact(at(y), (0.5, level), &cfg) {
                Effect::SetLevel(Edge::Volume, v) => level = v,
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(
            (level - 0.2).abs() < 1e-6,
            "full pad down = -60 points, got {level}"
        );
    }

    #[test]
    fn missed_lift_regrab_reanchors_without_restart() {
        // Lift report lost, finger regabs at the opposite end while
        // the old slide is still alive: one contact must not apply
        // a near-full-pad jump.
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        let at = |y: f32| Contact {
            id: 0,
            x: 0.95,
            y,
            tip: true,
            at_ms: 0,
        };
        let mut grab = at(0.9);
        grab.at_ms = 1000;
        m.contact(grab, (0.5, 0.5), &cfg);
        let mut regrab = at(0.1);
        regrab.at_ms = 1200;
        assert_eq!(
            m.contact(regrab, (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Volume, 0.5),
            "teleport regrab re-anchors with zero delta"
        );
        // Travel after regrab continues from current level.
        let mut next = at(0.0);
        next.at_ms = 1210;
        match m.contact(next, (0.5, 0.5), &cfg) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.56).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn exact_multislot_report_stream_clutch_continues() {
        // Simulate the real PTP stream Abel hit: every report
        // carries all finger slots. Empty slots report tip=0 with
        // stale positions, the regrab lands in a NEW contact ID at
        // the opposite end, and the lift may arrive in the same
        // report as the new contact. Level must continue from
        // current by travel only, both directions.
        let cfg = Config::default(); // full pad = 60 points
        let mut m = Machine::default();
        m.arm();
        let c = |id: u32, y: f32, tip: bool| Contact {
            id,
            x: 0.95,
            y,
            tip,
            at_ms: 0,
        };
        let empty = |id: u32| Contact {
            id,
            x: 0.0,
            y: 0.0,
            tip: false,
            at_ms: 0,
        };
        let mut level = 0.71;
        let feed = |m: &mut Machine, contact: Contact, level: &mut f32| {
            if let Effect::SetLevel(Edge::Volume, v) = m.contact(contact, (0.5, *level), &cfg) {
                *level = v;
            }
        };
        // Grab id=3 mid-pad, slide down to the bottom in steps,
        // empty slots interleaved every report.
        feed(&mut m, c(3, 0.5, true), &mut level);
        assert!(
            (level - 0.71).abs() < 1e-6,
            "grab must not jump, got {level}"
        );
        for y in [0.65, 0.8, 0.95, 1.0] {
            feed(&mut m, empty(0), &mut level);
            feed(&mut m, empty(1), &mut level);
            feed(&mut m, c(3, y, true), &mut level);
        }
        // Half pad down = -30 points: 0.41, NOT bottom=0.
        assert!((level - 0.41).abs() < 1e-6, "bottom is not 0, got {level}");
        // Lift id=3 and regrab id=4 at the TOP in the same batch,
        // empty slots still reporting. No restart toward 100.
        feed(&mut m, c(3, 1.0, false), &mut level);
        feed(&mut m, empty(0), &mut level);
        feed(&mut m, c(4, 0.0, true), &mut level);
        assert!(
            (level - 0.41).abs() < 1e-6,
            "regrab at top must not jump, got {level}"
        );
        // Keep sliding down from the top: continues below 0.41.
        for y in [0.15, 0.3] {
            feed(&mut m, empty(2), &mut level);
            feed(&mut m, c(4, y, true), &mut level);
        }
        assert!(
            (level - 0.23).abs() < 1e-6,
            "clutch continues down, got {level}"
        );
        // Vice versa with the lift report LOST: id=5 appears at the
        // bottom while id=4 slide is still alive. Re-anchor, no jump.
        feed(&mut m, c(5, 1.0, true), &mut level);
        assert!(
            (level - 0.23).abs() < 1e-6,
            "lost-lift regrab must not jump, got {level}"
        );
        for y in [0.85, 0.7] {
            feed(&mut m, c(5, y, true), &mut level);
        }
        assert!(
            (level - 0.41).abs() < 1e-6,
            "clutch continues up, got {level}"
        );
        // A stale second finger (id=9) moving must not drive the
        // bound slide, and its lift must not clear it.
        feed(&mut m, c(9, 0.0, true), &mut level);
        // id=9 is a new contact: it re-anchors at current level...
        assert!(
            (level - 0.41).abs() < 1e-6,
            "second finger no jump, got {level}"
        );
        feed(&mut m, c(5, 0.0, false), &mut level); // old id lift: ignored
        assert!(m.slide.is_some(), "stale lift must not clear bound slide");
    }

    #[test]
    fn repeated_clutch_and_jitter_stay_continuous() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        let at = |id: u32, y: f32| Contact {
            id,
            x: 0.95,
            y,
            tip: true,
            at_ms: 0,
        };
        let mut level = 0.5;
        // Ten clutch cycles: slide up 0.1, lift, regrab bottom.
        // Every regrab is zero-delta; level only moves by travel.
        for i in 0..10 {
            let id = i % 3; // IDs get reused on real hardware
            assert_eq!(
                m.contact(at(id, 1.0), (0.5, level), &cfg),
                Effect::SetLevel(Edge::Volume, level)
            );
            match m.contact(at(id, 0.9), (0.5, level), &cfg) {
                Effect::SetLevel(Edge::Volume, v) => level = v,
                other => panic!("unexpected {other:?}"),
            }
            m.lift();
        }
        assert!(
            (level - 1.0).abs() < 1e-6,
            "10x +6 points clamps at 1, got {level}"
        );
        // Jitter around one y must not drift the level.
        m.lift();
        m.contact(at(0, 0.5), (0.5, 0.5), &cfg);
        for y in [0.501, 0.499, 0.5005, 0.4995, 0.5] {
            m.contact(at(0, y), (0.5, 0.5), &cfg);
        }
        assert!((m.slide.unwrap().level() - 0.5).abs() < 0.002);
    }

    #[test]
    fn disarm_clears_slide() {
        let mut m = Machine::default();
        m.arm();
        m.contact(
            Contact {
                id: 0,
                x: 0.05,
                y: 0.5,
                tip: true,
                at_ms: 0,
            },
            (0.5, 0.5),
            &cfg(),
        );
        assert!(m.slide.is_some());
        assert_eq!(m.disarm(), Effect::Disarmed);
        assert!(m.slide.is_none());
        assert_eq!(m.disarm(), Effect::None);
    }

    #[test]
    fn center_tap_accepts_quick_still_lift() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Center contact down, tiny drift, lift at 120 ms: tap.
        assert_eq!(
            m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg),
            Effect::None
        );
        assert!(m.tap.is_some());
        assert_eq!(
            m.contact(tap_at(1, 0.51, 0.5, true, 1060), (0.5, 0.5), &cfg),
            Effect::None
        );
        assert_eq!(
            m.contact(tap_at(1, 0.51, 0.5, false, 1120), (0.5, 0.5), &cfg),
            Effect::CenterTap
        );
        assert!(m.tap.is_none());
        // Shell path: lift report with no position, same result.
        m.contact(tap_at(2, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(2, 2150, None, &cfg), Effect::CenterTap);
        // Boundary: 199 ms still a tap.
        m.contact(tap_at(3, 0.5, 0.5, true, 3000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(3, 3199, None, &cfg), Effect::CenterTap);
    }

    #[test]
    fn center_tap_dead_zone_and_dwell_reject() {
        let cfg = Config::default();
        // 200 ms exactly is already too slow; 250 ms is the dead
        // zone between tap and dwell. Neither fires.
        for lift_ms in [1200, 1250, 1299] {
            let mut m = Machine::default();
            m.arm();
            m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
            assert_eq!(
                m.lift_contact(1, lift_ms, None, &cfg),
                Effect::None,
                "lift at {lift_ms} must not tap"
            );
        }
        // Still down at 300 ms: dwell opens Window map and
        // locks media out; lift with no tile list landed (or
        // on the current window) switches nothing.
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(1, 0.5, 0.5, true, 1300), (0.5, 0.5), &cfg),
            Effect::WindowMapOpen
        );
        assert!(m.tap.is_none(), "dwell must cancel the tap");
        m.contact(tap_at(1, 0.5, 0.35, true, 1350), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(1, 0.5, 0.2, true, 1400), (0.5, 0.5), &cfg),
            Effect::None
        );
        assert_eq!(m.lift_contact(1, 1450, None, &cfg), Effect::WindowMapClosed);
        // Next clean tap still works after the dwell lifts.
        m.contact(tap_at(1, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 2100, None, &cfg), Effect::CenterTap);
    }

    #[test]
    fn center_tap_movement_rejects_and_threshold_is_config() {
        let cfg = Config::default(); // tap_movement 0.03
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        // Travel 0.04 of pad width: too far for a tap, short
        // of a flick. The contact stays pending (it could
        // still flick) but lift fires nothing.
        m.contact(tap_at(1, 0.54, 0.5, true, 1050), (0.5, 0.5), &cfg);
        assert!(m.tap.is_some());
        // Drifting back to the start does not revive the tap:
        // peak travel is what counts.
        m.contact(tap_at(1, 0.5, 0.5, true, 1080), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 1100, None, &cfg), Effect::None);
        // Movement only seen at lift (final position) also rejects.
        m.contact(tap_at(1, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(
            m.lift_contact(1, 2100, Some((0.5, 0.56)), &cfg),
            Effect::None
        );
        // A wider configured threshold accepts the same travel.
        let wide = Config {
            tap_movement: 0.05,
            ..Config::default()
        };
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &wide);
        m.contact(tap_at(1, 0.54, 0.5, true, 1050), (0.5, 0.5), &wide);
        assert_eq!(m.lift_contact(1, 1100, None, &wide), Effect::CenterTap);
    }

    #[test]
    fn edge_never_taps_and_center_never_slides() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Quick edge touch: a slider grab, never a tap, and its
        // quick lift fires no media.
        assert_eq!(
            m.contact(tap_at(1, 0.05, 0.5, true, 1000), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Brightness, 0.5)
        );
        assert!(m.tap.is_none());
        assert_eq!(m.lift_contact(1, 1100, None, &cfg), Effect::None);
        // Center contact sliding vertically: no level ever moves.
        m.contact(tap_at(2, 0.5, 0.8, true, 2000), (0.5, 0.5), &cfg);
        for (y, at) in [(0.6, 2050), (0.4, 2100), (0.2, 2150)] {
            assert_eq!(
                m.contact(tap_at(2, 0.5, y, true, at), (0.5, 0.5), &cfg),
                Effect::None
            );
            assert!(m.slide.is_none(), "center must never become a slider");
        }
        assert_eq!(m.lift_contact(2, 2200, None, &cfg), Effect::None);
    }

    #[test]
    fn center_drift_into_edge_cancels_without_slider() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Start just inside the center, drift into the left strip
        // within the movement budget: edge drift alone cancels.
        m.contact(tap_at(1, 0.14, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert!(m.tap.is_some());
        m.contact(tap_at(1, 0.11, 0.5, true, 1050), (0.5, 0.5), &cfg);
        assert!(m.tap.is_none(), "drift into edge must cancel");
        // Sliding along the edge now must not grab brightness:
        // the contact started in the center.
        assert_eq!(
            m.contact(tap_at(1, 0.05, 0.2, true, 1100), (0.5, 0.5), &cfg),
            Effect::None
        );
        assert!(m.slide.is_none());
        assert_eq!(m.lift_contact(1, 1150, None, &cfg), Effect::None);
        // After lift, a fresh edge grab works as always.
        assert_eq!(
            m.contact(tap_at(1, 0.05, 0.5, true, 2000), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Brightness, 0.5)
        );
    }

    #[test]
    fn second_finger_cancels_tap_and_locks_both_out() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        // Second finger lands in the center: tap cancelled.
        assert_eq!(
            m.contact(tap_at(2, 0.6, 0.5, true, 1050), (0.5, 0.5), &cfg),
            Effect::None
        );
        assert!(m.tap.is_none());
        // First finger lifts quick: still no media.
        assert_eq!(
            m.contact(tap_at(1, 0.5, 0.5, false, 1100), (0.5, 0.5), &cfg),
            Effect::None
        );
        // Second finger still down cannot become a tap either.
        m.contact(tap_at(2, 0.6, 0.5, true, 1150), (0.5, 0.5), &cfg);
        assert!(m.tap.is_none());
        assert_eq!(
            m.contact(tap_at(2, 0.6, 0.5, false, 1200), (0.5, 0.5), &cfg),
            Effect::None
        );
        // Both lifted: the next clean single tap fires.
        m.contact(tap_at(3, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(3, 2100, None, &cfg), Effect::CenterTap);
        // Second finger on an edge during a tap: slider grab
        // wins, tap cancels, no media fires.
        m.contact(tap_at(4, 0.5, 0.5, true, 3000), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(5, 0.95, 0.5, true, 3050), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Volume, 0.5)
        );
        assert!(m.tap.is_none(), "edge grab must cancel the tap");
        assert_eq!(m.lift_contact(4, 3100, None, &cfg), Effect::None);
    }

    #[test]
    fn disarm_and_id_change_cancel_tap() {
        let cfg = Config::default();
        let mut m = Machine::default();
        // Disarmed center contact never pends.
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert!(m.tap.is_none());
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert!(m.tap.is_some());
        // Disarm mid-tap: lift after release fires nothing.
        assert_eq!(m.disarm(), Effect::Disarmed);
        assert_eq!(m.lift_contact(1, 1100, None, &cfg), Effect::None);
        // Contact-ID change at lift: cancel, never fire.
        m.arm();
        m.contact(tap_at(2, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(9, 2100, None, &cfg), Effect::None);
        assert!(m.tap.is_none());
        // The original finger lifting after that still fires
        // nothing; a fresh tap after both lifts works.
        assert_eq!(m.lift_contact(2, 2150, None, &cfg), Effect::None);
        m.contact(tap_at(3, 0.5, 0.5, true, 3000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(3, 3100, None, &cfg), Effect::CenterTap);
    }

    #[test]
    fn multi_contact_report_cancels_tap() {
        // Shell path: HID contact count above one in a report.
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        m.note_multi_contact(1, 0.5, 1050, &cfg);
        assert!(m.tap.is_none());
        assert_eq!(m.lift_contact(1, 1100, None, &cfg), Effect::None);
        // The second finger was never parsed, so media stays
        // locked after the first lift: its staggered lift must
        // not read as a fresh tap. All-contacts-up unlocks.
        m.contact(tap_at(2, 0.5, 0.5, true, 1150), (0.5, 0.5), &cfg);
        assert!(m.tap.is_none(), "staggered second finger must not tap");
        assert_eq!(m.lift_contact(2, 1250, None, &cfg), Effect::None);
        m.note_all_contacts_up();
        m.contact(tap_at(3, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(3, 2100, None, &cfg), Effect::CenterTap);
        // Edge slide with a second finger down keeps sliding:
        // multi-contact only locks media out.
        assert_eq!(
            m.contact(tap_at(4, 0.95, 0.5, true, 3000), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Volume, 0.5)
        );
        m.note_multi_contact(4, 0.95, 3050, &cfg);
        match m.contact(tap_at(4, 0.95, 0.4, true, 3100), (0.5, 0.5), &cfg) {
            Effect::SetLevel(Edge::Volume, v) => assert!(v > 0.5),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn missed_lift_never_deadens_sliders() {
        // Review finding: if lift reports never parse, a pending
        // or cancelled tap must not lock the sliders for the
        // rest of the arm.
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Center touch, lift missed, same finger grabs the edge
        // a second later: slider works.
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(1, 0.95, 0.5, true, 2100), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Volume, 0.5)
        );
        m.lift();
        // Cancelled tap (dwell), lift missed, edge grab after
        // the lock expires: slider works.
        m.contact(tap_at(1, 0.5, 0.5, true, 3000), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.5, 0.5, true, 3400), (0.5, 0.5), &cfg);
        assert!(m.tap.is_none());
        assert_eq!(
            m.contact(tap_at(1, 0.95, 0.5, true, 4500), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Volume, 0.5)
        );
        m.lift();
        // Fresh edge contact while a cancelled center contact
        // is still locked: slider grabs immediately.
        m.contact(tap_at(1, 0.5, 0.5, true, 5000), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.5, 0.5, true, 5400), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(2, 0.05, 0.5, true, 5100), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Brightness, 0.5)
        );
    }

    #[test]
    fn tap_config_toggles() {
        // Tap off alone: center still pends for flicks, lift
        // still never taps. All center gestures off: no pend.
        let tap_off = Config {
            now_playing_tap: false,
            ..Config::default()
        };
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &tap_off);
        assert!(m.tap.is_some(), "flicks still pend with tap off");
        assert_eq!(m.lift_contact(1, 1100, None, &tap_off), Effect::None);
        for cfg in [
            Config {
                now_playing_tap: false,
                now_playing_flicks: false,
                window_map: false,
                ..Config::default()
            },
            Config {
                now_playing: false,
                window_map: false,
                ..Config::default()
            },
        ] {
            let mut m = Machine::default();
            m.arm();
            m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
            assert!(m.tap.is_none(), "tap must not pend when disabled");
            assert_eq!(m.lift_contact(1, 1100, None, &cfg), Effect::None);
            // Sliders are untouched by either toggle.
            assert_eq!(
                m.contact(tap_at(1, 0.95, 0.5, true, 2000), (0.5, 0.5), &cfg),
                Effect::SetLevel(Edge::Volume, 0.5)
            );
        }
    }

    #[test]
    fn center_flick_accepts_both_directions_on_lift() {
        let cfg = Config::default(); // flick_distance 0.10
        let mut m = Machine::default();
        m.arm();
        // Right flick: 0.15 net in 180 ms, resolves on lift.
        m.contact(tap_at(1, 0.45, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(1, 0.60, 0.52, true, 1120), (0.5, 0.5), &cfg),
            Effect::None,
            "crossing the distance must not fire before lift"
        );
        assert_eq!(
            m.lift_contact(1, 1180, None, &cfg),
            Effect::CenterFlick(true)
        );
        // Left flick via tip-up report with final position.
        m.contact(tap_at(2, 0.55, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(2, 0.40, 0.48, false, 2180), (0.5, 0.5), &cfg),
            Effect::CenterFlick(false)
        );
        // 249 ms still flicks; the tap dead zone does not apply.
        m.contact(tap_at(3, 0.45, 0.5, true, 3000), (0.5, 0.5), &cfg);
        m.contact(tap_at(3, 0.60, 0.5, true, 3200), (0.5, 0.5), &cfg);
        assert_eq!(
            m.lift_contact(3, 3249, None, &cfg),
            Effect::CenterFlick(true)
        );
        // Tap still works between flicks.
        m.contact(tap_at(4, 0.5, 0.5, true, 4000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(4, 4100, None, &cfg), Effect::CenterTap);
    }

    #[test]
    fn center_flick_rejects_slow_vertical_short_and_returned() {
        let cfg = Config::default();
        // Slow drag: same travel over 260 ms is dead zone.
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.45, 0.5, true, 1000), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.60, 0.5, true, 1200), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 1260, None, &cfg), Effect::None);
        // Vertical-dominant: ratio under 2:1 rejects.
        m.contact(tap_at(2, 0.45, 0.4, true, 2000), (0.5, 0.5), &cfg);
        m.contact(tap_at(2, 0.57, 0.55, true, 2120), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(2, 2180, None, &cfg), Effect::None);
        // Short: 0.09 net never reaches flick_distance.
        m.contact(tap_at(3, 0.45, 0.5, true, 3000), (0.5, 0.5), &cfg);
        m.contact(tap_at(3, 0.54, 0.5, true, 3120), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(3, 3180, None, &cfg), Effect::None);
        // Out and back: net travel is what counts, no skip.
        m.contact(tap_at(4, 0.45, 0.5, true, 4000), (0.5, 0.5), &cfg);
        m.contact(tap_at(4, 0.62, 0.5, true, 4080), (0.5, 0.5), &cfg);
        m.contact(tap_at(4, 0.47, 0.5, true, 4140), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(4, 4180, None, &cfg), Effect::None);
    }

    #[test]
    fn center_flick_dwell_and_mixed_sequence_never_skip() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Fast slide then settle into a dwell (the Window map
        // approach): dwell locks media out, lift skips nothing.
        m.contact(tap_at(1, 0.45, 0.5, true, 1000), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.62, 0.5, true, 1100), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.62, 0.5, true, 1310), (0.5, 0.5), &cfg);
        assert!(m.tap.is_none(), "dwell must lock the flick out");
        assert_eq!(m.lift_contact(1, 1400, None, &cfg), Effect::None);
        // Dwell first, then fast horizontal: Window map owns
        // the contact, lift switches nothing without tiles
        // and never skips.
        m.contact(tap_at(2, 0.45, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(2, 0.45, 0.5, true, 2320), (0.5, 0.5), &cfg),
            Effect::WindowMapOpen
        );
        m.contact(tap_at(2, 0.62, 0.5, true, 2380), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(2, 2420, None, &cfg), Effect::WindowMapClosed);
        // Next clean flick after both lifts still fires.
        m.contact(tap_at(3, 0.45, 0.5, true, 3000), (0.5, 0.5), &cfg);
        m.contact(tap_at(3, 0.60, 0.5, true, 3120), (0.5, 0.5), &cfg);
        assert_eq!(
            m.lift_contact(3, 3180, None, &cfg),
            Effect::CenterFlick(true)
        );
    }

    #[test]
    fn center_flick_isolation_and_toggles() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Edge contact flicking horizontally: slider, no media.
        m.contact(tap_at(1, 0.05, 0.5, true, 1000), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.30, 0.5, true, 1100), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 1150, None, &cfg), Effect::None);
        // Second finger mid-flick cancels both.
        m.contact(tap_at(2, 0.45, 0.5, true, 2000), (0.5, 0.5), &cfg);
        m.contact(tap_at(2, 0.58, 0.5, true, 2080), (0.5, 0.5), &cfg);
        m.contact(tap_at(3, 0.6, 0.6, true, 2100), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(2, 2140, None, &cfg), Effect::None);
        assert_eq!(m.lift_contact(3, 2160, None, &cfg), Effect::None);
        // Drift into the edge strip cancels the flick.
        m.contact(tap_at(4, 0.78, 0.5, true, 3000), (0.5, 0.5), &cfg);
        m.contact(tap_at(4, 0.90, 0.5, true, 3100), (0.5, 0.5), &cfg);
        assert!(m.tap.is_none(), "edge drift must cancel");
        assert_eq!(m.lift_contact(4, 3150, None, &cfg), Effect::None);
        // Center contact sliding, second finger grabs the
        // edge: slide works at once, flick cancelled.
        m.contact(tap_at(7, 0.5, 0.5, true, 6000), (0.5, 0.5), &cfg);
        m.contact(tap_at(7, 0.56, 0.5, true, 6050), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(8, 0.95, 0.5, true, 6120), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Volume, 0.5)
        );
        assert!(m.tap.is_none());
        m.lift();
        // Flicks off: same motion fires nothing, tap still on.
        let off = Config {
            now_playing_flicks: false,
            ..Config::default()
        };
        m.contact(tap_at(5, 0.45, 0.5, true, 4000), (0.5, 0.5), &off);
        m.contact(tap_at(5, 0.60, 0.5, true, 4120), (0.5, 0.5), &off);
        assert_eq!(m.lift_contact(5, 4180, None, &off), Effect::None);
        m.contact(tap_at(6, 0.5, 0.5, true, 5000), (0.5, 0.5), &off);
        assert_eq!(m.lift_contact(6, 5100, None, &off), Effect::CenterTap);
    }

    #[test]
    fn config_parse_and_clamp() {
        let c = Config::parse(
            "edge_fraction = 0.9\nsensitivity = 1.5\narm_key = \"caps\"\n# note\njunk",
        );
        assert_eq!(c.edge_fraction, 0.30);
        assert_eq!(c.sensitivity, 1.5);
        assert!(!c.arm_copilot);
        assert!(c.now_playing);
        assert!(!Config::parse("now_playing = off").now_playing);
        assert!(Config::parse("now_playing = on").now_playing);
        assert!(Config::default().now_playing_tap);
        assert!(!Config::parse("now_playing_tap = off").now_playing_tap);
        assert_eq!(Config::parse("tap_movement = 0.05").tap_movement, 0.05);
        assert_eq!(Config::parse("tap_movement = 9").tap_movement, 0.10);
        assert_eq!(Config::parse("tap_movement = junk").tap_movement, 0.03);
        assert!(Config::default().now_playing_flicks);
        assert!(!Config::parse("now_playing_flicks = off").now_playing_flicks);
        assert_eq!(Config::parse("flick_distance = 0.15").flick_distance, 0.15);
        assert_eq!(Config::parse("flick_distance = 9").flick_distance, 0.25);
        assert!(Config::default().animations);
        assert!(!Config::parse("animations = off").animations);
        assert_eq!(Config::parse(""), Config::default());
    }

    #[test]
    fn version_compare() {
        assert!(version_newer("v0.2.0", "0.1.1"));
        assert!(version_newer("0.1.2", "0.1.1"));
        assert!(version_newer("1.0", "0.9.9"));
        assert!(!version_newer("v0.1.1", "0.1.1"));
        assert!(!version_newer("0.1.0", "0.1.1"));
        assert_eq!(parse_version("v2.3"), [2, 3, 0]);
    }

    #[test]
    fn release_json_fields() {
        let json = r#"{"tag_name":"v0.2.0","name":"NoPilot 0.2.0","assets":[
            {"name":"nopilot.exe","browser_download_url":"https://example.com/nopilot.exe"},
            {"name":"nopilot.exe.sha256","browser_download_url":"https://example.com/nopilot.exe.sha256"}]}"#;
        assert_eq!(
            json_string_field(json, "tag_name").as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(
            release_asset_url(json, "nopilot.exe").as_deref(),
            Some("https://example.com/nopilot.exe")
        );
        assert_eq!(
            release_asset_url(json, "nopilot.exe.sha256").as_deref(),
            Some("https://example.com/nopilot.exe.sha256")
        );
        assert_eq!(release_asset_url(json, "missing.zip"), None);
    }

    #[test]
    fn sha256_parse() {
        let hash = "a".repeat(64);
        assert_eq!(
            parse_sha256(&format!("{hash}  nopilot.exe")).as_deref(),
            Some(hash.as_str())
        );
        assert_eq!(parse_sha256("not a hash"), None);
        assert_eq!(parse_sha256(&"g".repeat(64)), None);
    }

    #[test]
    fn normalize_axis() {
        assert_eq!(normalize(0, 0, 1000), 0.0);
        assert_eq!(normalize(500, 0, 1000), 0.5);
        assert_eq!(normalize(2000, 0, 1000), 1.0);
        assert_eq!(normalize(5, 10, 10), 0.0);
    }

    fn open_map(m: &mut Machine, cfg: &Config, count: usize, current: usize) {
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), cfg);
        assert_eq!(
            m.contact(tap_at(1, 0.5, 0.5, true, 1300), (0.5, 0.5), cfg),
            Effect::WindowMapOpen
        );
        m.map_opened(count, current, 1300);
    }

    #[test]
    fn window_map_dwell_slide_lift_switches() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        assert_eq!(m.map.map(|g| g.highlight), Some(0));
        // Slow slide right two tiles, down a row: one step
        // of travel (0.075) per tile, highlight follows.
        assert_eq!(
            m.contact(tap_at(1, 0.575, 0.5, true, 1450), (0.5, 0.5), &cfg),
            Effect::WindowMapHighlight(1)
        );
        assert_eq!(
            m.contact(tap_at(1, 0.65, 0.5, true, 1600), (0.5, 0.5), &cfg),
            Effect::WindowMapHighlight(2)
        );
        assert_eq!(
            m.contact(tap_at(1, 0.65, 0.61, true, 1750), (0.5, 0.5), &cfg),
            Effect::WindowMapHighlight(6)
        );
        // Lift switches to the highlighted frozen index.
        assert_eq!(
            m.lift_contact(1, 1850, None, &cfg),
            Effect::WindowMapSwitch(6)
        );
        assert!(m.map.is_none());
    }

    #[test]
    fn window_map_lift_on_current_is_noop() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Current window not first: dwell+lift, and slide out
        // and back, both close without switching.
        open_map(&mut m, &cfg, 8, 2);
        assert_eq!(m.lift_contact(1, 1400, None, &cfg), Effect::WindowMapClosed);
        open_map(&mut m, &cfg, 8, 2);
        m.contact(tap_at(1, 0.575, 0.5, true, 1450), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.5, 0.5, true, 1600), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 1700, None, &cfg), Effect::WindowMapClosed);
    }

    #[test]
    fn window_map_dwell_timer_and_movement_gate() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Still finger, no more reports: timer opens at 300.
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(m.pending_center(), Some((1, 1000)));
        assert_eq!(m.dwell_check(1299, &cfg), Effect::None);
        assert_eq!(m.dwell_check(1300, &cfg), Effect::WindowMapOpen);
        m.lift_contact(1, 1400, None, &cfg);
        // Wandered past tap_movement: timer never opens, lift
        // in the dead zone does nothing, tap stays dead.
        m.contact(tap_at(1, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.56, 0.5, true, 2100), (0.5, 0.5), &cfg);
        assert_eq!(m.dwell_check(2400, &cfg), Effect::None);
        assert!(m.map.is_none());
        assert_eq!(m.lift_contact(1, 2450, None, &cfg), Effect::None);
    }

    #[test]
    fn window_map_tap_flick_isolation() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Tap and flick still resolve on lift, map never opens.
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 1150, None, &cfg), Effect::CenterTap);
        m.contact(tap_at(1, 0.45, 0.5, true, 2000), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.60, 0.5, true, 2120), (0.5, 0.5), &cfg);
        assert_eq!(
            m.lift_contact(1, 2180, None, &cfg),
            Effect::CenterFlick(true)
        );
        assert!(m.map.is_none());
        // After the dwell, a fast slide is tile selection,
        // never a skip, even lifting inside flick time of
        // the slide itself. Velocity gain carries the swipe
        // to the edge column.
        open_map(&mut m, &cfg, 8, 0);
        m.contact(tap_at(1, 0.575, 0.5, true, 1350), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.65, 0.5, true, 1400), (0.5, 0.5), &cfg);
        assert_eq!(
            m.lift_contact(1, 1500, None, &cfg),
            Effect::WindowMapSwitch(3)
        );
    }

    #[test]
    fn window_map_cancels() {
        let cfg = Config::default();
        // Second finger center: cancel, both locked, no switch.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        m.contact(tap_at(1, 0.575, 0.5, true, 1450), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(2, 0.6, 0.6, true, 1450), (0.5, 0.5), &cfg),
            Effect::WindowMapClosed
        );
        assert_eq!(m.lift_contact(1, 1500, None, &cfg), Effect::None);
        // Second finger edge: map cancels, slider grabs.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        assert_eq!(
            m.contact(tap_at(2, 0.95, 0.5, true, 1400), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Volume, 0.5)
        );
        assert!(m.map.is_none());
        m.lift();
        // Contact-ID change on lift: cancel, never switch.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        m.contact(tap_at(1, 0.575, 0.5, true, 1450), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(9, 1500, None, &cfg), Effect::WindowMapClosed);
        // Multi-contact report cancels too.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        m.note_multi_contact(2, 0.6, 1400, &cfg);
        assert!(m.map.is_none());
        assert_eq!(m.lift_contact(1, 1500, None, &cfg), Effect::None);
        // Disarm mid-map cancels; lift after release is inert.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        m.contact(tap_at(1, 0.575, 0.5, true, 1450), (0.5, 0.5), &cfg);
        assert_eq!(m.disarm(), Effect::Disarmed);
        assert!(m.map.is_none());
        assert_eq!(m.lift_contact(1, 1500, None, &cfg), Effect::None);
        // Enumeration failure locks the contact, next tap works.
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(1, 0.5, 0.5, true, 1300), (0.5, 0.5), &cfg),
            Effect::WindowMapOpen
        );
        m.map_failed(1300);
        assert_eq!(
            m.contact(tap_at(1, 0.575, 0.5, true, 1450), (0.5, 0.5), &cfg),
            Effect::None
        );
        m.lift_contact(1, 1500, None, &cfg);
        m.contact(tap_at(1, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 2100, None, &cfg), Effect::CenterTap);
    }

    #[test]
    fn window_map_edge_slide_clamps_never_slides_level() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        // Slide into the right edge strip: highlight clamps
        // to the last column, no volume change.
        m.contact(tap_at(1, 0.575, 0.5, true, 1350), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.65, 0.5, true, 1400), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.80, 0.5, true, 1450), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.97, 0.5, true, 1500), (0.5, 0.5), &cfg);
        assert_eq!(m.map.map(|g| g.highlight), Some(3));
        assert!(m.slide.is_none());
        // Edge-start contact never dwells into the map.
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.05, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(m.dwell_check(2000, &cfg), Effect::None);
        assert!(m.map.is_none());
    }

    #[test]
    fn window_map_config_off_restores_dwell_lockout() {
        let cfg = Config {
            window_map: false,
            ..Config::default()
        };
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(m.dwell_check(1300, &cfg), Effect::None);
        assert_eq!(
            m.contact(tap_at(1, 0.5, 0.5, true, 1300), (0.5, 0.5), &cfg),
            Effect::None
        );
        assert!(m.tap.is_none() && m.map.is_none());
        assert_eq!(m.lift_contact(1, 1400, None, &cfg), Effect::None);
        // Tap and flick untouched with the map off.
        m.contact(tap_at(1, 0.5, 0.5, true, 2000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 2100, None, &cfg), Effect::CenterTap);
        // Map works with the now-playing row off; tap does not.
        let cfg = Config {
            now_playing: false,
            ..Config::default()
        };
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 1100, None, &cfg), Effect::None);
        open_map(&mut m, &cfg, 4, 0);
        m.contact(tap_at(1, 0.575, 0.5, true, 1450), (0.5, 0.5), &cfg);
        assert_eq!(
            m.lift_contact(1, 1500, None, &cfg),
            Effect::WindowMapSwitch(1)
        );
    }

    #[test]
    fn window_map_no_current_window_lift_switches_first() {
        let cfg = Config::default();
        let mut m = Machine::default();
        m.arm();
        // Foreground not in list: current == count, highlight
        // starts on tile 0 and lift switches to it.
        open_map(&mut m, &cfg, 4, 4);
        assert_eq!(m.map.map(|g| g.highlight), Some(0));
        assert_eq!(
            m.lift_contact(1, 1500, None, &cfg),
            Effect::WindowMapSwitch(0)
        );
        // Foreground window not listed (owned dialog, tile
        // cap): unmoved lift is a no-op, slide+lift switches.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 4, 5);
        assert_eq!(m.lift_contact(1, 1500, None, &cfg), Effect::WindowMapClosed);
    }

    #[test]
    fn window_map_config_parse_and_clamp() {
        let cfg =
            Config::parse("window_map = off\nwindow_map_dwell_ms = 450\nwindow_map_tiles = 99\n");
        assert!(!cfg.window_map);
        assert_eq!(cfg.window_map_dwell_ms, 450);
        assert_eq!(cfg.window_map_tiles, 8);
        let cfg = Config::parse("window_map_dwell_ms = 10\nwindow_map_tiles = 1\n");
        assert_eq!(cfg.window_map_dwell_ms, 200);
        assert_eq!(cfg.window_map_tiles, 2);
        let cfg = Config::default();
        assert!(cfg.window_map);
        assert_eq!(cfg.window_map_dwell_ms, 300);
        assert_eq!(cfg.window_map_tiles, 8);
        assert_eq!(cfg.window_map_slide, window_map::MAP_STEP_X);
        assert!(!cfg.window_map_alt_trick, "Alt tap is opt-in only");
        let cfg = Config::parse("window_map_slide = 0.14\nwindow_map_alt_trick = on\n");
        assert_eq!(cfg.window_map_slide, 0.14);
        assert!(cfg.window_map_alt_trick);
        let cfg = Config::parse("window_map_slide = 0.001\n");
        assert_eq!(cfg.window_map_slide, 0.04);
        let cfg = Config::parse("window_map_slide = 9\n");
        assert_eq!(cfg.window_map_slide, 0.20);
    }

    #[test]
    fn window_map_slow_slide_precise_fast_swipe_crosses() {
        let cfg = Config::default();
        // Slow: 0.03 of travel per 100 ms report is 1:1.
        // Half a step does not move the highlight yet, a
        // full step moves exactly one tile.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        assert_eq!(
            m.contact(tap_at(1, 0.53, 0.5, true, 1400), (0.5, 0.5), &cfg),
            Effect::None
        );
        assert_eq!(
            m.contact(tap_at(1, 0.56, 0.5, true, 1500), (0.5, 0.5), &cfg),
            Effect::WindowMapHighlight(1)
        );
        assert_eq!(
            m.contact(tap_at(1, 0.59, 0.5, true, 1600), (0.5, 0.5), &cfg),
            Effect::None
        );
        assert_eq!(
            m.contact(tap_at(1, 0.62, 0.5, true, 1700), (0.5, 0.5), &cfg),
            Effect::WindowMapHighlight(2)
        );
        // Same raw travel (0.15) as one fast swipe crosses
        // to the edge column instead of stopping at tile 2.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        assert_eq!(
            m.contact(tap_at(1, 0.65, 0.5, true, 1350), (0.5, 0.5), &cfg),
            Effect::WindowMapHighlight(3)
        );
        // Reversing from the clamped edge responds at once:
        // overshoot was discarded, not stored to retrace.
        assert_eq!(
            m.contact(tap_at(1, 0.61, 0.5, true, 1450), (0.5, 0.5), &cfg),
            Effect::WindowMapHighlight(2)
        );
        assert_eq!(
            m.lift_contact(1, 1550, None, &cfg),
            Effect::WindowMapSwitch(2)
        );
        // A lift carrying a position uses the same gained
        // travel, so the final report cannot undo a swipe.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        m.contact(tap_at(1, 0.575, 0.5, true, 1450), (0.5, 0.5), &cfg);
        assert_eq!(
            m.contact(tap_at(1, 0.65, 0.5, false, 1600), (0.5, 0.5), &cfg),
            Effect::WindowMapSwitch(2)
        );
    }

    #[test]
    fn window_map_review_regressions() {
        let cfg = Config::default();
        // Missed lift, same ID regrab on the edge 600 ms
        // later: teleport recovery, slider grabs, no switch.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        assert_eq!(
            m.contact(tap_at(1, 0.95, 0.5, true, 1900), (0.5, 0.5), &cfg),
            Effect::SetLevel(Edge::Volume, 0.5)
        );
        assert!(m.map.is_none());
        m.lift();
        // Missed lift, center regrab far from the anchor:
        // fresh pend, quick lift taps, never switches.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        m.contact(tap_at(1, 0.78, 0.5, true, 1900), (0.5, 0.5), &cfg);
        assert!(m.map.is_none() && m.tap.is_some());
        assert_eq!(m.lift_contact(1, 2000, None, &cfg), Effect::CenterTap);
        // Lift queued during enumeration / before tiles can
        // be seen never switches, even slid to another tile.
        let mut m = Machine::default();
        m.arm();
        open_map(&mut m, &cfg, 8, 0);
        m.contact(tap_at(1, 0.575, 0.5, true, 1350), (0.5, 0.5), &cfg);
        assert_eq!(m.lift_contact(1, 1400, None, &cfg), Effect::WindowMapClosed);
        // Wandered contact held past the old lock expiry
        // stays locked while it keeps reporting: no late
        // map open, no tap on lift.
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.5, 0.5, true, 1000), (0.5, 0.5), &cfg);
        m.contact(tap_at(1, 0.56, 0.5, true, 1100), (0.5, 0.5), &cfg);
        for at in [1300, 1800, 2300, 2800] {
            assert_eq!(
                m.contact(tap_at(1, 0.56, 0.5, true, at), (0.5, 0.5), &cfg),
                Effect::None
            );
            assert!(m.map.is_none() && m.tap.is_none());
        }
        assert_eq!(m.lift_contact(1, 2900, None, &cfg), Effect::None);
        // Drift inside tap_movement before the dwell does
        // not preselect a tile: anchor is the dwell point.
        let wide = Config {
            tap_movement: 0.10,
            ..Config::default()
        };
        let mut m = Machine::default();
        m.arm();
        m.contact(tap_at(1, 0.43, 0.5, true, 1000), (0.5, 0.5), &wide);
        m.contact(tap_at(1, 0.50, 0.5, true, 1150), (0.5, 0.5), &wide);
        assert_eq!(
            m.contact(tap_at(1, 0.50, 0.5, true, 1300), (0.5, 0.5), &wide),
            Effect::WindowMapOpen
        );
        m.map_opened(8, 0, 1300);
        assert_eq!(m.map.map(|g| g.highlight), Some(0));
        assert_eq!(
            m.lift_contact(1, 1500, None, &wide),
            Effect::WindowMapClosed
        );
    }
}
