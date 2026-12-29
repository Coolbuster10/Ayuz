// Ayuz - Unofficial Control Center for Asus Laptops
// Copyright (C) 2026 Coolbuster10. Added 2026-12-29.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see https://www.gnu.org/licenses/.

//! Seeking and pausing over MPRIS, the media control system of the desktop.

use futures_util::StreamExt;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;
use zbus::names::OwnedUniqueName;
use zbus::zvariant::{ObjectPath, OwnedValue};

use super::gnome_controls::ControlsProxy;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
/// Passes on the calls for another player.
const PROXY: &str = "org.mpris.MediaPlayer2.playerctld";
const PATH: &str = "/org/mpris/MediaPlayer2";
/// What one press of an arrow key moves in most players.
const ARROW_SECONDS: f64 = 5.0;
/// A smaller movement was not meant.
const SMALLEST: f64 = 0.5;
/// Going to the very end would start the next track.
const BEFORE_THE_END: f64 = 1.0;
const SETTLE: Duration = Duration::from_millis(400);

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2",
    gen_blocking = false
)]
trait Player {
    fn play_pause(&self) -> zbus::Result<()>;
    fn seek(&self, offset: i64) -> zbus::Result<()>;
    fn set_position(&self, track: &ObjectPath<'_>, position: i64) -> zbus::Result<()>;
    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn position(&self) -> zbus::Result<i64>;
    #[zbus(property)]
    fn can_seek(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedValue>>;
}

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2",
    default_path = "/org/mpris/MediaPlayer2",
    gen_blocking = false
)]
trait App {
    #[zbus(property)]
    fn desktop_entry(&self) -> zbus::Result<String>;
}

/// The players on the session bus, and which of them was used last.
pub struct Media {
    bus: zbus::Connection,
    controls: ControlsProxy<'static>,
    last_used: Arc<Mutex<Option<OwnedUniqueName>>>,
    watcher: JoinHandle<()>,
    /// Looks whether the player went where it was sent.
    settling: Option<JoinHandle<()>>,
}

struct Found {
    app: AppProxy<'static>,
    player: PlayerProxy<'static>,
    owner: OwnedUniqueName,
    playing: bool,
}

/// One swipe, from its first movement until the finger is lifted.
pub struct Seek(Way);

enum Way {
    /// Goes to an exact place.
    Exact {
        player: PlayerProxy<'static>,
        track: Option<ObjectPath<'static>>,
        from: f64,
        length: Option<f64>,
    },
    /// Presses the arrow keys in the window in front.
    Arrows { title: String },
    Impossible,
}

impl Media {
    pub fn new(bus: zbus::Connection, controls: ControlsProxy<'static>) -> Self {
        let last_used = Arc::new(Mutex::new(None));
        let watcher = tokio::spawn(remember_last_used(bus.clone(), last_used.clone()));
        Self {
            bus,
            controls,
            last_used,
            watcher,
            settling: None,
        }
    }

    async fn players(&self) -> zbus::Result<Vec<Found>> {
        let bus = zbus::fdo::DBusProxy::new(&self.bus).await?;
        let mut found = Vec::new();
        for name in bus.list_names().await? {
            if !name.starts_with(PREFIX) || name.as_str() == PROXY {
                continue;
            }
            let Ok(owner) = bus.get_name_owner(name.inner().as_ref()).await else {
                continue;
            };
            // No cache: the position changes without a signal.
            let player = PlayerProxy::builder(&self.bus)
                .destination(name.to_string())?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await?;
            // One that hangs must not hold up the others.
            let status = tokio::time::timeout(Duration::from_millis(500), player.playback_status());
            if let Ok(Ok(status)) = status.await
                && status != "Stopped"
            {
                let app = AppProxy::builder(&self.bus)
                    .destination(name.to_string())?
                    .cache_properties(zbus::proxy::CacheProperties::No)
                    .build()
                    .await?;
                found.push(Found {
                    app,
                    player,
                    owner,
                    playing: status == "Playing",
                });
            }
        }
        Ok(found)
    }

    /// The player that is playing or, if none is, was used last. Of several, the last used.
    async fn current(&self) -> Option<Found> {
        let mut players = match self.players().await {
            Ok(players) => players,
            Err(e) => {
                tracing::warn!("Media players: {e}");
                return None;
            }
        };
        let last_used = self.last_used.lock().unwrap_or_else(|e| e.into_inner()).clone();
        players.sort_by_key(|p| (p.playing, Some(&p.owner) == last_used.as_ref()));
        players.pop()
    }

    /// A player in front that is not `found` although that one is only paused.
    async fn another_is_in_front(&self, found: Option<&Found>) -> bool {
        if found.is_some_and(|f| f.playing) {
            return false;
        }
        let Ok((true, front)) = self.controls.can_press_keys("").await else {
            return false;
        };
        match found {
            Some(found) => found
                .app
                .desktop_entry()
                .await
                .is_ok_and(|app| !app.eq_ignore_ascii_case(&front)),
            None => true,
        }
    }

    pub async fn play_pause(&self) {
        let found = self.current().await;
        if self.another_is_in_front(found.as_ref()).await {
            let _ = self.controls.press_space("").await;
        } else if let Some(found) = found
            && let Err(e) = found.player.play_pause().await
        {
            tracing::warn!("Play/pause: {e}");
        }
    }

    pub async fn begin_seek(&mut self) -> Seek {
        // It would take the new position for a failure.
        if let Some(settling) = self.settling.take() {
            settling.abort();
        }
        let found = self.current().await;
        if self.another_is_in_front(found.as_ref()).await {
            return Seek(Way::Arrows {
                title: String::new(),
            });
        }
        let Some(Found { player, .. }) = found else {
            return Seek(Way::Impossible);
        };
        let data = player.metadata().await.unwrap_or_default();
        let can_seek = player.can_seek().await.unwrap_or(false);
        if can_seek && let Ok(position) = player.position().await {
            let track = data
                .get("mpris:trackid")
                .and_then(|id| match &**id {
                    zbus::zvariant::Value::ObjectPath(path) => Some(path.to_string()),
                    // Some players send a string, against the standard.
                    zbus::zvariant::Value::Str(text) => Some(text.to_string()),
                    _ => None,
                })
                .and_then(|path| ObjectPath::try_from(path).ok())
                .filter(|path| !path.ends_with("/NoTrack"));
            let length = data
                .get("mpris:length")
                .and_then(|length| {
                    i64::try_from(length)
                        .or_else(|_| u64::try_from(length).map(|l| l as i64))
                        .ok()
                })
                .filter(|length| *length > 0);
            return Seek(Way::Exact {
                player,
                track,
                from: seconds(position),
                length: length.map(seconds),
            });
        }
        let title = data
            .get("xesam:title")
            .and_then(|title| <&str>::try_from(title).ok())
            .unwrap_or_default()
            .to_string();
        let allowed = self.controls.can_press_keys(&title).await;
        Seek(if matches!(allowed, Ok((true, _))) {
            Way::Arrows { title }
        } else {
            Way::Impossible
        })
    }

    /// Shows where the finger would go to.
    pub async fn show(&self, seek: &Seek, offset: f64) {
        let (offset, label, level) = match &seek.0 {
            Way::Exact { from, length, .. } => {
                let target = target(*from, offset, *length);
                let offset = target - from;
                match length {
                    Some(length) => (
                        offset,
                        format!("{}   {} / {}", signed(offset), clock(target), clock(*length)),
                        target / length,
                    ),
                    None => (offset, format!("{}   {}", signed(offset), clock(target)), -1.0),
                }
            }
            Way::Arrows { .. } => {
                let offset = f64::from(presses(offset)) * ARROW_SECONDS;
                (offset, signed(offset), -1.0)
            }
            Way::Impossible => return,
        };
        let _ = self.controls.show_seek(offset >= 0.0, &label, level).await;
    }

    pub async fn finish(&mut self, seek: Seek, offset: f64) {
        match seek.0 {
            Way::Exact {
                player,
                track,
                from,
                length,
            } => {
                let target = target(from, offset, length);
                if (target - from).abs() < SMALLEST {
                    return;
                }
                self.settling = Some(tokio::spawn(async move {
                    if let Err(e) = go_to(&player, track, target).await {
                        tracing::warn!("Seeking: {e}");
                    }
                }));
            }
            Way::Arrows { title } => {
                let count = presses(offset);
                if count != 0
                    && let Err(e) = self.controls.press_arrows(count, &title).await
                {
                    tracing::warn!("Seeking: {e}");
                }
            }
            Way::Impossible => {}
        }
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        self.watcher.abort();
        if let Some(settling) = &self.settling {
            settling.abort();
        }
    }
}

async fn go_to(
    player: &PlayerProxy<'_>,
    track: Option<ObjectPath<'static>>,
    target: f64,
) -> zbus::Result<()> {
    if let Some(track) = track {
        let before = seconds(player.position().await?);
        let sent = player.set_position(&track, micros(target)).await;
        tokio::time::sleep(SETTLE).await;
        let now = seconds(player.position().await?);
        // Some players accept it and do nothing.
        if sent.is_ok() && (now - target).abs() <= (now - before).abs() {
            return Ok(());
        }
    }
    let now = seconds(player.position().await?);
    player.seek(micros(target - now)).await
}

fn target(from: f64, offset: f64, length: Option<f64>) -> f64 {
    let end = length.map_or(f64::MAX, |length| (length - BEFORE_THE_END).max(from));
    (from + offset).clamp(0.0, end)
}

fn seconds(micros: i64) -> f64 {
    micros as f64 / 1e6
}

fn micros(seconds: f64) -> i64 {
    (seconds * 1e6).round() as i64
}

fn presses(offset: f64) -> i32 {
    (offset / ARROW_SECONDS).round() as i32
}

/// "+25 s" or "−1:42".
fn signed(offset: f64) -> String {
    let sign = if offset.round() < 0.0 { '−' } else { '+' };
    let offset = offset.abs().round();
    if offset < 60.0 {
        format!("{sign}{offset} s")
    } else {
        format!("{sign}{}", clock(offset))
    }
}

/// "1:42" or "1:02:03".
fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0).round() as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Players say when they start or pause. Only such a message wakes this up.
async fn remember_last_used(
    bus: zbus::Connection,
    last_used: Arc<Mutex<Option<OwnedUniqueName>>>,
) {
    let rule = || {
        Ok::<_, zbus::Error>(
            zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface("org.freedesktop.DBus.Properties")?
                .member("PropertiesChanged")?
                .path(PATH)?
                .build(),
        )
    };
    let Ok(rule) = rule() else { return };
    let Ok(mut messages) = zbus::MessageStream::for_match_rule(rule, &bus, Some(8)).await else {
        return;
    };
    while let Some(Ok(message)) = messages.next().await {
        let body = message.body();
        type Changed<'a> = (
            &'a str,
            HashMap<&'a str, zbus::zvariant::Value<'a>>,
            Vec<&'a str>,
        );
        let Ok((_, changed, _)) = body.deserialize::<Changed>() else {
            continue;
        };
        if changed.contains_key("PlaybackStatus")
            && let Some(sender) = message.header().sender()
        {
            *last_used.lock().unwrap_or_else(|e| e.into_inner()) = Some(sender.to_owned().into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(signed(25.2), "+25 s");
        assert_eq!(signed(-0.2), "+0 s");
        assert_eq!(signed(-102.0), "−1:42");
        assert_eq!(clock(330.0), "5:30");
        assert_eq!(clock(3723.0), "1:02:03");
    }

    #[test]
    fn stays_inside_the_track() {
        assert_eq!(target(100.0, 25.0, Some(330.0)), 125.0);
        assert_eq!(target(10.0, -25.0, Some(330.0)), 0.0);
        assert_eq!(target(300.0, 60.0, Some(330.0)), 329.0);
        assert_eq!(target(329.8, 60.0, Some(330.0)), 329.8);
        assert_eq!(target(300.0, 60.0, None), 360.0);
        assert_eq!(presses(-13.0), -3);
    }
}
