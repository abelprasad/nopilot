//! Now-playing core: pure session-pick and row-text logic.
//! The Windows media worker feeds plain session facts in and the
//! overlay renders the snapshot out. No platform types here, so
//! every rule is unit-tested on any OS.

/// Playback status, mirroring the GSMTC enum values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Closed,
    Opened,
    Changing,
    Stopped,
    Playing,
    Paused,
    Unknown,
}

impl PlaybackStatus {
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            0 => Self::Closed,
            1 => Self::Opened,
            2 => Self::Changing,
            3 => Self::Stopped,
            4 => Self::Playing,
            5 => Self::Paused,
            _ => Self::Unknown,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Closed => "Closed",
            Self::Opened => "Opened",
            Self::Changing => "Changing",
            Self::Stopped => "Stopped",
            Self::Playing => "Playing",
            Self::Paused => "Paused",
            Self::Unknown => "Unknown",
        }
    }
}

/// One media session as plain facts. Title and artist are capped
/// on construction so a hostile or broken player cannot hand the
/// overlay a megabyte of text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub source: String,
    pub title: String,
    pub artist: String,
    pub status: PlaybackStatus,
    pub is_current: bool,
    pub next_enabled: bool,
    pub prev_enabled: bool,
    pub toggle_enabled: bool,
}

const MAX_TEXT_CHARS: usize = 200;

fn cap_text(s: &str) -> String {
    s.chars().take(MAX_TEXT_CHARS).collect()
}

impl SessionInfo {
    pub fn new(
        source: &str,
        title: &str,
        artist: &str,
        status: PlaybackStatus,
        is_current: bool,
    ) -> Self {
        Self {
            source: cap_text(source),
            title: cap_text(title.trim()),
            artist: cap_text(artist.trim()),
            status,
            is_current,
            next_enabled: false,
            prev_enabled: false,
            toggle_enabled: false,
        }
    }

    fn is_spotify(&self) -> bool {
        self.source.to_ascii_lowercase().contains("spotify")
    }
}

/// Pick the session the row shows. Proven on device Dec 28, 2026:
/// playing first, Spotify wins a playing tie over a browser,
/// then the current session, then the first titled one.
pub fn pick_session(sessions: &[SessionInfo]) -> Option<usize> {
    let playing: Vec<usize> = sessions
        .iter()
        .enumerate()
        .filter(|(_, s)| s.status == PlaybackStatus::Playing)
        .map(|(i, _)| i)
        .collect();
    if let Some(&i) = playing.iter().find(|&&i| sessions[i].is_spotify()) {
        return Some(i);
    }
    if let Some(&i) = playing.first() {
        return Some(i);
    }
    if let Some(i) = sessions.iter().position(|s| s.is_current) {
        return Some(i);
    }
    sessions.iter().position(|s| !s.title.is_empty())
}

/// What the overlay row renders. `None` session = dim
/// nothing-playing row; the row always renders so the card
/// height never jumps.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub title: String,
    pub artist: String,
    pub status: Option<PlaybackStatus>,
    pub source_label: String,
    pub session_count: usize,
}

impl Snapshot {
    pub fn from_sessions(sessions: &[SessionInfo]) -> Self {
        match pick_session(sessions) {
            Some(i) => {
                let s = &sessions[i];
                Self {
                    title: s.title.clone(),
                    artist: s.artist.clone(),
                    status: Some(s.status),
                    source_label: source_label(&s.source),
                    session_count: sessions.len(),
                }
            }
            None => Self {
                session_count: sessions.len(),
                ..Self::default()
            },
        }
    }

    pub fn is_playing(&self) -> bool {
        self.status == Some(PlaybackStatus::Playing)
    }

    /// One-line row text: "Title — Artist", artist dropped first
    /// when space is tight, ellipsis last. `max_chars` is a
    /// character budget; the GDI pass also ellipsizes by pixels,
    /// so this only needs to be close and never overflow wildly.
    pub fn row_text(&self, max_chars: usize) -> String {
        if self.status.is_none() || self.title.is_empty() {
            return "Nothing playing".to_string();
        }
        let full = if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} \u{2014} {}", self.title, self.artist)
        };
        if full.chars().count() <= max_chars {
            return full;
        }
        if self.title.chars().count() <= max_chars {
            return self.title.clone();
        }
        let keep = max_chars.saturating_sub(1);
        let mut out: String = self.title.chars().take(keep).collect();
        out.push('\u{2026}');
        out
    }
}

/// Friendly source name for the row's small label. Known apps
/// map to short names; anything else falls back to the last
/// dotted segment of the app id, capped.
pub fn source_label(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    for (needle, label) in [
        ("spotify", "Spotify"),
        ("brave", "Brave"),
        ("chrome", "Chrome"),
        ("firefox", "Firefox"),
        ("msedge", "Edge"),
        ("edge", "Edge"),
    ] {
        if lower.contains(needle) {
            return label.to_string();
        }
    }
    let trimmed = source.strip_suffix(".exe").unwrap_or(source);
    let base = trimmed
        .split(['!', '.'])
        .rfind(|part| !part.is_empty())
        .unwrap_or(trimmed);
    cap_text(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sess(source: &str, title: &str, status: PlaybackStatus, current: bool) -> SessionInfo {
        SessionInfo::new(source, title, "Artist", status, current)
    }

    #[test]
    fn status_round_trip() {
        assert_eq!(PlaybackStatus::from_raw(4), PlaybackStatus::Playing);
        assert_eq!(PlaybackStatus::from_raw(5), PlaybackStatus::Paused);
        assert_eq!(PlaybackStatus::from_raw(99), PlaybackStatus::Unknown);
        assert_eq!(PlaybackStatus::Playing.name(), "Playing");
    }

    #[test]
    fn pick_playing_first_spotify_wins_tie() {
        // Device-proven Dec 28: Brave playing + Spotify playing
        // picks Spotify; Brave playing + Spotify paused picks Brave.
        let both = vec![
            sess("Brave", "Video", PlaybackStatus::Playing, true),
            sess(
                "SpotifyAB.SpotifyMusic_x!Spotify",
                "Song",
                PlaybackStatus::Playing,
                false,
            ),
        ];
        assert_eq!(pick_session(&both), Some(1));
        let brave_only = vec![
            sess("Brave", "Video", PlaybackStatus::Playing, false),
            sess("Spotify", "Song", PlaybackStatus::Paused, true),
        ];
        assert_eq!(pick_session(&brave_only), Some(0));
    }

    #[test]
    fn pick_current_then_titled_then_none() {
        let paused = vec![
            sess("Brave", "Video", PlaybackStatus::Paused, false),
            sess("Spotify", "Song", PlaybackStatus::Paused, true),
        ];
        assert_eq!(pick_session(&paused), Some(1));
        let untitled_current = vec![
            sess("Brave", "", PlaybackStatus::Paused, false),
            sess("Spotify", "Song", PlaybackStatus::Paused, false),
        ];
        assert_eq!(pick_session(&untitled_current), Some(1));
        assert_eq!(pick_session(&[]), None);
        let empty = vec![sess("Brave", "", PlaybackStatus::Closed, false)];
        assert_eq!(pick_session(&empty), None);
    }

    #[test]
    fn snapshot_nothing_playing() {
        let snap = Snapshot::from_sessions(&[]);
        assert_eq!(snap.status, None);
        assert!(!snap.is_playing());
        assert_eq!(snap.row_text(40), "Nothing playing");
    }

    #[test]
    fn row_text_artist_dropped_first_then_ellipsis() {
        let snap = Snapshot {
            title: "A Very Long Song Title Here".into(),
            artist: "Some Artist".into(),
            status: Some(PlaybackStatus::Playing),
            source_label: "Spotify".into(),
            session_count: 1,
        };
        assert_eq!(
            snap.row_text(60),
            "A Very Long Song Title Here \u{2014} Some Artist"
        );
        assert_eq!(snap.row_text(30), "A Very Long Song Title Here");
        let cut = snap.row_text(10);
        assert_eq!(cut.chars().count(), 10);
        assert!(cut.ends_with('\u{2026}'));
    }

    #[test]
    fn row_text_unicode_safe() {
        let snap = Snapshot {
            title: "\u{1F525}".repeat(50),
            artist: "e\u{301}clair".into(),
            status: Some(PlaybackStatus::Paused),
            source_label: String::new(),
            session_count: 1,
        };
        let cut = snap.row_text(12);
        assert_eq!(cut.chars().count(), 12);
    }

    #[test]
    fn text_capped_and_trimmed() {
        let s = SessionInfo::new(
            "Spotify",
            &"x".repeat(500),
            "  Artist  ",
            PlaybackStatus::Playing,
            false,
        );
        assert_eq!(s.title.chars().count(), 200);
        assert_eq!(s.artist, "Artist");
    }

    #[test]
    fn source_labels() {
        assert_eq!(source_label("SpotifyAB.SpotifyMusic_z!Spotify"), "Spotify");
        assert_eq!(source_label("Brave"), "Brave");
        assert_eq!(source_label("fake-player.exe"), "fake-player");
        assert_eq!(source_label(""), "");
    }
}
