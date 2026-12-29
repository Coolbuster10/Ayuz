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

//! Keyboard light over HID LampArray, the standard behind Windows "Dynamic
//! Lighting" (HID Usage Tables, page 0x59 "Lighting and Illumination").
//!
//! Written from the standard. github.com/vrgb-dev/vrgb (MIT) was studied to
//! learn that the ITE5570 of the Vivobook S14 M5406WA follows it; no code of it
//! is used.
//!
//! Only three reports exist here: attributes (read), control and range update.
//! Their IDs come from the standard page in the device's own descriptor. The
//! ITE5570 also has a look-alike collection on a vendor page, which is ignored.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::config::{KeyboardLight, LightMode};

const SYS_HIDRAW_DIR: &str = "/sys/class/hidraw";
/// Bus, vendor and product as the kernel writes them in `HID_ID`.
const ITE5570: &str = "0018:00000B05:00005570";

/// Gives the user who sits at the laptop access to this one device.
pub const UDEV_RULE: &str = r#"SUBSYSTEM=="hidraw", KERNELS=="0018:0B05:5570.*", TAG+="uaccess""#;
pub const UDEV_RULE_FILE: &str = "/etc/udev/rules.d/70-ayuz-keyboard-light.rules";

const LIGHTING_PAGE: u32 = 0x59;
const USAGE_ATTRIBUTES: u32 = 0x02;
const USAGE_RANGE_UPDATE: u32 = 0x60;
const USAGE_CONTROL: u32 = 0x70;

const FRAME: Duration = Duration::from_millis(50);
const BREATH_SECONDS: f64 = 4.0;
const RAINBOW_SECONDS: f64 = 8.0;
/// After sleep the device can be away for a moment.
const RETRY_EVERY: Duration = Duration::from_secs(1);
const RETRIES: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReportIds {
    attributes: u8,
    range_update: u8,
    control: u8,
}

/// The keyboard, if this laptop has it. Reads sysfs only, so it needs no permission.
fn find() -> Option<(PathBuf, ReportIds)> {
    fs::read_dir(SYS_HIDRAW_DIR)
        .ok()?
        .flatten()
        .find_map(|entry| {
            let device = entry.path().join("device");
            let uevent = fs::read_to_string(device.join("uevent")).ok()?;
            if !uevent
                .lines()
                .any(|line| line.strip_prefix("HID_ID=") == Some(ITE5570))
            {
                return None;
            }
            let ids = report_ids(&fs::read(device.join("report_descriptor")).ok()?)?;
            Some((Path::new("/dev").join(entry.file_name()), ids))
        })
}

pub fn is_present() -> bool {
    find().is_some()
}

/// The number of zones. Only reads, so the light stays as it is.
pub fn zones() -> io::Result<u16> {
    LampArray::open().map(|lamp_array| lamp_array.lamps)
}

/// Finds the report IDs of the three LampArray reports in a HID report descriptor.
fn report_ids(descriptor: &[u8]) -> Option<ReportIds> {
    let (mut page, mut id) = (0u32, 0u8);
    let mut usage = None;
    let mut open: Vec<Option<(u32, u32)>> = Vec::new();
    let (mut attributes, mut range_update, mut control) = (None, None, None);
    let mut rest = descriptor;

    while let [prefix, tail @ ..] = rest {
        let size = [0, 1, 2, 4][usize::from(prefix & 3)];
        let data = tail.get(..size)?;
        rest = &tail[size..];
        let value = data
            .iter()
            .rev()
            .fold(0u32, |v, &byte| v << 8 | u32::from(byte));
        match prefix & 0xFC {
            0x04 => page = value,
            0x84 => id = value as u8,
            // Only the usage right before a collection names that collection.
            0x08 if size == 4 => usage = Some((value >> 16, value & 0xFFFF)),
            0x08 => usage = Some((page, value)),
            0xA0 => open.push(usage.take()),
            0xC0 => {
                open.pop();
            }
            // Input, output, feature: the collection around it has this report ID.
            0x80 | 0x90 | 0xB0 => {
                usage = None;
                if let Some(Some((LIGHTING_PAGE, name))) = open.last() {
                    let slot = match *name {
                        USAGE_ATTRIBUTES => &mut attributes,
                        USAGE_RANGE_UPDATE => &mut range_update,
                        USAGE_CONTROL => &mut control,
                        _ => continue,
                    };
                    slot.get_or_insert(id);
                }
            }
            _ => {}
        }
    }
    Some(ReportIds {
        attributes: attributes?,
        range_update: range_update?,
        control: control?,
    })
}

struct LampArray {
    file: File,
    ids: ReportIds,
    lamps: u16,
    frame: Duration,
    /// The firmware has handed over the light since the device was opened.
    in_control: bool,
}

impl LampArray {
    /// Opens the keyboard and reads its attributes. Nothing is written before
    /// the device has answered as a LampArray.
    fn open() -> io::Result<Self> {
        let (path, ids) = find().ok_or(io::ErrorKind::NotFound)?;
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        // Report ID, lamp count (u16), width, height, depth, kind, shortest update time in µs (u32 each).
        let mut report = [0u8; 23];
        report[0] = ids.attributes;
        feature_ioctl(&file, 0x07, &mut report)?;
        let lamps = u16::from_le_bytes([report[1], report[2]]);
        if lamps == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "LampArray without lamps",
            ));
        }
        let shortest = u32::from_le_bytes([report[19], report[20], report[21], report[22]]);
        let frame = FRAME
            .max(Duration::from_micros(shortest.into()))
            .min(RETRY_EVERY);
        Ok(Self {
            file,
            ids,
            lamps,
            frame,
            in_control: false,
        })
    }

    /// Autonomous mode off: the light follows us and not the firmware.
    fn take_control(&mut self) -> io::Result<()> {
        feature_ioctl(&self.file, 0x06, &mut [self.ids.control, 0])?;
        self.in_control = true;
        Ok(())
    }

    fn show(&self, [r, g, b, intensity]: [u8; 4]) -> io::Result<()> {
        let [last_low, last_high] = (self.lamps - 1).to_le_bytes();
        // 1 = "update complete", then the first and the last lamp.
        let mut report = [
            self.ids.range_update,
            1,
            0,
            0,
            last_low,
            last_high,
            r,
            g,
            b,
            intensity,
        ];
        feature_ioctl(&self.file, 0x06, &mut report)
    }
}

/// `HIDIOCSFEATURE` (0x06) or `HIDIOCGFEATURE` (0x07) with the length of `report`.
fn feature_ioctl(file: &File, number: u32, report: &mut [u8]) -> io::Result<()> {
    let request = 0xC000_0000 | (report.len() as u32) << 16 | u32::from(b'H') << 8 | number;
    // SAFETY: the length in `request` is that of `report`, which outlives the call.
    let result = unsafe { libc::ioctl(file.as_raw_fd(), request as _, report.as_mut_ptr()) };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Color and intensity `seconds` after the light was switched to this mode.
fn frame_at(light: &KeyboardLight, seconds: f64) -> [u8; 4] {
    let [r, g, b] = light.color;
    let full = f64::from(light.brightness.clamp(1, 100)) * 255.0 / 100.0;
    match light.mode {
        LightMode::Off => [0; 4],
        LightMode::Static => [r, g, b, full.round() as u8],
        LightMode::Breathing => {
            let wave = (1.0 + (seconds / BREATH_SECONDS * std::f64::consts::TAU).cos()) / 2.0;
            [r, g, b, (full * wave).round() as u8]
        }
        LightMode::Rainbow => {
            let [r, g, b] = hue(seconds / RAINBOW_SECONDS);
            [r, g, b, full.round() as u8]
        }
    }
}

/// Fully saturated color; `turn` 0 and 1 are red.
fn hue(turn: f64) -> [u8; 3] {
    [0.0, 2.0 / 3.0, 1.0 / 3.0].map(|shift| {
        let distance = ((turn + shift).rem_euclid(1.0) * 6.0 - 3.0).abs() - 1.0;
        (distance.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show(KeyboardLight),
    Sleep,
    Wake,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The keyboard answered as a LampArray with this many zones.
    Ready(u16),
    NoPermission,
    Failed(String),
}

/// Owns the thread that talks to the keyboard, so that a slow device never
/// blocks the window and reports never overlap.
pub struct Keyboard {
    commands: Option<Sender<Command>>,
    thread: Option<JoinHandle<()>>,
}

impl LightMode {
    /// Needs a program that keeps sending it.
    pub fn moves(self) -> bool {
        matches!(self, Self::Breathing | Self::Rainbow)
    }
}

impl Keyboard {
    pub fn start(report: impl Fn(Event) + Send + 'static) -> Self {
        let (commands, inbox) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("keyboard-light".into())
            .spawn(move || run(&inbox, &report))
            .ok();
        Self {
            commands: Some(commands),
            thread,
        }
    }

    pub fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }
}

impl Drop for Keyboard {
    /// Waits until the thread has left the light in a steady state.
    fn drop(&mut self) {
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(inbox: &Receiver<Command>, report: &impl Fn(Event)) {
    let mut lamp_array: Option<LampArray> = None;
    let mut light: Option<KeyboardLight> = None;
    let mut began = Instant::now();
    let mut asleep = false;
    let mut waiting = false;
    let mut failures = 0;
    // When the next report is due; `None` waits for a command.
    let mut due = Some(Instant::now());

    loop {
        let received = match due {
            Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match received {
            Ok(first) => {
                // Only the newest of many slider steps matters.
                for command in std::iter::once(first).chain(inbox.try_iter()) {
                    match command {
                        Command::Show(new) => {
                            if light.is_none_or(|old| old.mode != new.mode) {
                                began = Instant::now();
                            }
                            light = Some(new);
                            waiting = true;
                        }
                        Command::Sleep => asleep = true,
                        Command::Wake => {
                            asleep = false;
                            // The firmware may have reset the light: take control again.
                            lamp_array = None;
                        }
                    }
                }
                failures = 0;
                due = (!asleep).then(Instant::now);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => {
                // The last command may not have been carried out yet.
                if waiting && !asleep {
                    let _ = draw(&mut lamp_array, light.as_ref(), Instant::now(), report);
                }
                // An effect ends with the program: stop at the full color.
                if let (Some(lamps), Some(light)) = (&lamp_array, light)
                    && light.mode == LightMode::Breathing
                {
                    let _ = lamps.show(frame_at(&light, 0.0));
                }
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        match draw(&mut lamp_array, light.as_ref(), began, report) {
            Ok(next) => {
                failures = 0;
                waiting = false;
                due = next.map(|frame| Instant::now() + frame);
            }
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                report(Event::NoPermission);
                due = None;
            }
            Err(e) => {
                lamp_array = None;
                failures += 1;
                due = (failures <= RETRIES).then(|| Instant::now() + RETRY_EVERY);
                if due.is_none() {
                    report(Event::Failed(e.to_string()));
                }
            }
        }
    }
}

/// Shows the current frame. Returns the time to the next one, `None` for a steady light.
fn draw(
    lamp_array: &mut Option<LampArray>,
    light: Option<&KeyboardLight>,
    began: Instant,
    report: &impl Fn(Event),
) -> io::Result<Option<Duration>> {
    let lamps = match lamp_array {
        Some(lamps) => lamps,
        None => {
            let lamps = lamp_array.insert(LampArray::open()?);
            report(Event::Ready(lamps.lamps));
            lamps
        }
    };
    let Some(light) = light else {
        return Ok(None);
    };
    let animated = light.mode.moves();
    if !lamps.in_control || !animated {
        lamps.take_control()?;
    }
    lamps.show(frame_at(light, began.elapsed().as_secs_f64()))?;
    Ok(animated.then_some(lamps.frame))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `report_descriptor` of the ITE5570 in a Vivobook S14 M5406WA, BIOS 316.
    const M5406WA: &[u8] = include_bytes!("../../tests/ite5570_m5406wa.desc");

    fn light(mode: LightMode) -> KeyboardLight {
        KeyboardLight {
            mode,
            color: [0, 170, 255],
            brightness: 50,
        }
    }

    #[test]
    fn finds_the_standard_reports_of_the_m5406wa() {
        let ids = ReportIds {
            attributes: 0x41,
            range_update: 0x45,
            control: 0x46,
        };
        assert_eq!(report_ids(M5406WA), Some(ids));
    }

    #[test]
    fn ignores_the_vendor_copy() {
        let vendor = M5406WA
            .windows(3)
            .position(|w| w == [0x06, 0x59, 0xFF])
            .unwrap();
        assert_eq!(report_ids(&M5406WA[vendor..]), None);
    }

    #[test]
    fn broken_descriptors_are_refused() {
        for end in 0..M5406WA.len() / 2 {
            assert_eq!(report_ids(&M5406WA[..end]), None);
        }
    }

    #[test]
    fn frames() {
        assert_eq!(frame_at(&light(LightMode::Off), 1.0), [0; 4]);
        assert_eq!(frame_at(&light(LightMode::Static), 9.0), [0, 170, 255, 128]);
        assert_eq!(frame_at(&light(LightMode::Breathing), 0.0)[3], 128);
        assert_eq!(
            frame_at(&light(LightMode::Breathing), BREATH_SECONDS / 2.0)[3],
            0
        );
        assert_eq!(frame_at(&light(LightMode::Rainbow), 0.0), [255, 0, 0, 128]);
        assert_eq!(hue(1.0 / 3.0), [0, 255, 0]);
        assert_eq!(hue(2.0 / 3.0), [0, 0, 255]);
    }
}
