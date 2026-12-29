// Ayuz - Unofficial Control Center for Asus Laptops
// Copyright (C) 2026 Guido Philipp
// Changed by Coolbuster10 on 2026-12-29: recognizer, seeking, overlay.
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

//! Edge gestures of the touchpad: volume at the left edge, brightness at the
//! right, seeking and play/pause at the top.

use evdev::uinput::VirtualDevice;
use evdev::{AbsoluteAxisCode as Axis, AttributeSet, Device, EventSummary, EventType, InputEvent, KeyCode};
use rust_i18n::t;
use std::time::{Duration, SystemTime};
use tokio::sync::mpsc;

use super::config::GestureSettings;
use super::evdev_runner::{find_touchpad, open_event_stream, touchpad_abs_bounds};
use super::gesture_recognizer::{Action, Recognizer};
use super::gnome_controls::ControlsProxy;
use super::kde_brightness;
use super::media::{Media, Seek};
use crate::services::commands::{is_gnome_desktop, is_kde_desktop};

/// Used if the touchpad does not say how large it is.
const USUAL_WIDTH_MM: f64 = 120.0;
/// `ABS_MT_TOOL_TYPE` of a palm.
const PALM: i32 = 2;
/// Without the extension: one press of a brightness or volume key changes about this much.
const KEY_STEP: f64 = 0.05;

/// Reads the touchpad and carries out the gestures. Runs until it is aborted
/// or the touchpad is gone; waits for the kernel in between.
pub async fn run(settings: GestureSettings) {
    let Some(device) = find_touchpad() else {
        tracing::warn!("{}", t!("error_no_touchpad"));
        return;
    };
    let Some(pad) = Pad::of(&device) else { return };
    let Some(mut stream) = open_event_stream(device) else {
        return;
    };
    let output = match Output::new().await {
        Ok(output) => output,
        Err(e) => {
            tracing::warn!("Gestures: {e}");
            return;
        }
    };
    let (actions, inbox) = mpsc::unbounded_channel();
    // Dropped together with this function.
    let mut worker = tokio::task::JoinSet::new();
    worker.spawn(output.carry_out(inbox));

    let mut recognizer = Recognizer::new(pad.width_mm, pad.height_mm, settings);
    // The kernel only reports what has changed since the last report.
    let (mut x, mut y) = pad.now;
    let mut touching = false;
    let mut began = false;
    let mut rejected = false;

    loop {
        let event = match stream.next_event().await {
            Ok(event) => event,
            Err(e) => {
                tracing::warn!("{}", t!("error_event_read", error = e.to_string()));
                return;
            }
        };
        let at = event
            .timestamp()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or(Duration::ZERO);
        match event.destructure() {
            EventSummary::Key(_, KeyCode::BTN_TOUCH, value) => {
                touching = value == 1;
                began = touching;
                if !touching {
                    rejected = false;
                    if let Some(action) = recognizer.lifted(at) {
                        let _ = actions.send(action);
                    }
                }
            }
            EventSummary::Key(
                _,
                KeyCode::BTN_TOOL_DOUBLETAP
                | KeyCode::BTN_TOOL_TRIPLETAP
                | KeyCode::BTN_TOOL_QUADTAP
                | KeyCode::BTN_TOOL_QUINTTAP,
                1,
            )
            | EventSummary::AbsoluteAxis(_, Axis::ABS_MT_TOOL_TYPE, PALM) => rejected = true,
            EventSummary::AbsoluteAxis(_, axis, value) if axis == pad.x_axis => x = value,
            EventSummary::AbsoluteAxis(_, axis, value) if axis == pad.y_axis => y = value,
            EventSummary::Synchronization(..) if touching => {
                // Palm rejection: a touch that starts while typing never becomes a gesture.
                if began && super::typing_watch::gestures_suppressed() {
                    rejected = true;
                }
                began = false;
                let action = if rejected {
                    recognizer.reject()
                } else {
                    recognizer.finger(
                        f64::from(x) / pad.units_per_mm.0,
                        f64::from(y) / pad.units_per_mm.1,
                        at,
                    )
                };
                if let Some(action) = action {
                    let _ = actions.send(action);
                }
            }
            _ => {}
        }
    }
}

struct Pad {
    width_mm: f64,
    height_mm: f64,
    units_per_mm: (f64, f64),
    x_axis: Axis,
    y_axis: Axis,
    now: (i32, i32),
}

impl Pad {
    fn of(device: &Device) -> Option<Self> {
        let (width, height) = touchpad_abs_bounds(device)?;
        let state = device.get_abs_state().ok()?;
        // These follow the first finger, whatever the others do.
        let follows_first = device
            .supported_absolute_axes()
            .is_some_and(|axes| axes.contains(Axis::ABS_X) && axes.contains(Axis::ABS_Y));
        let (x_axis, y_axis) = if follows_first {
            (Axis::ABS_X, Axis::ABS_Y)
        } else {
            (Axis::ABS_MT_POSITION_X, Axis::ABS_MT_POSITION_Y)
        };
        let (x, y) = (&state[x_axis.0 as usize], &state[y_axis.0 as usize]);
        let units = |resolution: i32| {
            if resolution > 0 {
                f64::from(resolution)
            } else {
                f64::from(width) / USUAL_WIDTH_MM
            }
        };
        let units_per_mm = (units(x.resolution), units(y.resolution));
        Some(Self {
            width_mm: f64::from(width) / units_per_mm.0,
            height_mm: f64::from(height) / units_per_mm.1,
            units_per_mm,
            x_axis,
            y_axis,
            now: (x.value, y.value),
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Volume,
    Brightness,
}

struct Output {
    controls: ControlsProxy<'static>,
    media: Media,
    /// The real keys, for GNOME without the extension.
    keys: Option<VirtualDevice>,
    /// What has not made a whole key press or percent yet.
    rest: [f64; 2],
}

impl Output {
    async fn new() -> zbus::Result<Self> {
        let bus = kde_brightness::session_bus_connection()
            .await
            .map_err(zbus::Error::Failure)?;
        let controls = ControlsProxy::new(&bus).await?;
        Ok(Self {
            media: Media::new(bus, controls.clone()),
            controls,
            keys: None,
            rest: [0.0; 2],
        })
    }

    async fn carry_out(mut self, mut inbox: mpsc::UnboundedReceiver<Action>) {
        let mut seek: Option<(Seek, f64)> = None;
        while let Some(first) = inbox.recv().await {
            // What came in while the last step was carried out becomes one step:
            // the picture follows the finger and nothing piles up.
            let (mut volume, mut brightness, mut offset) = (0.0, 0.0, None);
            let mut next = Some(first);
            let mut last = None;
            while let Some(action) = next {
                match action {
                    Action::Volume(change) => volume += change,
                    Action::Brightness(change) => brightness += change,
                    Action::Seek(to) => offset = Some(to),
                    Action::SeekDone | Action::SeekCancelled | Action::PlayPause => {
                        last = Some(action);
                        break;
                    }
                }
                next = inbox.try_recv().ok();
            }
            if volume != 0.0 {
                self.adjust(Level::Volume, volume).await;
            }
            if brightness != 0.0 {
                self.adjust(Level::Brightness, brightness).await;
            }
            if let Some(offset) = offset {
                let way = match seek.take() {
                    Some((way, _)) => way,
                    None => self.media.begin_seek().await,
                };
                self.media.show(&way, offset).await;
                seek = Some((way, offset));
            }
            match last {
                Some(Action::SeekDone) => {
                    if let Some((way, offset)) = seek.take() {
                        self.media.finish(way, offset).await;
                    }
                }
                Some(Action::SeekCancelled) => seek = None,
                Some(Action::PlayPause) => self.media.play_pause().await,
                _ => {}
            }
        }
    }

    async fn adjust(&mut self, level: Level, change: f64) {
        let gnome = is_gnome_desktop();
        if gnome {
            let sent = match level {
                Level::Volume => self.controls.adjust_volume(change).await,
                Level::Brightness => self.controls.adjust_brightness(change).await,
            };
            if sent.is_ok() {
                return;
            }
        }
        let step = if gnome { KEY_STEP } else { 0.01 };
        let rest = &mut self.rest[level as usize];
        *rest += change;
        let steps = (*rest / step).trunc();
        *rest -= steps * step;
        let steps = steps as i32;
        if steps == 0 {
            return;
        }
        if gnome {
            self.press(level, steps);
        } else {
            set_directly(level, steps).await;
        }
    }

    fn press(&mut self, level: Level, steps: i32) {
        let key = match (level, steps > 0) {
            (Level::Volume, true) => KeyCode::KEY_VOLUMEUP,
            (Level::Volume, false) => KeyCode::KEY_VOLUMEDOWN,
            (Level::Brightness, true) => KeyCode::KEY_BRIGHTNESSUP,
            (Level::Brightness, false) => KeyCode::KEY_BRIGHTNESSDOWN,
        };
        if self.keys.is_none() {
            // The first presses are lost while the desktop gets to know the keyboard.
            match keyboard() {
                Ok(keys) => self.keys = Some(keys),
                Err(e) => tracing::warn!("{}: {e}", crate::sys_paths::DEV_UINPUT),
            }
        }
        if let Some(keys) = &mut self.keys {
            let press = |value| InputEvent::new(EventType::KEY.0, key.code(), value);
            for _ in 0..steps.unsigned_abs() {
                let _ = keys.emit(&[press(1)]).and_then(|()| keys.emit(&[press(0)]));
            }
        }
    }
}

fn keyboard() -> std::io::Result<VirtualDevice> {
    let keys: AttributeSet<KeyCode> = [
        KeyCode::KEY_VOLUMEUP,
        KeyCode::KEY_VOLUMEDOWN,
        KeyCode::KEY_BRIGHTNESSUP,
        KeyCode::KEY_BRIGHTNESSDOWN,
    ]
    .into_iter()
    .collect();
    VirtualDevice::builder()?
        .name("ayuz-gestures")
        .with_keys(&keys)?
        .build()
}

/// KDE, COSMIC and others: changes the value by whole percents.
async fn set_directly(level: Level, percent: i32) {
    let sign = if percent > 0 { '+' } else { '-' };
    let amount = percent.unsigned_abs();
    match level {
        Level::Volume => {
            run_action("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "0"]).await;
            let change = format!("{sign}{amount}%");
            run_action("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &change]).await;
        }
        Level::Brightness => {
            if is_kde_desktop() {
                match kde_brightness::adjust_brightness_relative(percent).await {
                    Ok(()) => return,
                    Err(e) => tracing::warn!(
                        "PowerDevil setBrightness failed, falling back to brightnessctl: {e}"
                    ),
                }
            }
            run_action("brightnessctl", &["set", &format!("{amount}%{sign}")]).await;
        }
    }
}

async fn run_action(program: &str, args: &[&str]) {
    let result = tokio::process::Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::null())
        .status()
        .await;
    if let Err(e) = result {
        tracing::warn!(
            "{}",
            t!("error_gesture_action", program = program, error = e.to_string())
        );
    }
}
