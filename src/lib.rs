//! NoPilot core logic. Pure, platform-free, unit-tested on any OS.
//! The Windows shell (hooks, Raw Input, overlay, audio, brightness)
//! lives in the binary and feeds contacts into this state machine.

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
    pub x: f32,
    pub y: f32,
    pub tip: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// Fraction of pad width that counts as an edge strip (each side).
    pub edge_fraction: f32,
    /// Slider travel multiplier. 1.0 = full pad height = full range.
    pub sensitivity: f32,
    /// Arm key: true = Copilot key (F23 sequence), false = hold Caps Lock.
    pub arm_copilot: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            edge_fraction: 0.12,
            sensitivity: 1.0,
            arm_copilot: true,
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

/// One armed sliding gesture. Relative control: the level moves by how
/// far the finger travels, so grabbing mid-edge never jumps the level.
#[derive(Debug, Clone, Copy)]
pub struct Slide {
    pub edge: Edge,
    start_y: f32,
    start_level: f32,
}

impl Slide {
    pub fn new(edge: Edge, contact: Contact, current_level: f32) -> Self {
        Self {
            edge,
            start_y: contact.y,
            start_level: current_level.clamp(0.0, 1.0),
        }
    }

    /// Level for the finger's current y. Up (smaller y) raises the level.
    pub fn level_at(&self, y: f32, cfg: &Config) -> f32 {
        let delta = (self.start_y - y) * cfg.sensitivity;
        (self.start_level + delta).clamp(0.0, 1.0)
    }
}

/// Arm/disarm state machine. Nothing fires while disarmed, ever:
/// contacts are ignored unless the arm key is held.
#[derive(Debug, Default)]
pub struct Machine {
    pub armed: bool,
    pub slide: Option<Slide>,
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
}

impl Machine {
    pub fn arm(&mut self) -> Effect {
        if self.armed {
            return Effect::None;
        }
        self.armed = true;
        Effect::Armed
    }

    pub fn disarm(&mut self) -> Effect {
        if !self.armed {
            return Effect::None;
        }
        self.armed = false;
        self.slide = None;
        Effect::Disarmed
    }

    /// Feed one contact. `levels` are the current (brightness, volume).
    pub fn contact(&mut self, c: Contact, levels: (f32, f32), cfg: &Config) -> Effect {
        if !self.armed {
            return Effect::None;
        }
        if !c.tip {
            self.slide = None;
            return Effect::None;
        }
        match self.slide {
            None => match edge_at(c.x, cfg) {
                Some(edge) => {
                    let level = match edge {
                        Edge::Brightness => levels.0,
                        Edge::Volume => levels.1,
                    };
                    self.slide = Some(Slide::new(edge, c, level));
                    Effect::SetLevel(edge, level)
                }
                None => Effect::None,
            },
            Some(slide) => Effect::SetLevel(slide.edge, slide.level_at(c.y, cfg)),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::default()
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
            x: 0.95,
            y: 0.5,
            tip: true,
        };
        assert_eq!(m.contact(c, (0.5, 0.5), &cfg()), Effect::None);
    }

    #[test]
    fn slide_is_relative_and_clamped() {
        let mut m = Machine::default();
        m.arm();
        // Grab right edge at y=0.8 while volume is 0.4: no jump.
        let grab = Contact {
            x: 0.95,
            y: 0.8,
            tip: true,
        };
        assert_eq!(
            m.contact(grab, (0.5, 0.4), &cfg()),
            Effect::SetLevel(Edge::Volume, 0.4)
        );
        // Slide up 0.3 of pad height: volume 0.7.
        let up = Contact {
            x: 0.9,
            y: 0.5,
            tip: true,
        };
        match m.contact(up, (0.5, 0.4), &cfg()) {
            Effect::SetLevel(Edge::Volume, v) => assert!((v - 0.7).abs() < 1e-6),
            other => panic!("unexpected {other:?}"),
        }
        // Slide past the top: clamps at 1.0.
        let top = Contact {
            x: 0.9,
            y: 0.0,
            tip: true,
        };
        assert_eq!(
            m.contact(top, (0.5, 0.4), &cfg()),
            Effect::SetLevel(Edge::Volume, 1.0)
        );
        // Lift ends the slide; next grab re-anchors.
        let lift = Contact {
            x: 0.9,
            y: 0.0,
            tip: false,
        };
        assert_eq!(m.contact(lift, (0.5, 1.0), &cfg()), Effect::None);
        assert!(m.slide.is_none());
    }

    #[test]
    fn disarm_clears_slide() {
        let mut m = Machine::default();
        m.arm();
        m.contact(
            Contact {
                x: 0.05,
                y: 0.5,
                tip: true,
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
    fn config_parse_and_clamp() {
        let c = Config::parse(
            "edge_fraction = 0.9\nsensitivity = 1.5\narm_key = \"caps\"\n# note\njunk",
        );
        assert_eq!(c.edge_fraction, 0.30);
        assert_eq!(c.sensitivity, 1.5);
        assert!(!c.arm_copilot);
        assert_eq!(Config::parse(""), Config::default());
    }

    #[test]
    fn normalize_axis() {
        assert_eq!(normalize(0, 0, 1000), 0.0);
        assert_eq!(normalize(500, 0, 1000), 0.5);
        assert_eq!(normalize(2000, 0, 1000), 1.0);
        assert_eq!(normalize(5, 10, 10), 0.0);
    }
}
