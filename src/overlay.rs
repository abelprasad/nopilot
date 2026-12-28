//! Simple overlay shape pass: pure-Rust coverage rasterizer.
//!
//! Design: one dark card, two thin sliders, compact stats. The
//! v0.2.14 slabs + hero number read ugly on the real screen (hero
//! clipped, slabs garish), so v0.2.16 goes back to simple rows:
//! icon + name + percent over a 6px flat bar, a hairline, then
//! small colorful activity rings for CPU / Memory / Battery (the
//! rings were the nice touch), WiFi line under. Color lives only
//! in the bars and rings; text stays neutral. GDI draws text on
//! top of these pixels; no webview, no Direct2D, no GPU state.

use crate::Edge;

pub const OVERLAY_W: u32 = 300;
pub const OVERLAY_H: u32 = 204;
/// Extra card height for the now-playing row between the
/// sliders and the stats rings. The row always renders (dim
/// when nothing plays) so the card height never jumps.
pub const NOW_PLAYING_H: u32 = 24;
/// Now-playing text baseline (96-DPI px), shared with text pass.
pub const NOW_PLAYING_BASELINE: i32 = 114;
/// Ring center y (96-DPI px), shared with the text pass.
pub const RING_CY: f32 = 132.0;

/// Extra card height while Window map tiles replace the
/// rings/bottom row. Same with or without the now-playing
/// row, so opening the map grows the card by one fixed step.
pub const MAP_EXTRA_H: u32 = 26;
/// Tile size and gap (96-DPI px): 4 across fits the 300 px
/// card with 13 px margins, 2 rows under the sliders.
pub const TILE_W: f32 = 64.0;
pub const TILE_H: f32 = 52.0;
pub const TILE_GAP: f32 = 6.0;

pub fn overlay_h(now_playing: bool, map_open: bool) -> u32 {
    let base = if now_playing {
        OVERLAY_H + NOW_PLAYING_H
    } else {
        OVERLAY_H
    };
    if map_open {
        base + MAP_EXTRA_H
    } else {
        base
    }
}

/// Tile rect (x, y, w, h) in 96-DPI px, shared by the shape
/// pass and the text/icon pass. Fixed slots: slot i never
/// moves while the map is open, whatever the tile count.
pub fn tile_rect(index: usize, now_playing: bool) -> (f32, f32, f32, f32) {
    let top = if now_playing { 132.0 } else { 108.0 };
    let col = (index % crate::window_map::MAP_COLS) as f32;
    let row = (index / crate::window_map::MAP_COLS) as f32;
    (
        13.0 + col * (TILE_W + TILE_GAP),
        top + row * (TILE_H + TILE_GAP),
        TILE_W,
        TILE_H,
    )
}

/// Window map tiles for the shape pass. Text and icons are
/// drawn by the shell on top; this carries only geometry
/// state. `progress` is the open fade, 1 is static.
#[derive(Debug, Clone, Copy)]
pub struct MapView {
    pub count: usize,
    pub highlight: usize,
    pub current: usize,
    /// Bit i set: tile i is a minimized window, drawn dimmer.
    pub minimized_mask: u8,
    pub progress: f32,
}

pub fn ring_cy(now_playing: bool) -> f32 {
    if now_playing {
        RING_CY + NOW_PLAYING_H as f32
    } else {
        RING_CY
    }
}
/// Slider bar geometry (96-DPI px), shared with the text pass.
pub const BAR_X: f32 = 20.0;
pub const BAR_W: f32 = 260.0;
pub const BRI_BAR_Y: f32 = 38.0;
pub const VOL_BAR_Y: f32 = 82.0;

/// Tap flash ripple in the now-playing row. Progress 0..=1
/// over the flash; the ring expands around the glyph and
/// fades out. Paint-time only: a bounded annulus loop over
/// pixels that already exist, no extra buffer or cache.
#[derive(Debug, Clone, Copy)]
pub struct MediaFlash {
    pub ok: bool,
    pub progress: f32,
    /// Flick direction: 1 next, -1 previous, 0 tap. The
    /// ripple center travels that way as it expands.
    pub dir: i8,
}

/// Ease-out cubic: fast start, soft landing. One curve for
/// every overlay animation so they feel like one system.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Animation progress 0..=1 from a start tick. A zero start
/// (never armed) and a finished animation both read as 1,
/// the static state, so paint needs no special cases.
pub fn anim_progress(start_ms: u64, now_ms: u64, duration_ms: u64) -> f32 {
    if start_ms == 0 || duration_ms == 0 || now_ms >= start_ms + duration_ms {
        return 1.0;
    }
    if now_ms <= start_ms {
        return 0.0;
    }
    (now_ms - start_ms) as f32 / duration_ms as f32
}

#[derive(Debug, Clone, Copy)]
pub struct OverlayState {
    pub brightness: f32,
    pub volume: f32,
    pub active: Option<Edge>,
    pub muted: bool,
    pub cpu_pct: Option<u32>,
    pub memory_pct: u32,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    /// Show the now-playing row (card grows by NOW_PLAYING_H).
    pub now_playing: bool,
    /// Arm animation progress 0..=1: rings sweep from empty
    /// to their value, the now-playing row fades/slides in
    /// (text pass). 1.0 is the static card.
    pub arm_progress: f32,
    /// Tap ripple, when a flash is running.
    pub media_flash: Option<MediaFlash>,
    /// Window map tiles replacing rings/bottom row, when open.
    pub map: Option<MapView>,
}

type Rgb = (f32, f32, f32);

fn rgb(hex: u32) -> Rgb {
    (
        ((hex >> 16) & 0xFF) as f32,
        ((hex >> 8) & 0xFF) as f32,
        (hex & 0xFF) as f32,
    )
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    (
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
    )
}

fn blend(dst: Rgb, src: Rgb, alpha: f32) -> Rgb {
    lerp(dst, src, alpha.clamp(0.0, 1.0))
}

/// Coverage from a signed distance in pixels: 1 inside, 0 outside,
/// smooth across the one-pixel edge band.
fn coverage(dist: f32) -> f32 {
    (0.5 - dist).clamp(0.0, 1.0)
}

/// Signed distance to a rounded rect (negative inside).
fn rounded_rect_sdf(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w / 2.0;
    let cy = y + h / 2.0;
    let qx = (px - cx).abs() - (w / 2.0 - r);
    let qy = (py - cy).abs() - (h / 2.0 - r);
    let ax = qx.max(0.0);
    let ay = qy.max(0.0);
    (ax * ax + ay * ay).sqrt() + qx.max(qy).min(0.0) - r
}

struct Bar {
    y: f32,
    level: f32,
    active: bool,
    left: u32,
    right: u32,
}

fn draw_bar(px: &mut [u32], width: u32, scale: f32, bar: &Bar) {
    // Active bar grows 6 -> 8px around the same center line; text
    // never moves. Fill is flat, clipped
    // to the track, minimum one cap wide above zero.
    let h = if bar.active { 8.0 } else { 6.0 };
    let (x, y, w, hh, r) = (
        BAR_X * scale,
        (bar.y + (6.0 - h) / 2.0) * scale,
        BAR_W * scale,
        h * scale,
        (h / 2.0) * scale,
    );
    let level = bar.level.clamp(0.0, 1.0);
    let fill_w = if level <= 0.0 {
        0.0
    } else {
        (BAR_W * level).max(h) * scale
    };
    let x0 = (x - 1.0).max(0.0) as u32;
    let x1 = ((x + w + 1.0) as u32).min(width);
    let y0 = (y - 1.0).max(0.0) as u32;
    let y1 = ((y + hh + 1.0) as u32).min((px.len() as u32) / width);
    for j in y0..y1 {
        for i in x0..x1 {
            let (fx, fy) = (i as f32 + 0.5, j as f32 + 0.5);
            let mask = coverage(rounded_rect_sdf(fx, fy, x, y, w, hh, r));
            if mask <= 0.0 {
                continue;
            }
            let idx = (j * width + i) as usize;
            let mut color = unpack(px[idx]);
            color = blend(color, rgb(0x333336), mask);
            if fill_w > 0.0 {
                // Rounded fill cap: distance to the fill rect.
                let fill_mask = coverage(rounded_rect_sdf(fx, fy, x, y, fill_w, hh, r));
                let t = ((fx - x) / w).clamp(0.0, 1.0);
                let grad = lerp(rgb(bar.left), rgb(bar.right), t);
                color = blend(color, grad, mask.min(fill_mask));
            }
            px[idx] = pack(color);
        }
    }
}

struct Ring {
    cx: f32,
    value: Option<f32>, // 0..=1
    top: u32,
    bottom: u32,
    track: u32,
}

fn draw_ring(px: &mut [u32], width: u32, scale: f32, ring: &Ring, cy_base: f32) {
    let (cx, cy) = (ring.cx * scale, cy_base * scale);
    let radius = 20.0 * scale;
    let half_stroke = 2.0 * scale;
    let extent = radius + half_stroke + 1.0;
    let x0 = (cx - extent).max(0.0) as u32;
    let x1 = ((cx + extent) as u32).min(width);
    let y0 = (cy - extent).max(0.0) as u32;
    let y1 = ((cy + extent) as u32).min((px.len() as u32) / width);
    // Round caps close the gap early near full: cap sweep at 340
    // degrees for 1-99, only 100 draws a closed ring.
    let sweep = ring.value.map(|v| {
        if v >= 0.999 {
            360.0
        } else {
            (v.clamp(0.0, 1.0) * 360.0).min(340.0)
        }
    });
    for j in y0..y1 {
        for i in x0..x1 {
            let (fx, fy) = (i as f32 + 0.5, j as f32 + 0.5);
            let (dx, dy) = (fx - cx, fy - cy);
            let dist = (dx * dx + dy * dy).sqrt();
            let annulus = (dist - radius).abs() - half_stroke;
            let track_cov = coverage(annulus);
            if track_cov <= 0.0 {
                continue;
            }
            let idx = (j * width + i) as usize;
            let mut color = unpack(px[idx]);
            color = blend(color, rgb(ring.track), track_cov);
            if let Some(sweep) = sweep {
                if sweep > 0.0 {
                    // Angle clockwise from 12 o'clock.
                    let mut ang = dx.atan2(-dy).to_degrees();
                    if ang < 0.0 {
                        ang += 360.0;
                    }
                    let in_arc = ang <= sweep;
                    // Round caps at start (top) and end of sweep.
                    let cap = |deg: f32| {
                        let rad = deg.to_radians();
                        let (ex, ey) = (cx + radius * rad.sin(), cy - radius * rad.cos());
                        ((fx - ex).powi(2) + (fy - ey).powi(2)).sqrt() - half_stroke
                    };
                    let arc_dist = if in_arc {
                        annulus.min(cap(0.0)).min(cap(sweep))
                    } else {
                        cap(0.0).min(cap(sweep))
                    };
                    let t = ((fy - (cy - radius)) / (2.0 * radius)).clamp(0.0, 1.0);
                    let grad = lerp(rgb(ring.top), rgb(ring.bottom), t);
                    color = blend(color, grad, coverage(arc_dist));
                }
            }
            px[idx] = pack(color);
        }
    }
}

fn pack(c: Rgb) -> u32 {
    let r = c.0.clamp(0.0, 255.0).round() as u32;
    let g = c.1.clamp(0.0, 255.0).round() as u32;
    let b = c.2.clamp(0.0, 255.0).round() as u32;
    (r << 16) | (g << 8) | b
}

fn unpack(v: u32) -> Rgb {
    rgb(v)
}

/// Compact uptime: "45m", "3h 12m", "2d 4h". Seconds never
/// shown; the overlay is a glance, not a stopwatch.
pub fn format_uptime(ms: u64) -> String {
    let mins = ms / 60_000;
    if mins < 60 {
        format!("{mins}m")
    } else if mins < 60 * 24 {
        format!("{}h {}m", mins / 60, mins % 60)
    } else {
        format!("{}d {}h", mins / (60 * 24), (mins % (60 * 24)) / 60)
    }
}

/// Ring value text: percent with its sign ("7%", "78%", "100%"),
/// en dash when the stat is not sampled yet. The sign is part of
/// the value so the circles read the same as the slider percents.
pub fn ring_value_text(value: Option<u32>) -> String {
    match value {
        Some(v) => format!("{v}%"),
        None => "\u{2013}".into(),
    }
}

/// Exact physical-memory percent in use. MEMORYSTATUSEX
/// dwMemoryLoad is documented as approximate; total/avail is not.
pub fn ram_pct(total: u64, avail: u64) -> u32 {
    if total == 0 {
        return 0;
    }
    let used = total.saturating_sub(avail);
    ((used * 100 + total / 2) / total).min(100) as u32
}

/// CPU busy percent between two GetSystemTimes samples. Kernel
/// time includes idle, so total = kernel + user and busy =
/// total - idle. Returns None on a zero-length interval.
pub fn cpu_pct(prev: (u64, u64, u64), cur: (u64, u64, u64)) -> Option<u32> {
    let total = cur.1.saturating_sub(prev.1) + cur.2.saturating_sub(prev.2);
    if total == 0 {
        return None;
    }
    let idle = cur.0.saturating_sub(prev.0);
    let busy = total.saturating_sub(idle);
    Some(((busy * 100 + total / 2) / total).min(100) as u32)
}

/// Packed pixel for a 32bpp top-down DIB. The rasterizer packs
/// 0x00RRGGBB; in little-endian DIB memory that same u32 is stored
/// B,G,R,X, which is exactly the DIB channel order, so the value
/// passes through unchanged. Swapping R and B here turned the
/// amber brightness bar blue and the blue volume bar brown on
/// the real screen (v0.2.16 screenshot).
pub fn dib_pixel(rgb: u32) -> u32 {
    rgb & 0x00FF_FFFF
}

/// Ring centers for the stats row. Battery absent: two rings
/// centered. Shared with the text pass so values sit in rings.
pub fn ring_centers(has_battery: bool) -> Vec<f32> {
    if has_battery {
        vec![63.0, 150.0, 237.0]
    } else {
        vec![107.0, 193.0]
    }
}

/// Expanding ring around the now-playing glyph. Green for a
/// tap that fired, grey for a no-op or failure dim flash.
/// Alpha fades to zero at progress 1, so the last frame is
/// already the static card.
fn draw_flash_ripple(px: &mut [u32], width: u32, scale: f32, flash: MediaFlash) {
    let progress = flash.progress.clamp(0.0, 1.0);
    let alpha = (1.0 - progress) * 0.55;
    if alpha <= 0.0 {
        return;
    }
    let cx = (28.0 + flash.dir as f32 * 10.0 * ease_out_cubic(progress)) * scale;
    let cy = (NOW_PLAYING_BASELINE as f32 - 6.0) * scale;
    let radius = (5.0 + 9.0 * ease_out_cubic(progress)) * scale;
    let half_stroke = 1.0 * scale;
    let extent = radius + half_stroke + 1.0;
    let height = (px.len() as u32) / width;
    let x0 = (cx - extent).max(0.0) as u32;
    let x1 = ((cx + extent) as u32).min(width);
    let y0 = (cy - extent).max(0.0) as u32;
    let y1 = ((cy + extent) as u32).min(height);
    let color = rgb(if flash.ok { 0x30D158 } else { 0x636366 });
    for j in y0..y1 {
        for i in x0..x1 {
            let (fx, fy) = (i as f32 + 0.5, j as f32 + 0.5);
            let dist = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let cov = coverage((dist - radius).abs() - half_stroke);
            if cov <= 0.0 {
                continue;
            }
            let idx = (j * width + i) as usize;
            px[idx] = pack(blend(unpack(px[idx]), color, cov * alpha));
        }
    }
}

/// Tile backgrounds, highlight outline, current dot. The
/// highlight is an accent outline plus a lighter fill; the
/// current window gets a green dot so dwell+lift no-op is
/// visible before the finger moves.
fn draw_tiles(px: &mut [u32], width: u32, scale: f32, state: &OverlayState, map: MapView) {
    let height = (px.len() as u32) / width;
    let fade = ease_out_cubic(map.progress);
    for i in 0..map.count.min(8) {
        let (tx, ty, tw, th) = tile_rect(i, state.now_playing);
        let (x, y, w, h) = (tx * scale, ty * scale, tw * scale, th * scale);
        let r = 10.0 * scale;
        let highlighted = i == map.highlight;
        let minimized = map.minimized_mask & (1 << i) != 0;
        let fill = if highlighted {
            rgb(0x3A3A3C)
        } else if minimized {
            rgb(0x232325)
        } else {
            rgb(0x2C2C2E)
        };
        let fill = lerp(rgb(0x1C1C1E), fill, fade);
        let x0 = (x - 2.0).max(0.0) as u32;
        let x1 = ((x + w + 2.0) as u32).min(width);
        let y0 = (y - 2.0).max(0.0) as u32;
        let y1 = ((y + h + 2.0) as u32).min(height);
        for j in y0..y1 {
            for i2 in x0..x1 {
                let (fx, fy) = (i2 as f32 + 0.5, j as f32 + 0.5);
                let dist = rounded_rect_sdf(fx, fy, x, y, w, h, r);
                let mask = coverage(dist);
                if mask <= 0.0 && !highlighted {
                    continue;
                }
                let idx = (j * width + i2) as usize;
                let mut color = blend(unpack(px[idx]), fill, mask);
                if highlighted {
                    // 2 px outline just inside the tile edge.
                    let outline = coverage(dist.abs() - 1.0 * scale);
                    color = blend(color, rgb(0x0A84FF), outline * fade);
                }
                if i == map.current {
                    // Current dot, top-right corner of the tile,
                    // clear of icon/title/app text below it.
                    let (cx, cy) = (x + w - 8.0 * scale, y + 8.0 * scale);
                    let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                    color = blend(color, rgb(0x30D158), coverage(d - 2.5 * scale) * fade);
                }
                px[idx] = pack(color);
            }
        }
    }
}

/// Render the shape pass at `scale` (dpi/96). Returns packed
/// 0x00RRGGBB pixels, row-major, OVERLAY_W*scale by OVERLAY_H*scale.
pub fn render(state: &OverlayState, scale: f32) -> (u32, u32, Vec<u32>) {
    let scale = scale.clamp(0.5, 4.0);
    let width = (OVERLAY_W as f32 * scale).round() as u32;
    let height = (overlay_h(state.now_playing, state.map.is_some()) as f32 * scale).round() as u32;
    let mut px = vec![0x1C1C1Eu32; (width * height) as usize];

    // Hairline between sliders and stats.
    let hy = ((100.0
        + if state.now_playing {
            NOW_PLAYING_H as f32
        } else {
            0.0
        })
        * scale)
        .round() as u32;
    let hx0 = (BAR_X * scale).round() as u32;
    let hx1 = ((BAR_X + BAR_W) * scale).round() as u32;
    if hy < height {
        for i in hx0..hx1.min(width) {
            px[(hy * width + i) as usize] = 0x2C2C2E;
        }
    }

    // Rest: both bars full color. Sliding: active full, other
    // dimmed in its own hue. Grey means muted only.
    let (bri, vol) = match state.active {
        None => ((0xFF9F0A, 0xFF9F0A), (0x0A84FF, 0x0A84FF)),
        Some(Edge::Brightness) => ((0xFF9F0A, 0xFF9F0A), (0x35699E, 0x35699E)),
        Some(Edge::Volume) => ((0x9A6E24, 0x9A6E24), (0x0A84FF, 0x0A84FF)),
    };
    draw_bar(
        &mut px,
        width,
        scale,
        &Bar {
            y: BRI_BAR_Y,
            level: state.brightness,
            active: state.active == Some(Edge::Brightness),
            left: bri.0,
            right: bri.1,
        },
    );
    let vol = if state.muted {
        (0x636366, 0x636366)
    } else {
        vol
    };
    draw_bar(
        &mut px,
        width,
        scale,
        &Bar {
            y: VOL_BAR_Y,
            level: state.volume,
            active: state.active == Some(Edge::Volume),
            left: vol.0,
            right: vol.1,
        },
    );

    if state.now_playing {
        if let Some(flash) = state.media_flash {
            draw_flash_ripple(&mut px, width, scale, flash);
        }
    }

    if let Some(map) = state.map {
        draw_tiles(&mut px, width, scale, state, map);
        return (width, height, px);
    }

    // Rings sweep in on arm; values are real, only the arc
    // length animates. Static once arm_progress reaches 1.
    let sweep = ease_out_cubic(state.arm_progress);
    let centers = ring_centers(state.battery_pct.is_some());
    let mut rings = vec![
        Ring {
            cx: centers[0],
            value: state.cpu_pct.map(|v| v as f32 / 100.0 * sweep),
            top: 0xBF5AF2,
            bottom: 0xBF5AF2,
            track: 0x3D2848,
        },
        Ring {
            cx: centers[1],
            value: Some(state.memory_pct as f32 / 100.0 * sweep),
            top: 0x64D2FF,
            bottom: 0x64D2FF,
            track: 0x233E45,
        },
    ];
    if let Some(batt) = state.battery_pct {
        let low = batt <= 20 && !state.charging;
        rings.push(Ring {
            cx: centers[2],
            value: Some(batt as f32 / 100.0 * sweep),
            top: if low { 0xFF453A } else { 0x30D158 },
            bottom: if low { 0xFF453A } else { 0x30D158 },
            track: if low { 0x492424 } else { 0x20402A },
        });
    }
    for ring in &rings {
        draw_ring(&mut px, width, scale, ring, ring_cy(state.now_playing));
    }
    (width, height, px)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> OverlayState {
        OverlayState {
            brightness: 0.64,
            volume: 0.38,
            active: Some(Edge::Brightness),
            muted: false,
            cpu_pct: Some(23),
            memory_pct: 61,
            battery_pct: Some(84),
            charging: true,
            now_playing: false,
            arm_progress: 1.0,
            media_flash: None,
            map: None,
        }
    }

    fn at(px: &[u32], w: u32, x: u32, y: u32) -> u32 {
        px[(y * w + x) as usize]
    }

    #[test]
    fn geometry_and_background() {
        let (w, h, px) = render(&state(), 1.0);
        assert_eq!((w, h), (300, 204));
        assert_eq!(at(&px, w, 150, 8), 0x1C1C1E);
        assert_eq!(at(&px, w, 150, 100), 0x2C2C2E); // hairline
    }

    #[test]
    fn bars_fill_flat_and_dimming() {
        let (w, _, px) = render(&state(), 1.0);
        // Brightness 64% active: fill to x=20+166=186 at bar center
        // y=41. Inside fill: amber. Past fill: track.
        let fill = at(&px, w, 100, 41);
        let (r, g, b) = ((fill >> 16) & 0xFF, (fill >> 8) & 0xFF, fill & 0xFF);
        assert!(r > 240 && (140..180).contains(&g) && b < 40, "{fill:06X}");
        assert_eq!(at(&px, w, 260, 41), 0x333336);
        // Volume dimmed while brightness active: blue but dark.
        let vol = at(&px, w, 60, 85);
        assert!((vol & 0xFF) > ((vol >> 16) & 0xFF), "{vol:06X}");
        assert!((vol >> 16) & 0xFF < 0x60, "{vol:06X}");
    }

    #[test]
    fn zero_and_full_bars() {
        let mut s = state();
        s.brightness = 0.0;
        s.volume = 1.0;
        s.active = None;
        let (w, _, px) = render(&s, 1.0);
        assert_eq!(at(&px, w, 60, 41), 0x333336); // track only
        let end = at(&px, w, 272, 85);
        assert!((end & 0xFF) > 200, "{end:06X}"); // full blue end
    }

    #[test]
    fn rings_drawn_with_tracks() {
        let (w, _, px) = render(&state(), 1.0);
        // CPU ring top point (63, 132-20=112): arc start, purple.
        let cpu_top = at(&px, w, 63, 112);
        assert!((cpu_top >> 16) & 0xFF > 150, "{cpu_top:06X}");
        // Memory 61%: bottom of ring (180deg) inside 220deg sweep.
        let mem_bottom = at(&px, w, 150, 152);
        assert!((mem_bottom >> 8) & 0xFF > 150, "{mem_bottom:06X}");
        // Battery 84%: left point (270deg) inside 302deg sweep.
        let batt_left = at(&px, w, 217, 132);
        assert!((batt_left >> 8) & 0xFF > 150, "{batt_left:06X}");
    }

    #[test]
    fn muted_grey_and_no_battery_centers() {
        let mut s = state();
        s.muted = true;
        s.battery_pct = None;
        assert_eq!(ring_centers(false), vec![107.0, 193.0]);
        let (w, _, px) = render(&s, 1.0);
        let vol = at(&px, w, 60, 85);
        let (r, g, b) = ((vol >> 16) & 0xFF, (vol >> 8) & 0xFF, vol & 0xFF);
        assert!(
            (r as i32 - g as i32).abs() <= 4 && (g as i32 - b as i32).abs() <= 8,
            "{vol:06X}"
        );
    }

    #[test]
    fn dib_pixel_keeps_amber_amber_and_blue_blue() {
        // Regression: v0.2.16 swapped R/B in the DIB copy, so the
        // amber brightness bar rendered blue and the blue volume
        // bar rendered brown on the real screen.
        assert_eq!(dib_pixel(0xFF9F0A), 0xFF9F0A);
        assert_eq!(dib_pixel(0x0A84FF), 0x0A84FF);
        assert_eq!(dib_pixel(0x64D2FF), 0x64D2FF); // memory cyan
    }

    #[test]
    fn uptime_compact() {
        assert_eq!(format_uptime(0), "0m");
        assert_eq!(format_uptime(45 * 60_000), "45m");
        assert_eq!(format_uptime((3 * 60 + 12) * 60_000), "3h 12m");
        assert_eq!(format_uptime((2 * 24 * 60 + 4 * 60 + 30) * 60_000), "2d 4h");
    }

    #[test]
    fn ring_values_carry_percent_sign() {
        assert_eq!(ring_value_text(Some(7)), "7%");
        assert_eq!(ring_value_text(Some(78)), "78%");
        assert_eq!(ring_value_text(Some(100)), "100%");
        assert_eq!(ring_value_text(None), "\u{2013}");
    }

    #[test]
    fn stats_math_exact() {
        assert_eq!(ram_pct(16_000, 4_000), 75);
        assert_eq!(ram_pct(0, 0), 0);
        // idle 40, kernel 60 (incl idle), user 40: total 100, busy 60.
        assert_eq!(cpu_pct((0, 0, 0), (40, 60, 40)), Some(60));
        assert_eq!(cpu_pct((1, 2, 3), (1, 2, 3)), None);
    }

    #[test]
    fn now_playing_row_grows_card_and_shifts_rings() {
        let mut s = state();
        s.now_playing = true;
        assert_eq!(overlay_h(true, false), 228);
        assert_eq!(ring_cy(true), 156.0);
        let (w, h, px) = render(&s, 1.0);
        assert_eq!((w, h), (300, 228));
        assert_eq!(at(&px, w, 150, 124), 0x2C2C2E); // hairline shifted
                                                    // CPU ring top point moves 112 -> 136.
        let cpu_top = at(&px, w, 63, 136);
        assert!((cpu_top >> 16) & 0xFF > 150, "{cpu_top:06X}");
        // Row band itself is plain card background; text pass
        // draws glyph + title on top.
        assert_eq!(at(&px, w, 150, 110), 0x1C1C1E);
    }

    #[test]
    fn animation_math_static_at_rest() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5, "ease-out runs ahead early");
        assert_eq!(anim_progress(0, 5000, 300), 1.0);
        assert_eq!(anim_progress(1000, 1000, 300), 0.0);
        assert_eq!(anim_progress(1000, 1150, 300), 0.5);
        assert_eq!(anim_progress(1000, 9999, 300), 1.0);
    }

    #[test]
    fn rings_sweep_on_arm_then_static() {
        // Mid-sweep the CPU arc is shorter than at rest; at
        // progress 1 the render is pixel-identical to static.
        let mut s = state();
        let (_, _, full) = render(&s, 1.0);
        s.arm_progress = 0.0;
        let (w, _, empty) = render(&s, 1.0);
        // CPU ring top point: arc color at rest, track at 0.
        assert_ne!(at(&full, w, 63, 112), at(&empty, w, 63, 112));
        s.arm_progress = 1.0;
        let (_, _, done) = render(&s, 1.0);
        assert_eq!(full, done, "finished sweep must be the static card");
    }

    #[test]
    fn tap_ripple_expands_and_fades_to_static() {
        let mut s = state();
        s.now_playing = true;
        let (w, _, plain) = render(&s, 1.0);
        s.media_flash = Some(MediaFlash {
            ok: true,
            progress: 0.5,
            dir: 0,
        });
        let (_, _, rippled) = render(&s, 1.0);
        assert_ne!(plain, rippled, "mid-flash ripple must draw");
        // Ripple stays in the row band: sliders above and
        // rings below the hairline are untouched.
        assert_eq!(plain[..(92 * w) as usize], rippled[..(92 * w) as usize]);
        assert_eq!(plain[(124 * w) as usize..], rippled[(124 * w) as usize..]);
        // Progress 1 is already the static card, no pop at end.
        s.media_flash = Some(MediaFlash {
            ok: true,
            progress: 1.0,
            dir: 0,
        });
        let (_, _, faded) = render(&s, 1.0);
        assert_eq!(plain, faded);
        // No row, no ripple.
        s.now_playing = false;
        s.media_flash = Some(MediaFlash {
            ok: false,
            progress: 0.5,
            dir: 1,
        });
        let (_, _, norow) = render(&s, 1.0);
        s.media_flash = None;
        let (_, _, norow_plain) = render(&s, 1.0);
        assert_eq!(norow, norow_plain);
    }

    #[test]
    fn scale_two_doubles() {
        let (w, h, px) = render(&state(), 2.0);
        assert_eq!((w, h), (600, 408));
        assert_eq!(px.len(), (w * h) as usize);
    }

    #[test]
    fn window_map_tiles_grow_card_and_highlight() {
        let mut s = state();
        s.now_playing = true;
        assert_eq!(overlay_h(true, true), 254);
        assert_eq!(overlay_h(false, true), 230);
        s.map = Some(MapView {
            count: 8,
            highlight: 1,
            current: 0,
            minimized_mask: 0b100,
            progress: 1.0,
        });
        let (w, h, px) = render(&s, 1.0);
        assert_eq!((w, h), (300, 254));
        // Tile 0 center: plain tile fill, no rings drawn.
        let (tx, ty, tw, th) = tile_rect(0, true);
        assert_eq!((tx, ty, tw, th), (13.0, 132.0, 64.0, 52.0));
        assert_eq!(at(&px, w, 45, 150), 0x2C2C2E);
        // Highlighted tile 1: lighter fill, blue outline on edge.
        assert_eq!(at(&px, w, 115, 150), 0x3A3A3C);
        let edge = at(&px, w, 83, 158);
        assert!((edge & 0xFF) > 180, "outline blue: {edge:06X}");
        // Minimized tile 2 dimmer than a normal tile.
        assert_eq!(at(&px, w, 185, 150), 0x232325);
        // Current dot at tile 0 top-right is green.
        let dot = at(&px, w, 69, 140);
        assert!((dot >> 8) & 0xFF > 150, "current dot: {dot:06X}");
        // Second row slot fixed; empty slots stay card bg.
        s.map = Some(MapView {
            count: 5,
            highlight: 4,
            current: 0,
            minimized_mask: 0,
            progress: 1.0,
        });
        let (_, _, px) = render(&s, 1.0);
        assert_eq!(at(&px, w, 45, 208), 0x3A3A3C); // tile 4 highlighted
        assert_eq!(at(&px, w, 115, 208), 0x1C1C1E); // slot 5 empty
                                                    // Fade start is the plain card in the tile area.
        s.map = Some(MapView {
            count: 8,
            highlight: 0,
            current: 0,
            minimized_mask: 0,
            progress: 0.0,
        });
        let (_, _, px) = render(&s, 1.0);
        assert_eq!(at(&px, w, 45, 150), 0x1C1C1E);
    }
}
