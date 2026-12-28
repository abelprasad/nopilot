//! Render overlay shape-pass states to a PPM for visual proof.
//! Text is drawn by GDI on Windows; the mock script adds it.
use nopilot::overlay::{render, MapView, OverlayState};
use nopilot::Edge;

fn main() {
    let states = [
        OverlayState {
            brightness: 0.64,
            volume: 0.38,
            active: Some(Edge::Brightness),
            muted: false,
            cpu_pct: Some(23),
            memory_pct: 61,
            battery_pct: Some(84),
            now_playing: false,
            arm_progress: 1.0,
            media_flash: None,
            map: None,
            charging: true,
        },
        OverlayState {
            brightness: 0.95,
            volume: 0.88,
            active: Some(Edge::Volume),
            muted: false,
            cpu_pct: Some(8),
            memory_pct: 70,
            battery_pct: Some(80),
            now_playing: false,
            arm_progress: 1.0,
            media_flash: None,
            map: None,
            charging: false,
        },
        OverlayState {
            brightness: 0.40,
            volume: 0.50,
            active: None,
            muted: true,
            cpu_pct: None,
            memory_pct: 45,
            battery_pct: Some(15),
            now_playing: false,
            arm_progress: 1.0,
            media_flash: None,
            map: None,
            charging: false,
        },
        OverlayState {
            brightness: 0.64,
            volume: 0.38,
            active: None,
            muted: false,
            cpu_pct: Some(23),
            memory_pct: 61,
            battery_pct: Some(84),
            now_playing: true,
            arm_progress: 1.0,
            media_flash: None,
            map: Some(MapView {
                count: 8,
                highlight: 2,
                current: 0,
                minimized_mask: 0b0010_0000,
                progress: 1.0,
            }),
            charging: true,
        },
    ];
    let scale = 2.0;
    let (w, _, _) = render(&states[0], scale);
    let gap = 24u32;
    let total_h: u32 =
        states.iter().map(|s| render(s, scale).1).sum::<u32>() + gap * (states.len() as u32 - 1);
    let mut out = format!("P6\n{w} {total_h}\n255\n").into_bytes();
    for (i, s) in states.iter().enumerate() {
        let (_, _, px) = render(s, scale);
        for v in &px {
            out.extend_from_slice(&[
                ((v >> 16) & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                (v & 0xFF) as u8,
            ]);
        }
        if i + 1 < states.len() {
            for _ in 0..w * gap {
                out.extend_from_slice(&[40, 40, 40]);
            }
        }
    }
    std::fs::write(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "overlay-mock.ppm".into()),
        out,
    )
    .unwrap();
}
