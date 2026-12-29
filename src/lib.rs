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

//! Everything that works without a window, shared by the settings window
//! (`main.rs`) and the background program (`background.rs`).

pub mod autostart;
pub mod services;
pub mod sys_paths;

rust_i18n::i18n!("locales", fallback = "en");

/// Not the ID of the original Ayuz, so that both can be installed and run side by side.
pub const APP_ID: &str = "io.github.coolbuster10.ayuz";
pub const NUMBERPAD_SOCKET: &str = "ayuz-vivobook-numberpad";
