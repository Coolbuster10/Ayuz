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

//! The background program: touchpad gestures, moving keyboard light, and the
//! light after login and sleep. It has no window, no tray and no GTK. It waits
//! for events, and ends when all of this is turned off.

use ayuz_core::services::background::{self, BUS_NAME, Work};
use ayuz_core::services::config::{AppConfig, KeyboardLight};
use ayuz_core::services::dbus::{LogindManagerProxy, system_bus_connection};
use ayuz_core::services::lamp_array::{Command, Event, Keyboard};
use ayuz_core::services::typing_watch::{self, TypingConfig};
use ayuz_core::services::{edge_gestures, kde_brightness};
use futures_util::StreamExt;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::unix::AsyncFd;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// The keyboard did not take the last light, so the same light has to be sent again.
static LIGHT_FAILED: AtomicBool = AtomicBool::new(false);

fn main() {
    tracing_subscriber::fmt::init();
    // SAFETY: geteuid has no preconditions and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("ayuz-background: {}", rust_i18n::t!("error_running_as_root"));
        std::process::exit(1);
    }
    let show_light = std::env::args().any(|arg| arg == background::SHOW_LIGHT);
    // One thread: there is never much to do.
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .and_then(|runtime| runtime.block_on(run(show_light)));
    if let Err(e) = result {
        eprintln!("ayuz-background: {e}");
        std::process::exit(1);
    }
}

rust_i18n::i18n!("locales", fallback = "en");

async fn run(show_light: bool) -> io::Result<()> {
    // Before the config is read, so that no change is missed.
    let mut config_file = ConfigFile::watch()?;

    let bus = kde_brightness::session_bus_connection()
        .await
        .map_err(io::Error::other)?;
    if !take_name(&bus).await {
        return Ok(());
    }

    if !show_light && background::window_has_to_stay() {
        start_hidden_window();
    }

    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let logind = match system_bus_connection().await {
        Ok(bus) => LogindManagerProxy::new(&bus).await.ok(),
        Err(_) => None,
    };
    // Without logind everything still works, only the light does not come back after sleep.
    let mut sleep = match &logind {
        Some(logind) => logind.receive_prepare_for_sleep().await.ok(),
        None => None,
    };

    let mut running = Running::default();
    let mut work = Work::of(AppConfig::load().active_profile());
    // At login a steady light is left alone unless it should be restored.
    if !show_light && !work.goes_on() {
        return Ok(());
    }
    if !show_light && !work.restore_light && !work.light.is_some_and(|l| l.mode.moves()) {
        running.shown = work.light;
    }
    loop {
        running.apply(&work).await;
        if !work.goes_on() {
            // From here on the window starts a new one. What it wrote before
            // that is seen here.
            let _ = bus.release_name(BUS_NAME).await;
            if !config_file.has_changed() || !take_name(&bus).await {
                break;
            }
            work = read_work();
            continue;
        }
        tokio::select! {
            () = config_file.changed() => {
                work = read_work();
            }
            Some(signal) = next(&mut sleep) => {
                if let Ok(args) = signal.args() {
                    running.sleep(args.start, &work);
                }
            }
            _ = terminate.recv() => break,
            _ = interrupt.recv() => break,
        }
    }
    running.stop().await;
    Ok(())
}

async fn take_name(bus: &zbus::Connection) -> bool {
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue.into();
    bus.request_name_with_flags(BUS_NAME, flags).await.is_ok()
}

fn read_work() -> Work {
    AppConfig::invalidate_cache();
    Work::of(AppConfig::load().active_profile())
}

async fn next<S: futures_util::Stream + Unpin>(stream: &mut Option<S>) -> Option<S::Item> {
    match stream {
        Some(stream) => stream.next().await,
        None => std::future::pending().await,
    }
}

/// NumberPad, automatic backlight and the like still need the process of the window.
fn start_hidden_window() {
    if let Some(program) = background::sibling() {
        let started = std::process::Command::new(&program)
            .arg("--hidden")
            .process_group(0)
            .spawn();
        if let Err(e) = started {
            tracing::warn!("{}: {e}", program.display());
        }
    }
}

/// What is going on now.
#[derive(Default)]
struct Running {
    gestures: Option<(ayuz_core::services::config::GestureSettings, JoinHandle<()>)>,
    typing: Option<(watch::Sender<TypingConfig>, JoinHandle<()>)>,
    keyboard: Option<Keyboard>,
    /// The light that the keyboard shows.
    shown: Option<KeyboardLight>,
}

impl Running {
    async fn apply(&mut self, work: &Work) {
        let same = self.gestures.as_ref().map(|(settings, _)| *settings) == work.gestures;
        if !same {
            self.stop_gestures();
            self.gestures = work
                .gestures
                .map(|settings| (settings, tokio::spawn(edge_gestures::run(settings))));
        }

        match (&self.typing, work.typing) {
            (Some((config, _)), Some(new)) => {
                let _ = config.send(new);
            }
            (None, Some(new)) => {
                let (config, inbox) = watch::channel(new);
                self.typing = Some((config, tokio::spawn(typing_watch::run(inbox))));
            }
            (Some(_), None) => self.stop_typing().await,
            (None, None) => {}
        }

        if LIGHT_FAILED.swap(false, Ordering::Relaxed) || work.light != self.shown {
            self.shown = work.light;
            if let Some(light) = work.light {
                self.keyboard
                    .get_or_insert_with(|| Keyboard::start(report))
                    .send(Command::Show(light));
            }
        }
        // A steady light stays by itself.
        if !work.light.is_some_and(|l| work.restore_light || l.mode.moves()) {
            self.keyboard = None;
        }
    }

    fn sleep(&mut self, asleep: bool, work: &Work) {
        if let Some(light) = work.light
            && work.goes_on()
            && (work.restore_light || light.mode.moves())
        {
            let keyboard = self
                .keyboard
                .get_or_insert_with(|| Keyboard::start(report));
            if asleep {
                keyboard.send(Command::Sleep);
            } else {
                keyboard.send(Command::Show(light));
                keyboard.send(Command::Wake);
            }
        }
        // Some touchpads come back as a new device.
        if !asleep && self.gestures.as_ref().is_some_and(|(_, task)| task.is_finished()) {
            self.gestures = work
                .gestures
                .map(|settings| (settings, tokio::spawn(edge_gestures::run(settings))));
        }
    }

    fn stop_gestures(&mut self) {
        if let Some((_, task)) = self.gestures.take() {
            task.abort();
        }
    }

    /// It turns the touchpad on again before it ends.
    async fn stop_typing(&mut self) {
        if let Some((config, task)) = self.typing.take() {
            drop(config);
            let _ = task.await;
        }
    }

    async fn stop(mut self) {
        self.stop_gestures();
        self.stop_typing().await;
        // Dropping the keyboard waits until an effect has ended in a steady light.
    }
}

fn report(event: Event) {
    match event {
        Event::Ready(_) => {}
        Event::NoPermission => {
            LIGHT_FAILED.store(true, Ordering::Relaxed);
            tracing::warn!("No permission for the keyboard light");
        }
        Event::Failed(error) => {
            LIGHT_FAILED.store(true, Ordering::Relaxed);
            tracing::warn!("Keyboard light: {error}");
        }
    }
}

/// Wakes up when the config file has been replaced or written.
struct ConfigFile {
    inotify: AsyncFd<OwnedFd>,
}

impl ConfigFile {
    fn watch() -> io::Result<Self> {
        let dir = AppConfig::config_dir().ok_or(io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(&dir)?;
        let dir = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
        // SAFETY: no pointers; the result is checked.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the new descriptor belongs to nobody else.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let events = libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE;
        // SAFETY: `dir` is a valid C string that outlives the call.
        if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), dir.as_ptr(), events) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            inotify: AsyncFd::new(fd)?,
        })
    }

    async fn changed(&mut self) {
        let Ok(mut ready) = self.inotify.readable().await else {
            // Cannot happen while the runtime lives. Do not spin if it does.
            return std::future::pending().await;
        };
        drain(ready.get_inner());
        ready.clear_ready();
    }

    fn has_changed(&self) -> bool {
        drain(self.inotify.get_ref())
    }
}

/// Reads all events that are there. Which file it was does not matter.
fn drain(inotify: &OwnedFd) -> bool {
    let mut events = [0u8; 4096];
    let mut any = false;
    loop {
        // SAFETY: the buffer is valid for its whole length.
        let read = unsafe {
            libc::read(inotify.as_raw_fd(), events.as_mut_ptr().cast(), events.len())
        };
        if read <= 0 {
            return any;
        }
        any = true;
    }
}
