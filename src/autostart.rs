// Ayuz - Unofficial Control Center for Asus Laptops
// Copyright (C) 2026 Guido Philipp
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

use directories::BaseDirs;
use std::path::{Path, PathBuf};

const DESKTOP_FILENAME: &str = "de.guido.ayuz.desktop";

fn autostart_path() -> Option<PathBuf> {
    BaseDirs::new().map(|d| d.config_dir().join("autostart").join(DESKTOP_FILENAME))
}

/// The program that login should start: this one, wherever it was built or installed.
fn program() -> Option<PathBuf> {
    match std::env::var_os("APPIMAGE") {
        Some(image) => Some(image.into()),
        None => std::env::current_exe().ok(),
    }
}

fn entry(program: &Path) -> String {
    // Quoting rules of the Desktop Entry Specification for Exec.
    let quoted: String = program
        .to_string_lossy()
        .chars()
        .flat_map(|c| match c {
            '"' | '`' | '$' => vec!['\\', '\\', c],
            '\\' => vec!['\\'; 4],
            '%' => vec!['%', '%'],
            c => vec![c],
        })
        .collect();
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Ayuz\n\
         Exec=\"{quoted}\" --hidden\n\
         Hidden=false\n\
         StartupNotify=false\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

/// `true` only if login starts this program and not another copy of Ayuz.
pub fn is_enabled() -> bool {
    let (Some(path), Some(program)) = (autostart_path(), program()) else {
        return false;
    };
    let installed = program == Path::new("/usr/bin/ayuz");
    std::fs::read_to_string(path).is_ok_and(|text| {
        // Ayuz 1.1.x wrote the bare name.
        text == entry(&program) || (installed && text.contains("Exec=ayuz --hidden"))
    })
}

pub fn set_enabled(enable: bool) {
    let (Some(path), Some(program)) = (autostart_path(), program()) else {
        return;
    };
    if enable {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, entry(&program));
    } else {
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_is_quoted() {
        assert!(entry(Path::new("/home/me/my apps/ayuz")).contains("\nExec=\"/home/me/my apps/ayuz\" --hidden\n"));
        assert!(entry(Path::new("/50%/a$b")).contains("Exec=\"/50%%/a\\\\$b\""));
    }
}
