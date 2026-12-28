// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Whether anything is playing, by Windows' own account of it (R38).
//!
//! This is the list behind the media keys and the player in the volume flyout:
//! a browser tab, Spotify, a film. Each entry says playing or paused, and that
//! is all that is read of it -- not the title, not whose it is, and none of the
//! sound. A call is not on the list (`docs/music.md` 2).
//!
//! Windows says when the list changes, so between songs nothing here runs. The
//! first question takes a moment and has to be waited for, which is why it is
//! asked on a thread of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;
use windows::core::Result;
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

/// While something plays, look again this often even if nothing was said: a
/// missed word would have the pet nodding to silence.
const SECOND_THOUGHT: Duration = Duration::from_secs(30);
/// A Windows that could not answer is asked again, but not eagerly. An edition
/// without its media parts never will.
const RETRY: Duration = Duration::from_secs(600);

enum Word {
    /// An entry came or went.
    Sessions,
    /// One of them started, stopped or paused.
    Playback,
    Stop,
}

pub struct MediaWatch {
    is_playing: Arc<AtomicBool>,
    words: Sender<Word>,
}

impl MediaWatch {
    pub fn start() -> Self {
        let (words, heard) = channel();
        let is_playing = Arc::new(AtomicBool::new(false));
        let watch = Self { is_playing: is_playing.clone(), words: words.clone() };
        std::thread::spawn(move || loop {
            let ended = watch_until_told(&is_playing, &words, &heard);
            is_playing.store(false, Ordering::Relaxed);
            let Err(error) = ended else { return };
            println!("media: {error}");
            if is_told_to_stop_within(RETRY, &heard) {
                return;
            }
        });
        watch
    }

    pub fn is_playing(&self) -> bool {
        self.is_playing.load(Ordering::Relaxed)
    }
}

impl Drop for MediaWatch {
    fn drop(&mut self) {
        let _ = self.words.send(Word::Stop);
    }
}

fn is_told_to_stop_within(wait: Duration, heard: &Receiver<Word>) -> bool {
    let until = std::time::Instant::now() + wait;
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match heard.recv_timeout(left) {
            Ok(Word::Stop) | Err(RecvTimeoutError::Disconnected) => return true,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => return false,
        }
    }
}

/// `Ok` is having been told to stop.
fn watch_until_told(
    is_playing: &AtomicBool,
    words: &Sender<Word>,
    heard: &Receiver<Word>,
) -> Result<()> {
    let manager = Manager::RequestAsync()?.get()?;
    let word = words.clone();
    let on_sessions = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = word.send(Word::Sessions);
        Ok(())
    }))?;

    let mut entries: Vec<(Session, EventRegistrationToken)> = Vec::new();
    let mut next = Word::Sessions;
    let ended = loop {
        match next {
            Word::Stop => break Ok(()),
            Word::Sessions => {
                forget(&mut entries);
                if let Err(error) = follow(&manager, words, &mut entries) {
                    break Err(error);
                }
            }
            Word::Playback => {}
        }
        let plays = entries.iter().any(|(session, _)| plays(session));
        is_playing.store(plays, Ordering::Relaxed);
        next = if plays {
            match heard.recv_timeout(SECOND_THOUGHT) {
                Ok(word) => word,
                Err(RecvTimeoutError::Timeout) => Word::Sessions,
                Err(RecvTimeoutError::Disconnected) => Word::Stop,
            }
        } else {
            heard.recv().unwrap_or(Word::Stop)
        };
    };
    forget(&mut entries);
    let _ = manager.RemoveSessionsChanged(on_sessions);
    ended
}

fn follow(
    manager: &Manager,
    words: &Sender<Word>,
    entries: &mut Vec<(Session, EventRegistrationToken)>,
) -> Result<()> {
    for session in manager.GetSessions()? {
        let word = words.clone();
        let on_playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = word.send(Word::Playback);
            Ok(())
        }));
        // One that is already gone is not worth losing the others over.
        if let Ok(on_playback) = on_playback {
            entries.push((session, on_playback));
        }
    }
    Ok(())
}

fn forget(entries: &mut Vec<(Session, EventRegistrationToken)>) {
    for (session, on_playback) in entries.drain(..) {
        let _ = session.RemovePlaybackInfoChanged(on_playback);
    }
}

fn plays(session: &Session) -> bool {
    session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .is_ok_and(|status| status == Status::Playing)
}
