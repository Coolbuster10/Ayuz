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

//! Installs the GNOME Shell extension that ships inside this program, for this
//! user only, and asks GNOME Shell about it.

use serde_json::Value as Json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use zbus::zvariant::OwnedValue;

use super::kde_brightness::session_bus_connection;

pub const UUID: &str = "ayuz-oled@coolbuster10.github.io";
pub const SCHEMA: &str = "org.gnome.shell.extensions.ayuz-oled";

const METADATA: &str = include_str!("../../gnome-extension/metadata.json");
const FILES: [(&str, &str); 9] = [
    ("controls.js", include_str!("../../gnome-extension/controls.js")),
    ("dimming.js", include_str!("../../gnome-extension/dimming.js")),
    ("extension.js", include_str!("../../gnome-extension/extension.js")),
    ("pixelRefresh.js", include_str!("../../gnome-extension/pixelRefresh.js")),
    ("screenOnly.js", include_str!("../../gnome-extension/screenOnly.js")),
    ("stylesheet.css", include_str!("../../gnome-extension/stylesheet.css")),
    ("targetMode.js", include_str!("../../gnome-extension/targetMode.js")),
    ("topBar.js", include_str!("../../gnome-extension/topBar.js")),
    (
        "schemas/org.gnome.shell.extensions.ayuz-oled.gschema.xml",
        include_str!("../../gnome-extension/schemas/org.gnome.shell.extensions.ayuz-oled.gschema.xml"),
    ),
];

/// What another extension may do as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    HideBar,
    BarBackground,
    ProtectBar,
}

/// A switch of another extension: schema, key, and the value with which it does the job.
pub type Condition = (&'static str, &'static str, bool);

/// Without a condition, the extension does the job whenever it is on.
const OTHERS: [(&str, Job, Option<Condition>); 6] = [
    ("ya-hide-top-panel@jiesou.github.io", Job::HideBar, None),
    ("hidetopbar@mathieu.bidon.ca", Job::HideBar, None),
    ("peek-top-bar-on-fullscreen@marcinjahn.com", Job::HideBar, None),
    (
        "just-perfection-desktop@just-perfection",
        Job::HideBar,
        Some(("org.gnome.shell.extensions.just-perfection", "panel", false)),
    ),
    (
        "blur-my-shell@aunetx",
        Job::BarBackground,
        Some(("org.gnome.shell.extensions.blur-my-shell.panel", "blur", true)),
    ),
    ("oled-shift@local", Job::ProtectBar, None),
];

/// Another extension that is on.
pub struct Other {
    pub job: Job,
    pub name: String,
    pub dir: PathBuf,
    pub condition: Option<Condition>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// This version of GNOME has not been tested.
    Unsupported,
    NotInstalled,
    /// Installed, or updated, since the last login.
    WaitsForLogin,
    /// GNOME Shell has loaded it, from this version of the program.
    Ready,
    /// GNOME Shell has loaded it, but this program has a newer one.
    Outdated,
}

#[zbus::proxy(
    interface = "org.gnome.Shell.Extensions",
    default_service = "org.gnome.Shell",
    default_path = "/org/gnome/Shell",
    gen_blocking = false
)]
trait Extensions {
    #[zbus(property)]
    fn shell_version(&self) -> zbus::Result<String>;
    fn get_extension_info(&self, uuid: &str) -> zbus::Result<HashMap<String, OwnedValue>>;
    fn enable_extension(&self, uuid: &str) -> zbus::Result<bool>;
}

/// Changes whenever a file changes (FNV-1a).
fn build() -> String {
    let texts = FILES.iter().flat_map(|(name, text)| [*name, *text]);
    let hash = texts
        .chain([METADATA])
        .flat_map(str::bytes)
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{} ({:08x})", env!("CARGO_PKG_VERSION"), hash as u32)
}

pub fn dir() -> Option<PathBuf> {
    let base = directories::BaseDirs::new()?;
    Some(base.data_dir().join("gnome-shell/extensions").join(UUID))
}

/// The installed files are from this version of the program.
fn is_up_to_date() -> bool {
    let installed = dir().and_then(|dir| std::fs::read_to_string(dir.join("metadata.json")).ok());
    installed
        .and_then(|text| serde_json::from_str::<Json>(&text).ok())
        .is_some_and(|data| data["version-name"] == build())
}

/// Writes the files and marks the extension as enabled, so that it is there
/// after the next login. All its features are off until the user turns them on.
pub fn install() -> Result<(), String> {
    let dir = dir().ok_or("no home directory")?;
    let schemas = dir.join("schemas");
    std::fs::create_dir_all(&schemas).map_err(|e| e.to_string())?;
    for (name, text) in FILES {
        std::fs::write(dir.join(name), text).map_err(|e| e.to_string())?;
    }
    let mut metadata: Json = serde_json::from_str(METADATA).map_err(|e| e.to_string())?;
    metadata["version-name"] = build().into();
    run(Command::new("glib-compile-schemas").arg("--strict").arg(&schemas))?;
    // Last: without it, GNOME Shell and this program see no extension.
    std::fs::write(dir.join("metadata.json"), format!("{metadata:#}\n"))
        .map_err(|e| e.to_string())?;

    let enabled = run(Command::new("gsettings").args(["get", "org.gnome.shell", "enabled-extensions"]))?;
    if let Some(list) = with_us(enabled.trim()) {
        run(Command::new("gsettings").args(["set", "org.gnome.shell", "enabled-extensions", &list]))?;
    }
    Ok(())
}

/// Adds the extension to a list such as `['a', 'b']`. `None`: it is there already.
fn with_us(list: &str) -> Option<String> {
    let ours = format!("'{UUID}'");
    if list.contains(&ours) {
        return None;
    }
    Some(match list.strip_suffix(']') {
        Some(others) if !others.ends_with('[') => format!("{others}, {ours}]"),
        _ => format!("[{ours}]"),
    })
}

fn run(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|e| format!("{name}: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!("{name}: {}", String::from_utf8_lossy(&output.stderr).trim()))
    }
}

async fn shell() -> zbus::Result<ExtensionsProxy<'static>> {
    let bus = session_bus_connection().await.map_err(zbus::Error::Failure)?;
    ExtensionsProxy::new(&bus).await
}

/// Asks GNOME Shell. An error means that there is none.
pub async fn state() -> zbus::Result<State> {
    let shell = shell().await?;
    let version = shell.shell_version().await?;
    let major = version.split('.').next().unwrap_or_default();
    let metadata: Json = serde_json::from_str(METADATA).unwrap_or_default();
    let tested = metadata["shell-version"].as_array().is_some_and(|all| all.iter().any(|v| v == major));
    if !tested {
        return Ok(State::Unsupported);
    }
    let info = shell.get_extension_info(UUID).await?;
    let loaded = info.get("version-name").and_then(|name| <&str>::try_from(name).ok());
    Ok(if loaded == Some(&build()) {
        State::Ready
    } else if is_up_to_date() {
        State::WaitsForLogin
    } else if loaded.is_some() {
        State::Outdated
    } else {
        State::NotInstalled
    })
}

/// Turns it on in the running GNOME Shell.
pub async fn enable() -> zbus::Result<bool> {
    shell().await?.enable_extension(UUID).await
}

/// Other extensions that are on and may do the same as ours. Only asks, changes nothing.
pub async fn others() -> Vec<Other> {
    let Ok(shell) = shell().await else {
        return Vec::new();
    };
    let mut others = Vec::new();
    for (uuid, job, condition) in OTHERS {
        let Ok(info) = shell.get_extension_info(uuid).await else {
            continue;
        };
        let text = |key| info.get(key).and_then(|value| <&str>::try_from(value).ok());
        if info.get("state").and_then(|s| f64::try_from(s).ok()) == Some(1.0) {
            others.push(Other {
                job,
                name: text("name").unwrap_or(uuid).to_string(),
                dir: text("path").unwrap_or_default().into(),
                condition,
            });
        }
    }
    others
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_added_once_to_the_enabled_ones() {
        let ours = format!("['{UUID}']");
        assert_eq!(with_us("@as []").as_ref(), Some(&ours));
        assert_eq!(with_us("[]").as_ref(), Some(&ours));
        assert_eq!(with_us("['a@b']"), Some(format!("['a@b', '{UUID}']")));
        assert_eq!(with_us(&ours), None);
    }
}
