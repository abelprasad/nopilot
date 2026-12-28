//! Window map core: pure logic, no Win32. The shell enumerates
//! windows into synthetic records, this module decides which ones
//! alt-tab would show, where a slide lands in the tile grid, and
//! how titles and app names are capped. Titles live in memory
//! only while the map is open; nothing here logs or persists.

/// Tiles are laid out four across, at most two rows.
pub const MAP_COLS: usize = 4;
/// Stored window titles are capped here (chars). The tile shows
/// far less; the cap only bounds memory for pathological titles.
pub const TITLE_CAP: usize = 200;
/// Slide travel that moves the highlight one tile right/left,
/// fraction of pad width. Relative from the dwell anchor, like
/// the sliders: where the finger landed means nothing.
pub const MAP_STEP_X: f32 = 0.14;
/// Slide travel that moves the highlight one row, fraction of
/// pad height. Rows are taller steps than columns are wide.
pub const MAP_STEP_Y: f32 = 0.20;

/// One enumerated window, reduced to the facts the alt-tab
/// filter needs. The shell fills this from Win32; tests build
/// synthetic records so the filter is proven without a desktop.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowRecord {
    pub visible: bool,
    pub title_len: usize,
    /// DWMWA_CLOAKED != 0: other virtual desktop, suspended UWP.
    pub cloaked: bool,
    pub toolwindow: bool,
    pub appwindow: bool,
    /// Has an owner window (GW_OWNER non-null).
    pub has_owner: bool,
    pub own_process: bool,
    /// Shell windows: Progman, WorkerW, Shell_TrayWnd.
    pub shell: bool,
    pub minimized: bool,
}

/// Alt-tab eligibility. Minimized windows count (alt-tab shows
/// them); cloaked, untitled, hidden, own, and shell windows do
/// not. A tool window or an owned window only counts when it
/// explicitly asks for a taskbar button (WS_EX_APPWINDOW).
pub fn eligible(record: &WindowRecord) -> bool {
    if !record.visible || record.title_len == 0 || record.cloaked {
        return false;
    }
    if record.own_process || record.shell {
        return false;
    }
    if (record.toolwindow || record.has_owner) && !record.appwindow {
        return false;
    }
    true
}

/// Rows the grid needs for `count` tiles (1 or 2 at the cap).
pub fn map_rows(count: usize) -> usize {
    count.div_ceil(MAP_COLS).max(1)
}

/// Highlight after sliding `dx`/`dy` (pad fractions) from the
/// dwell anchor. The anchor tile is the current window, so a
/// dwell with no slide highlights it and lift is a no-op.
/// Travel rounds to whole tiles and clamps at the grid edges;
/// a short last row clamps to its final tile.
pub fn map_highlight(count: usize, current: usize, dx: f32, dy: f32) -> usize {
    if count == 0 {
        return 0;
    }
    let current = current.min(count - 1);
    let cols = MAP_COLS.min(count);
    let rows = map_rows(count);
    let col = (current % MAP_COLS) as i32 + (dx / MAP_STEP_X).round() as i32;
    let row = (current / MAP_COLS) as i32 + (dy / MAP_STEP_Y).round() as i32;
    let col = col.clamp(0, cols as i32 - 1) as usize;
    let row = row.clamp(0, rows as i32 - 1) as usize;
    (row * MAP_COLS + col).min(count - 1)
}

/// Cap a window title for storage, by chars so a multi-byte
/// title never splits mid-character.
pub fn cap_title(title: &str) -> String {
    title.chars().take(TITLE_CAP).collect()
}

/// App name from an exe path: "C:\\...\\brave.exe" -> "brave".
/// Empty or extension-only paths give an empty name; the tile
/// then shows the title alone. Never the full path.
pub fn app_name_from_path(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    let stem = stem.strip_suffix(".EXE").unwrap_or(stem);
    stem.chars().take(32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> WindowRecord {
        WindowRecord {
            visible: true,
            title_len: 12,
            ..WindowRecord::default()
        }
    }

    #[test]
    fn filter_keeps_normal_and_minimized_windows() {
        assert!(eligible(&record()));
        let mut minimized = record();
        minimized.minimized = true;
        assert!(eligible(&minimized), "alt-tab includes minimized");
    }

    #[test]
    fn filter_drops_hidden_untitled_cloaked_own_shell() {
        for mutate in [
            |r: &mut WindowRecord| r.visible = false,
            |r: &mut WindowRecord| r.title_len = 0,
            |r: &mut WindowRecord| r.cloaked = true,
            |r: &mut WindowRecord| r.own_process = true,
            |r: &mut WindowRecord| r.shell = true,
        ] {
            let mut r = record();
            mutate(&mut r);
            assert!(!eligible(&r));
        }
    }

    #[test]
    fn filter_toolwindow_and_owner_need_appwindow() {
        let mut tool = record();
        tool.toolwindow = true;
        assert!(!eligible(&tool));
        tool.appwindow = true;
        assert!(eligible(&tool));

        let mut owned = record();
        owned.has_owner = true;
        assert!(!eligible(&owned));
        owned.appwindow = true;
        assert!(eligible(&owned));
    }

    #[test]
    fn highlight_starts_on_current_and_slides_by_tiles() {
        // 8 tiles, current first: no slide stays, right steps
        // across the top row, down steps to the second row.
        assert_eq!(map_highlight(8, 0, 0.0, 0.0), 0);
        assert_eq!(map_highlight(8, 0, MAP_STEP_X, 0.0), 1);
        assert_eq!(map_highlight(8, 0, 3.0 * MAP_STEP_X, 0.0), 3);
        assert_eq!(map_highlight(8, 0, 0.0, MAP_STEP_Y), 4);
        assert_eq!(map_highlight(8, 0, 2.0 * MAP_STEP_X, MAP_STEP_Y), 6);
        // Half a step rounds to the next tile; under half stays.
        assert_eq!(map_highlight(8, 0, MAP_STEP_X * 0.49, 0.0), 0);
        assert_eq!(map_highlight(8, 0, MAP_STEP_X * 0.51, 0.0), 1);
        // Sliding back to the anchor returns to current.
        assert_eq!(map_highlight(8, 5, -MAP_STEP_X, -MAP_STEP_Y), 0);
    }

    #[test]
    fn highlight_clamps_at_edges_and_short_rows() {
        // Far slides clamp, never wrap.
        assert_eq!(map_highlight(8, 0, 2.0, 2.0), 7);
        assert_eq!(map_highlight(8, 7, -2.0, -2.0), 0);
        // 6 tiles: bottom row has 2, sliding right clamps to 5.
        assert_eq!(map_highlight(6, 0, 3.0 * MAP_STEP_X, MAP_STEP_Y), 5);
        // 3 tiles: one row, vertical slide does nothing.
        assert_eq!(map_highlight(3, 1, 0.0, MAP_STEP_Y), 1);
        assert_eq!(map_highlight(3, 1, MAP_STEP_X, 0.0), 2);
        // Degenerate counts fail safe.
        assert_eq!(map_highlight(0, 0, 1.0, 1.0), 0);
        assert_eq!(map_highlight(1, 0, 1.0, 1.0), 0);
    }

    #[test]
    fn title_cap_and_app_name() {
        let long = "x".repeat(500);
        assert_eq!(cap_title(&long).chars().count(), TITLE_CAP);
        let unicode = "\u{1F600}".repeat(300);
        assert_eq!(cap_title(&unicode).chars().count(), TITLE_CAP);
        assert_eq!(cap_title("short"), "short");

        assert_eq!(app_name_from_path("C:\\Apps\\brave.exe"), "brave");
        assert_eq!(app_name_from_path("C:/Apps/Code.EXE"), "Code");
        assert_eq!(app_name_from_path(""), "");
        assert_eq!(app_name_from_path("C:\\"), "");
    }
}
