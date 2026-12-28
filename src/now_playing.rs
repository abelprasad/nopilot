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

/// Explicit transport direction for a center tap. Derived
/// from the status the row is displaying, never a toggle: a
/// timed-out or late-landing command can only repeat the same
/// direction, it can never flip playback back. Statuses other
/// than Playing/Paused (and no session at all) map to no
/// action; the tap is a no-op with a dim flash there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaAction {
    Play,
    Pause,
    Next,
    Previous,
}

impl MediaAction {
    pub fn from_displayed(status: Option<PlaybackStatus>) -> Option<Self> {
        match status {
            Some(PlaybackStatus::Playing) => Some(Self::Pause),
            Some(PlaybackStatus::Paused) => Some(Self::Play),
            _ => None,
        }
    }

    /// Glyph status shown optimistically until a refresh
    /// snapshot confirms or reverts it.
    pub fn optimistic_status(self) -> Option<PlaybackStatus> {
        match self {
            Self::Play => Some(PlaybackStatus::Playing),
            Self::Pause => Some(PlaybackStatus::Paused),
            // Skips keep the shown status; the title reconciles
            // on refresh snapshots instead.
            Self::Next | Self::Previous => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Next => "next",
            Self::Previous => "previous",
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
}

/// Pick the session the row shows and controls stick to.
///
/// `sticky` is the source app id of the session that was most
/// recently playing or last controlled by us, remembered in
/// memory only. It exists because of a real bug: pausing
/// YouTube left Brave and Spotify both Paused, a brand
/// tie-break flipped the row to Spotify, and the next tap
/// started Spotify. Controls must round-trip the session the
/// user was just using, never a preferred brand.
///
/// Order: a Playing session (the sticky one if several play),
/// then the sticky session while it still exists, then the
/// system current session, then the first titled one.
pub fn pick_session(sessions: &[SessionInfo], sticky: Option<&str>) -> Option<usize> {
    let sticky_idx = sticky.and_then(|src| sessions.iter().position(|s| s.source == src));
    let playing: Vec<usize> = sessions
        .iter()
        .enumerate()
        .filter(|(_, s)| s.status == PlaybackStatus::Playing)
        .map(|(i, _)| i)
        .collect();
    if let Some(&i) = playing.first() {
        if let Some(si) = sticky_idx {
            if playing.contains(&si) {
                return Some(si);
            }
        }
        return Some(i);
    }
    // Sticky and current only win while actionable: paused
    // with a title. A sticky session that ended (Stopped,
    // Closed, untitled) must not pin a dead row over a usable
    // paused session in another app, arm after arm.
    let actionable = |s: &SessionInfo| {
        s.status == PlaybackStatus::Paused && !s.title.is_empty() && !s.source.is_empty()
    };
    if let Some(si) = sticky_idx {
        if actionable(&sessions[si]) {
            return Some(si);
        }
    }
    if let Some(i) = sessions.iter().position(|s| s.is_current && actionable(s)) {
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
    /// Displayed session allows skip next/previous. Browser
    /// video sessions report false; a flick there is a no-op
    /// with a dim flash, never a blind command.
    pub next_enabled: bool,
    pub prev_enabled: bool,
}

/// The two text lines of the now-playing row. The text pass
/// ellipsizes by pixels, so these are the full strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowLines<'a> {
    pub title: &'a str,
    /// Artist, or the source label when there is no artist and
    /// more than one session exists. Empty when neither does.
    pub detail: &'a str,
    /// Right-aligned source label beside the artist.
    pub source: Option<&'a str>,
}

impl Snapshot {
    pub fn from_sessions(sessions: &[SessionInfo], sticky: Option<&str>) -> Self {
        match pick_session(sessions, sticky) {
            Some(i) => {
                let s = &sessions[i];
                Self {
                    title: s.title.clone(),
                    artist: s.artist.clone(),
                    status: Some(s.status),
                    source_label: source_label(&s.source),
                    session_count: sessions.len(),
                    next_enabled: s.next_enabled,
                    prev_enabled: s.prev_enabled,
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

    /// Tap direction for what the row actually shows. An
    /// untitled session renders as "Nothing playing", so a tap
    /// must not act on it even though it has a status.
    pub fn tap_action(&self) -> Option<MediaAction> {
        if self.title.is_empty() {
            return None;
        }
        MediaAction::from_displayed(self.status)
    }

    /// Flick direction for what the row shows, only when the
    /// displayed session reports that direction enabled.
    pub fn flick_action(&self, next: bool) -> Option<MediaAction> {
        if self.title.is_empty()
            || !matches!(
                self.status,
                Some(PlaybackStatus::Playing) | Some(PlaybackStatus::Paused)
            )
        {
            return None;
        }
        match (next, self.next_enabled, self.prev_enabled) {
            (true, true, _) => Some(MediaAction::Next),
            (false, _, true) => Some(MediaAction::Previous),
            _ => None,
        }
    }

    /// Fold a refresh snapshot in after a tap. While an
    /// optimistic glyph is pending confirmation, a refresh that
    /// still shows the old status updates title/artist/count
    /// but keeps the optimistic glyph: players lag, and the
    /// glyph flickering back and forth reads as broken. The
    /// final refresh (or a refresh with no session) is truth
    /// and replaces everything, reverting the glyph if the
    /// command never landed.
    pub fn reconcile(
        &mut self,
        incoming: Snapshot,
        pending: Option<PlaybackStatus>,
        final_refresh: bool,
    ) {
        // Only keep the optimistic glyph when the refresh is
        // still the same displayed session; a pick switch to
        // another player takes its real status with its title,
        // never the old session's glyph.
        let keep_glyph = !final_refresh
            && pending.is_some()
            && incoming.status.is_some()
            && incoming.status != pending
            && incoming.title == self.title
            && incoming.source_label == self.source_label;
        let glyph = self.status;
        *self = incoming;
        if keep_glyph {
            self.status = glyph;
        }
    }

    /// Row text, or `None` for the idle "Nothing playing" row:
    /// no session, or one without a title. The source label
    /// shows only when more than one session exists, so a
    /// browser hijack explains itself; it moves to the detail
    /// line when there is no artist to sit beside.
    pub fn row_lines(&self) -> Option<RowLines<'_>> {
        if self.status.is_none() || self.title.is_empty() {
            return None;
        }
        let source = (self.session_count > 1 && !self.source_label.is_empty())
            .then_some(self.source_label.as_str());
        let (detail, source) = if self.artist.is_empty() {
            (source.unwrap_or(""), None)
        } else {
            (self.artist.as_str(), source)
        };
        Some(RowLines {
            title: &self.title,
            detail,
            source,
        })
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
    fn pick_playing_first_no_brand_tiebreak() {
        // Brave playing + Spotify paused picks Brave, and the
        // reverse picks Spotify. Playing wins, brand does not.
        let brave_only = vec![
            sess("Brave", "Video", PlaybackStatus::Playing, false),
            sess("Spotify", "Song", PlaybackStatus::Paused, true),
        ];
        assert_eq!(pick_session(&brave_only, None), Some(0));
        let spotify_only = vec![
            sess("Brave", "Video", PlaybackStatus::Paused, true),
            sess("Spotify", "Song", PlaybackStatus::Playing, false),
        ];
        assert_eq!(pick_session(&spotify_only, None), Some(1));
    }

    #[test]
    fn pick_sticky_round_trips_pause_and_play() {
        // The reported bug: YouTube playing, Spotify paused in
        // the background. Tap pauses YouTube, now both are
        // Paused, and the pick must stay on Brave so the next
        // tap resumes YouTube instead of starting Spotify.
        let yt_playing = vec![
            sess("Spotify", "Song", PlaybackStatus::Paused, true),
            sess("Brave", "Video", PlaybackStatus::Playing, false),
        ];
        assert_eq!(pick_session(&yt_playing, None), Some(1));
        let both_paused = vec![
            sess("Spotify", "Song", PlaybackStatus::Paused, true),
            sess("Brave", "Video", PlaybackStatus::Paused, false),
        ];
        assert_eq!(pick_session(&both_paused, Some("Brave")), Some(1));
        // Same round-trip the other way: Spotify was playing.
        assert_eq!(pick_session(&both_paused, Some("Spotify")), Some(0));
    }

    #[test]
    fn pick_both_playing_last_controlled_wins() {
        let both = vec![
            sess("Brave", "Video", PlaybackStatus::Playing, true),
            sess(
                "SpotifyAB.SpotifyMusic_x!Spotify",
                "Song",
                PlaybackStatus::Playing,
                false,
            ),
        ];
        assert_eq!(pick_session(&both, Some("Brave")), Some(0));
        assert_eq!(
            pick_session(&both, Some("SpotifyAB.SpotifyMusic_x!Spotify")),
            Some(1)
        );
        // No memory yet: first playing, no brand preference.
        assert_eq!(pick_session(&both, None), Some(0));
    }

    #[test]
    fn pick_sticky_gone_falls_back() {
        let paused = vec![
            sess("Brave", "Video", PlaybackStatus::Paused, false),
            sess("Spotify", "Song", PlaybackStatus::Paused, true),
        ];
        // Sticky session closed: current session wins.
        assert_eq!(pick_session(&paused, Some("Firefox")), Some(1));
        assert_eq!(pick_session(&paused, None), Some(1));
        let untitled = vec![
            sess("Brave", "", PlaybackStatus::Paused, false),
            sess("Spotify", "Song", PlaybackStatus::Paused, false),
        ];
        assert_eq!(pick_session(&untitled, None), Some(1));
        assert_eq!(pick_session(&[], Some("Brave")), None);
        let empty = vec![sess("Brave", "", PlaybackStatus::Closed, false)];
        assert_eq!(pick_session(&empty, None), None);
    }

    #[test]
    fn pick_dead_sticky_does_not_pin_row() {
        // Sticky session ended or lost its title: the usable
        // paused current session wins instead of a dead row.
        for status in [
            PlaybackStatus::Stopped,
            PlaybackStatus::Closed,
            PlaybackStatus::Unknown,
        ] {
            let sessions = vec![
                sess("Brave", "Video", status, false),
                sess("Spotify", "Song", PlaybackStatus::Paused, true),
            ];
            assert_eq!(pick_session(&sessions, Some("Brave")), Some(1));
        }
        let untitled_sticky = vec![
            sess("Brave", "", PlaybackStatus::Paused, false),
            sess("Spotify", "Song", PlaybackStatus::Paused, true),
        ];
        assert_eq!(pick_session(&untitled_sticky, Some("Brave")), Some(1));
        // Playing beats a paused sticky: user started the
        // other app, row follows the music.
        let other_playing = vec![
            sess("Brave", "Video", PlaybackStatus::Paused, false),
            sess("Spotify", "Song", PlaybackStatus::Playing, false),
        ];
        assert_eq!(pick_session(&other_playing, Some("Brave")), Some(1));
    }

    #[test]
    fn snapshot_nothing_playing() {
        let snap = Snapshot::from_sessions(&[], None);
        assert_eq!(snap.status, None);
        assert!(!snap.is_playing());
        assert_eq!(snap.row_lines(), None);
    }

    fn row(artist: &str, source: &str, session_count: usize) -> Snapshot {
        Snapshot {
            title: "Song".into(),
            artist: artist.into(),
            status: Some(PlaybackStatus::Playing),
            source_label: source.into(),
            session_count,
            ..Snapshot::default()
        }
    }

    #[test]
    fn row_lines_idle_without_status_or_title() {
        let mut snap = row("Artist", "Spotify", 2);
        snap.status = None;
        assert_eq!(snap.row_lines(), None);
        // An untitled session is idle too, even while it
        // reports Playing. Same rule as tap_action.
        let mut snap = row("Artist", "Spotify", 2);
        snap.title.clear();
        assert_eq!(snap.row_lines(), None);
        assert_eq!(snap.tap_action(), None);
    }

    #[test]
    fn row_lines_source_only_with_multiple_sessions() {
        assert_eq!(
            row("Artist", "Spotify", 1).row_lines(),
            Some(RowLines {
                title: "Song",
                detail: "Artist",
                source: None,
            })
        );
        assert_eq!(
            row("Artist", "Spotify", 2).row_lines(),
            Some(RowLines {
                title: "Song",
                detail: "Artist",
                source: Some("Spotify"),
            })
        );
        // Nothing to label: the artist keeps the full width.
        assert_eq!(
            row("Artist", "", 2).row_lines(),
            Some(RowLines {
                title: "Song",
                detail: "Artist",
                source: None,
            })
        );
    }

    #[test]
    fn row_lines_no_artist_moves_source_to_detail() {
        assert_eq!(
            row("", "Brave", 2).row_lines(),
            Some(RowLines {
                title: "Song",
                detail: "Brave",
                source: None,
            })
        );
        // Single session: no label anywhere, detail stays empty.
        assert_eq!(
            row("", "Brave", 1).row_lines(),
            Some(RowLines {
                title: "Song",
                detail: "",
                source: None,
            })
        );
    }

    #[test]
    fn row_lines_keep_full_unicode_text() {
        // No character budget here: the text pass ellipsizes by
        // pixels, so nothing can split a multi-byte title.
        let title = "\u{1F525}".repeat(50);
        let mut snap = row("e\u{301}clair", "", 1);
        snap.title = title.clone();
        let lines = snap.row_lines().unwrap();
        assert_eq!(lines.title, title);
        assert_eq!(lines.detail, "e\u{301}clair");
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
    fn tap_action_is_explicit_never_toggle() {
        // Playing can only pause, Paused can only play. Every
        // other displayed state, including no session, is a
        // no-op: there is no toggle path to fall back to.
        assert_eq!(
            MediaAction::from_displayed(Some(PlaybackStatus::Playing)),
            Some(MediaAction::Pause)
        );
        assert_eq!(
            MediaAction::from_displayed(Some(PlaybackStatus::Paused)),
            Some(MediaAction::Play)
        );
        for status in [
            None,
            Some(PlaybackStatus::Closed),
            Some(PlaybackStatus::Opened),
            Some(PlaybackStatus::Changing),
            Some(PlaybackStatus::Stopped),
            Some(PlaybackStatus::Unknown),
        ] {
            assert_eq!(MediaAction::from_displayed(status), None, "{status:?}");
        }
        assert_eq!(
            MediaAction::Pause.optimistic_status(),
            Some(PlaybackStatus::Paused)
        );
        assert_eq!(
            MediaAction::Play.optimistic_status(),
            Some(PlaybackStatus::Playing)
        );
        assert_eq!(MediaAction::Next.optimistic_status(), None);
        // Untitled session shows "Nothing playing": no tap action
        // even while it reports Playing.
        let untitled = Snapshot {
            status: Some(PlaybackStatus::Playing),
            session_count: 1,
            ..Snapshot::default()
        };
        assert_eq!(untitled.tap_action(), None);
        let titled = Snapshot {
            title: "Song".into(),
            status: Some(PlaybackStatus::Playing),
            session_count: 1,
            ..Snapshot::default()
        };
        assert_eq!(titled.tap_action(), Some(MediaAction::Pause));
    }

    #[test]
    fn flick_action_needs_enabled_direction() {
        let mut snap = Snapshot {
            title: "Song".into(),
            status: Some(PlaybackStatus::Playing),
            session_count: 1,
            next_enabled: true,
            prev_enabled: false,
            ..Snapshot::default()
        };
        assert_eq!(snap.flick_action(true), Some(MediaAction::Next));
        assert_eq!(snap.flick_action(false), None);
        snap.next_enabled = false;
        snap.prev_enabled = true;
        assert_eq!(snap.flick_action(true), None);
        assert_eq!(snap.flick_action(false), Some(MediaAction::Previous));
        // Nothing displayed: no flick action either way.
        assert_eq!(Snapshot::default().flick_action(true), None);
        // Controls flow from the picked session into the row.
        let mut brave = sess("Brave", "Video", PlaybackStatus::Playing, true);
        brave.next_enabled = false;
        brave.prev_enabled = false;
        let row = Snapshot::from_sessions(&[brave], None);
        assert!(!row.next_enabled && !row.prev_enabled);
        assert_eq!(row.flick_action(true), None);
    }

    #[test]
    fn reconcile_keeps_optimistic_glyph_until_final_refresh() {
        let mut snap = Snapshot {
            title: "Song".into(),
            status: Some(PlaybackStatus::Paused), // optimistic
            session_count: 1,
            ..Snapshot::default()
        };
        let lagging = Snapshot {
            title: "Song".into(),
            status: Some(PlaybackStatus::Playing), // player lag
            session_count: 1,
            ..Snapshot::default()
        };
        // Early refresh: title folds in, glyph stays optimistic.
        snap.reconcile(lagging.clone(), Some(PlaybackStatus::Paused), false);
        assert_eq!(snap.status, Some(PlaybackStatus::Paused));
        // Final refresh still playing: command never landed,
        // glyph reverts to the truth.
        snap.reconcile(lagging, Some(PlaybackStatus::Paused), true);
        assert_eq!(snap.status, Some(PlaybackStatus::Playing));
        // Confirming refresh replaces everything at once.
        let confirmed = Snapshot {
            title: "Song".into(),
            status: Some(PlaybackStatus::Paused),
            session_count: 1,
            ..Snapshot::default()
        };
        snap.reconcile(confirmed, Some(PlaybackStatus::Paused), false);
        assert_eq!(snap.status, Some(PlaybackStatus::Paused));
        // Pick switching to another player mid-pending takes
        // that player's real status, not the optimistic glyph.
        let mut snap = Snapshot {
            title: "Song".into(),
            status: Some(PlaybackStatus::Paused),
            source_label: "Spotify".into(),
            session_count: 2,
            ..Snapshot::default()
        };
        snap.reconcile(
            Snapshot {
                title: "Video".into(),
                status: Some(PlaybackStatus::Playing),
                source_label: "Brave".into(),
                session_count: 2,
                ..Snapshot::default()
            },
            Some(PlaybackStatus::Paused),
            false,
        );
        assert_eq!(snap.status, Some(PlaybackStatus::Playing));
        assert_eq!(snap.title, "Video");
        // Session vanishing mid-pending wins immediately.
        snap.reconcile(Snapshot::default(), Some(PlaybackStatus::Paused), false);
        assert_eq!(snap.status, None);
    }

    #[test]
    fn source_labels() {
        assert_eq!(source_label("SpotifyAB.SpotifyMusic_z!Spotify"), "Spotify");
        assert_eq!(source_label("Brave"), "Brave");
        assert_eq!(source_label("fake-player.exe"), "fake-player");
        assert_eq!(source_label(""), "");
    }
}
