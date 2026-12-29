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

//! Which work goes on without a window, and starting the program that does it.
//!
//! Both programs read the same config file. The window writes it, the
//! background program sees the new file, and ends itself when nothing is left to do.

use std::path::PathBuf;
use std::process::Stdio;

use super::commands::{is_kde_desktop, which_exists_blocking};
use super::config::{AppConfig, GestureSettings, KeyboardLight, Profile};
use super::kde_brightness::session_bus_connection;
use super::typing_watch::TypingConfig;
use super::{lamp_array, touchpad_ctl};

/// Tells the background program that the user has just picked a light.
pub const SHOW_LIGHT: &str = "--show-light";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    pub gestures: Option<GestureSettings>,
    pub typing: Option<TypingConfig>,
    pub light: Option<KeyboardLight>,
    /// Show the light again after login and sleep.
    pub restore_light: bool,
}

impl Work {
    pub fn of(profile: &Profile) -> Self {
        let g = profile.gestures;
        let any_gesture = g.volume || g.brightness || g.seek || g.play_pause;
        let gestures = (profile.input_gestures_active && any_gesture).then_some(g);
        let typing = TypingConfig {
            disable_gestures: profile.typing_disable_gestures && gestures.is_some(),
            disable_touchpad: profile.typing_disable_touchpad && touchpad_ctl::desktop_supported(),
            reactivation_delay_ms: profile.typing_reactivation_delay_ms,
        };
        Self {
            gestures,
            typing: typing.any_enabled().then_some(typing),
            light: profile.keyboard_light.filter(|_| lamp_array::is_present()),
            restore_light: profile.keyboard_light_restore,
        }
    }

    /// Something has to go on all the time.
    pub fn goes_on(&self) -> bool {
        self.gestures.is_some()
            || self.typing.is_some()
            || self.light.is_some_and(|l| self.restore_light || l.mode.moves())
    }
}

/// Older features that live in the window process. While one of them is on,
/// closing the window hides it, as in the original Ayuz.
pub fn window_has_to_stay() -> bool {
    let config = AppConfig::load();
    let profile = config.active_profile();
    config.power_profile_hotkey
        || profile.numberpad_active
        || profile.kbd_brighten_active
        || profile.kbd_dim_active
        || (profile.oled_dc_dimming < 100 && is_kde_desktop())
        || (profile.kbd_timeout_mode != 0 && which_exists_blocking("swayidle"))
}

/// The other program of the pair, next to this one: "ayuz" and "ayuz-background".
pub fn sibling() -> Option<PathBuf> {
    const SUFFIX: &str = "-background";
    let path = std::env::current_exe().ok()?;
    let name = path.file_name()?.to_str()?;
    // The kernel adds this when an update has replaced the running program.
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    Some(path.with_file_name(match name.strip_suffix(SUFFIX) {
        Some(window) => window.to_string(),
        None => format!("{name}{SUFFIX}"),
    }))
}

/// The name on the session bus that the running background program owns.
pub const BUS_NAME: &str = "io.github.coolbuster10.ayuz.Background";

async fn is_running() -> zbus::Result<bool> {
    let bus = session_bus_connection().await.map_err(zbus::Error::Failure)?;
    let bus = zbus::fdo::DBusProxy::new(&bus).await?;
    Ok(bus.name_has_owner(BUS_NAME.try_into()?).await?)
}

/// Starts the background program if there is work for it. Call it after the
/// config file is written: one that already runs has noticed that by itself.
pub fn start(show_light: bool) {
    let work = Work::of(AppConfig::load().active_profile());
    if work.goes_on() || (show_light && work.light.is_some()) {
        tokio::spawn(async move {
            if !is_running().await.unwrap_or(false) {
                spawn(show_light);
            }
        });
    }
}

fn spawn(show_light: bool) {
    let Some(program) = sibling() else { return };
    let mut command = tokio::process::Command::new(&program);
    if show_light {
        command.arg(SHOW_LIGHT);
    }
    // Its own process group: it outlives the window.
    command.process_group(0).stdin(Stdio::null());
    if let Err(e) = command.spawn() {
        tracing::warn!("{}: {e}", program.display());
    }
}
