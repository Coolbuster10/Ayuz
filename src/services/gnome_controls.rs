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

//! What the GNOME Shell extension of this repository (`gnome-extension/controls.js`) offers.

#[zbus::proxy(
    interface = "io.github.coolbuster10.ayuz.Controls",
    default_service = "org.gnome.Shell",
    default_path = "/io/github/coolbuster10/ayuz/Controls",
    gen_blocking = false
)]
pub trait Controls {
    /// Changes by a part of the full range and shows GNOME's own overlay.
    fn adjust_volume(&self, change: f64) -> zbus::Result<()>;
    fn adjust_brightness(&self, change: f64) -> zbus::Result<()>;
    /// `level` is 0 to 1, or negative if the length is unknown.
    fn show_seek(&self, forward: bool, label: &str, level: f64) -> zbus::Result<()>;
    /// Whether the window in front plays media, with nobody writing in it, and its desktop ID.
    fn can_press_keys(&self, title: &str) -> zbus::Result<(bool, String)>;
    /// Left (negative) or right, one after the other. `false` if that is not allowed now.
    fn press_arrows(&self, count: i32, title: &str) -> zbus::Result<bool>;
    fn press_space(&self, title: &str) -> zbus::Result<bool>;
}
