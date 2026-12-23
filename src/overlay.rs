//! Compact overlay shape pass: pure-Rust coverage rasterizer.
//!
//! Design: Opus 5.6 brainstorm ("Edges": the flyout is a picture of
//! the touchpad, vertical gradient slabs at the left/right edges,
//! hero number center) plus a separate Opus review (dimmed-hue idle
//! slabs, 40px gradient activity rings for CPU/Memory/Battery,
//! software rasterizer over Direct2D to protect the 2.4 MB idle
//! footprint). GDI draws text on top of these pixels; no webview,
//! no Direct2D, no GPU state, buffer freed after the fade.

use crate::Edge;

pub const OVERLAY_W: u32 = 280;
pub const OVERLAY_H: u32 = 168;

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

struct Slab {
    x: f32,
    level: f32,
    top: u32,
    bottom: u32,
    track: u32,
}

fn draw_slab(px: &mut [u32], width: u32, scale: f32, slab: &Slab) {
    let (x, y, w, h, r) = (
        slab.x * scale,
        12.0 * scale,
        44.0 * scale,
        144.0 * scale,
        12.0 * scale,
    );
    let fill_h = (144.0 * slab.level.clamp(0.0, 1.0)).round() * scale;
    let waterline = y + h - fill_h;
    let x0 = (x - 1.0).max(0.0) as u32;
    let x1 = ((x + w + 1.0) as u32).min(width);
    let y0 = (y - 1.0).max(0.0) as u32;
    let y1 = ((y + h + 1.0) as u32).min(OVERLAY_H * scale as u32 + 2);
    for j in y0..y1.min((px.len() as u32) / width) {
        for i in x0..x1 {
            let (fx, fy) = (i as f32 + 0.5, j as f32 + 0.5);
            let mask = coverage(rounded_rect_sdf(fx, fy, x, y, w, h, r));
            if mask <= 0.0 {
                continue;
            }
            let idx = (j * width + i) as usize;
            let mut color = unpack(px[idx]);
            color = blend(color, rgb(slab.track), mask);
            if fill_h > 0.0 {
                // Flat waterline, clipped to the slab mask. Gradient
                // anchored to full slab height, light top to deep
                // bottom, so the color at a given height never
                // changes as the level moves.
                let above = ((fy - waterline) + 0.5).clamp(0.0, 1.0);
                let t = ((fy - y) / h).clamp(0.0, 1.0);
                let grad = lerp(rgb(slab.top), rgb(slab.bottom), t);
                color = blend(color, grad, mask * above);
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

fn draw_ring(px: &mut [u32], width: u32, scale: f32, ring: &Ring) {
    let (cx, cy) = (ring.cx * scale, 92.0 * scale);
    let radius = 17.5 * scale;
    let half_stroke = 2.5 * scale;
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

/// Ring centers for the stats row. Battery absent: two rings
/// centered. Shared with the text pass so values sit in rings.
pub fn ring_centers(has_battery: bool) -> Vec<f32> {
    if has_battery {
        vec![88.0, 140.0, 192.0]
    } else {
        vec![114.0, 166.0]
    }
}

/// Render the shape pass at `scale` (dpi/96). Returns packed
/// 0x00RRGGBB pixels, row-major, OVERLAY_W*scale by OVERLAY_H*scale.
pub fn render(state: &OverlayState, scale: f32) -> (u32, u32, Vec<u32>) {
    let scale = scale.clamp(0.5, 4.0);
    let width = (OVERLAY_W as f32 * scale).round() as u32;
    let height = (OVERLAY_H as f32 * scale).round() as u32;
    let mut px = vec![0x1C1C1Eu32; (width * height) as usize];

    // No touch: both slabs full color. Touch: active full, other
    // dimmed in its own hue. Grey means muted only.
    let (bri, vol) = match state.active {
        None => (
            (0xFFB938, 0xFF7A0A, 0x3A3A3C),
            (0x64C2FF, 0x0A84FF, 0x3A3A3C),
        ),
        Some(Edge::Brightness) => (
            (0xFFB938, 0xFF7A0A, 0x3A3A3C),
            (0x426882, 0x1E4F82, 0x2C2C2E),
        ),
        Some(Edge::Volume) => (
            (0x806432, 0x804B20, 0x2C2C2E),
            (0x64C2FF, 0x0A84FF, 0x3A3A3C),
        ),
    };
    draw_slab(
        &mut px,
        width,
        scale,
        &Slab {
            x: 12.0,
            level: state.brightness,
            top: bri.0,
            bottom: bri.1,
            track: bri.2,
        },
    );
    let vol = if state.muted {
        (0x545458, 0x545458, 0x2C2C2E)
    } else {
        vol
    };
    draw_slab(
        &mut px,
        width,
        scale,
        &Slab {
            x: 224.0,
            level: state.volume,
            top: vol.0,
            bottom: vol.1,
            track: vol.2,
        },
    );

    let centers = ring_centers(state.battery_pct.is_some());
    let mut rings = vec![
        Ring {
            cx: centers[0],
            value: state.cpu_pct.map(|v| v as f32 / 100.0),
            top: 0xDA8FFF,
            bottom: 0xBF5AF2,
            track: 0x3D2848,
        },
        Ring {
            cx: centers[1],
            value: Some(state.memory_pct as f32 / 100.0),
            top: 0x70E0F0,
            bottom: 0x40C8E0,
            track: 0x233E45,
        },
    ];
    if let Some(batt) = state.battery_pct {
        let low = batt <= 20 && !state.charging;
        rings.push(Ring {
            cx: centers[2],
            value: Some(batt as f32 / 100.0),
            top: if low { 0xFF6961 } else { 0x6BE58A },
            bottom: if low { 0xFF3B30 } else { 0x30D158 },
            track: if low { 0x492424 } else { 0x20402A },
        });
    }
    for ring in &rings {
        draw_ring(&mut px, width, scale, ring);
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
        }
    }

    fn at(px: &[u32], w: u32, x: u32, y: u32) -> u32 {
        px[(y * w + x) as usize]
    }

    #[test]
    fn geometry_and_background() {
        let (w, h, px) = render(&state(), 1.0);
        assert_eq!((w, h), (280, 168));
        assert_eq!(at(&px, w, 140, 8), 0x1C1C1E);
    }

    #[test]
    fn slab_fill_gradient_and_waterline() {
        let (w, _, px) = render(&state(), 1.0);
        // Brightness 64%: waterline at y = 12 + 144 - 92 = 64.
        // Above: track. Below near bottom: deep orange.
        assert_eq!(at(&px, w, 34, 30), 0x3A3A3C);
        let bottom = at(&px, w, 34, 150);
        let (r, g, b) = ((bottom >> 16) & 0xFF, (bottom >> 8) & 0xFF, bottom & 0xFF);
        assert!(r > 240 && (100..160).contains(&g) && b < 40, "{bottom:06X}");
        // Volume dimmed while brightness active: blue but dark.
        let vol = at(&px, w, 246, 150);
        assert!((vol & 0xFF) > ((vol >> 16) & 0xFF), "{vol:06X}");
        assert!((vol >> 16) & 0xFF < 0x60, "{vol:06X}");
    }

    #[test]
    fn zero_and_full_slabs() {
        let mut s = state();
        s.brightness = 0.0;
        s.volume = 1.0;
        s.active = None;
        let (w, _, px) = render(&s, 1.0);
        assert_eq!(at(&px, w, 34, 150), 0x3A3A3C); // track only
        let top = at(&px, w, 246, 14);
        assert!((top & 0xFF) > 200, "{top:06X}"); // full blue at top
    }

    #[test]
    fn rings_drawn_with_tracks() {
        let (w, _, px) = render(&state(), 1.0);
        // CPU ring top point (88, 92-17=75): arc start, purple.
        let cpu_top = at(&px, w, 88, 75);
        assert!((cpu_top >> 16) & 0xFF > 150, "{cpu_top:06X}");
        // Memory 61%: bottom of ring is past sweep? 61% = 220deg,
        // bottom (180deg) is inside arc: cyan.
        let mem_bottom = at(&px, w, 140, 109);
        assert!((mem_bottom >> 8) & 0xFF > 150, "{mem_bottom:06X}");
        // Battery 84%: left point (270deg) beyond 302deg? 84% =
        // 302deg sweep, left point at 270 is inside: green.
        let batt_left = at(&px, w, 175, 92);
        assert!((batt_left >> 8) & 0xFF > 150, "{batt_left:06X}");
    }

    #[test]
    fn muted_grey_and_no_battery_centers() {
        let mut s = state();
        s.muted = true;
        s.battery_pct = None;
        assert_eq!(ring_centers(false), vec![114.0, 166.0]);
        let (w, _, px) = render(&s, 1.0);
        let vol = at(&px, w, 246, 150);
        let (r, g, b) = ((vol >> 16) & 0xFF, (vol >> 8) & 0xFF, vol & 0xFF);
        assert!(
            (r as i32 - g as i32).abs() <= 2 && (g as i32 - b as i32).abs() <= 6,
            "{vol:06X}"
        );
    }

    #[test]
    fn scale_two_doubles() {
        let (w, h, px) = render(&state(), 2.0);
        assert_eq!((w, h), (560, 336));
        assert_eq!(px.len(), (w * h) as usize);
    }
}
