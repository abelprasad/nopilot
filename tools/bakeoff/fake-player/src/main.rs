//! fake-player: bake-off test tool, never ships.
//!
//! Publishes its own System Media Transport Controls (SMTC) session via
//! `Windows.Media.Playback.MediaPlayer` with manual control (the player's
//! CommandManager is disabled), so the probe half of the bake-off can read
//! and control a known session without Spotify in the loop.
//!
//! Known state the probe should see:
//!   title  = "Fake Track One"  (Next -> "Fake Track Two", Previous -> back)
//!   artist = "Fake Artist"
//!   status = Playing           (Pause -> Paused, Play -> Playing)
//!
//! Every button event is printed to stdout and appended, flushed, to
//! `fake-player.log` next to the exe. Ctrl+C exits; the session goes away
//! with the process.

#[cfg(windows)]
fn main() {
    if let Err(err) = imp::run() {
        eprintln!("fake-player: fatal: {err}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("fake-player: Windows only (SMTC). Build on windows-latest CI, run on the Yoga.");
    std::process::exit(1);
}

#[cfg(windows)]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use windows::core::{Ref, Result, HSTRING};
    use windows::Foundation::{TimeSpan, TypedEventHandler};
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// (title, artist). Next/Previous wrap between the two tracks so the
    /// probe can skip repeatedly and always see a title change.
    const TRACKS: [(&str, &str); 2] = [
        ("Fake Track One", "Fake Artist"),
        ("Fake Track Two", "Fake Artist"),
    ];
    const TRACK_SECONDS: u64 = 180;

    struct State {
        track: usize,
        playing: bool,
        log: Option<File>,
    }

    impl State {
        fn status_name(&self) -> &'static str {
            if self.playing {
                "Playing"
            } else {
                "Paused"
            }
        }

        /// One timestamped line to stdout and to the log file, both flushed,
        /// so a Ctrl+C right after a button press loses nothing.
        fn emit(&mut self, msg: &str) {
            let line = format!("[{}] {msg}", stamp());
            println!("{line}");
            let _ = std::io::stdout().flush();
            if let Some(log) = self.log.as_mut() {
                let _ = writeln!(log, "{line}");
                let _ = log.flush();
            }
        }
    }

    /// Unix epoch seconds with milliseconds, e.g. `1767000000.123`.
    /// No chrono dependency for a throwaway tool; diffs are what matter.
    fn stamp() -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        format!("{}.{:03}", now.as_secs(), now.subsec_millis())
    }

    fn log_path() -> PathBuf {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        dir.join("fake-player.log")
    }

    /// Push current title/artist/status (and a fixed 180s timeline at 0)
    /// into the SMTC session. Called at startup and after every button.
    fn publish(controls: &SystemMediaTransportControls, track: usize, playing: bool) -> Result<()> {
        let (title, artist) = TRACKS[track];
        let updater = controls.DisplayUpdater()?;
        updater.SetType(MediaPlaybackType::Music)?;
        let music = updater.MusicProperties()?;
        music.SetTitle(&HSTRING::from(title))?;
        music.SetArtist(&HSTRING::from(artist))?;
        updater.Update()?;

        controls.SetPlaybackStatus(if playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        })?;

        let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
        timeline.SetStartTime(TimeSpan::default())?;
        timeline.SetMinSeekTime(TimeSpan::default())?;
        timeline.SetPosition(TimeSpan::default())?;
        timeline.SetEndTime(TimeSpan::from(Duration::from_secs(TRACK_SECONDS)))?;
        timeline.SetMaxSeekTime(TimeSpan::from(Duration::from_secs(TRACK_SECONDS)))?;
        controls.UpdateTimelineProperties(&timeline)?;
        Ok(())
    }

    pub fn run() -> Result<()> {
        // Join the multithreaded apartment so ButtonPressed callbacks are
        // delivered on COM threads while the main thread just sleeps.
        // Result ignored: S_FALSE / already-initialized are fine here, and
        // windows-rs would create an implicit MTA on demand anyway.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

        let path = log_path();
        let log = match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(file) => Some(file),
            Err(err) => {
                eprintln!(
                    "fake-player: cannot open {}: {err} (stdout only)",
                    path.display()
                );
                None
            }
        };
        let state = Arc::new(Mutex::new(State {
            track: 0,
            playing: true,
            log,
        }));

        // Manual SMTC control: MediaPlayer supplies the session, we own
        // the metadata, status, and button handling.
        let player = MediaPlayer::new()?;
        player.CommandManager()?.SetIsEnabled(false)?;
        let controls = player.SystemMediaTransportControls()?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;

        publish(&controls, 0, true)?;

        // Register the handler before enabling the session so an early
        // probe command cannot slip past unrecorded.
        let handler_state = Arc::clone(&state);
        let handler_controls = controls.clone();
        let handler = TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(
            move |_sender, args: Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
                let button = args.ok()?.Button()?;
                // windows-crate "enums" are struct wrappers with associated
                // consts; compare with == (as souvlaki does), do not match.
                let name = if button == SystemMediaTransportControlsButton::Play {
                    "Play"
                } else if button == SystemMediaTransportControlsButton::Pause {
                    "Pause"
                } else if button == SystemMediaTransportControlsButton::Next {
                    "Next"
                } else if button == SystemMediaTransportControlsButton::Previous {
                    "Previous"
                } else if button == SystemMediaTransportControlsButton::Stop {
                    "Stop"
                } else {
                    "Other"
                };

                let mut state = handler_state.lock().unwrap();
                if button == SystemMediaTransportControlsButton::Play {
                    state.playing = true;
                } else if button == SystemMediaTransportControlsButton::Pause
                    || button == SystemMediaTransportControlsButton::Stop
                {
                    state.playing = false;
                } else if button == SystemMediaTransportControlsButton::Next {
                    state.track = (state.track + 1) % TRACKS.len();
                } else if button == SystemMediaTransportControlsButton::Previous {
                    state.track = (state.track + TRACKS.len() - 1) % TRACKS.len();
                }
                let (title, artist) = TRACKS[state.track];
                let status = state.status_name();
                state.emit(&format!(
                    "button={name} track=\"{title}\" artist=\"{artist}\" status={status}"
                ));
                if let Err(err) = publish(&handler_controls, state.track, state.playing) {
                    state.emit(&format!("publish failed after button={name}: {err}"));
                }
                Ok(())
            },
        );
        let _token = controls.ButtonPressed(&handler)?;

        controls.SetIsEnabled(true)?;

        {
            let mut state = state.lock().unwrap();
            state.emit(&format!(
                "ready: session published, track=\"{}\" artist=\"{}\" status=Playing",
                TRACKS[0].0, TRACKS[0].1
            ));
            state.emit(&format!("log file: {}", path.display()));
        }
        println!("fake-player: run the probe now; it should see \"Fake Track One\" / \"Fake Artist\", Playing.");
        println!("fake-player: Play/Pause/Next/Previous from the probe (or media keys / volume flyout) will be logged here.");
        println!("fake-player: Ctrl+C to stop. Heartbeat every 5s on stdout only.");

        // Keep player/controls/token alive for the life of the process.
        let _keep_alive = (player, controls);
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let state = state.lock().unwrap();
            println!(
                "[{}] heartbeat track=\"{}\" status={}",
                stamp(),
                TRACKS[state.track].0,
                state.status_name()
            );
            let _ = std::io::stdout().flush();
        }
    }
}
