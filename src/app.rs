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

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::process::Command;

use crate::components::audio::{SoundModesModel, SoundModesMsg, VolumeModel};
use crate::components::display::ColorGamutModel;
use crate::components::display::gnome_oled::{self, GnomeOled};
use crate::components::display::OledCareModel;
use crate::components::display::OledDimmingModel;
use crate::components::display::TargetModeModel;
use crate::components::home::{HomeModel, HomeOutput};
use crate::components::audio::volume::VolumeMsg;
use crate::components::fans::FansModel;
use crate::components::keyboard_light::{KeyboardLightModel, KeyboardLightMsg};
use crate::components::display::color_gamut::ColorGamutMsg;
use crate::components::display::oled_care::OledCareMsg;
use crate::components::display::oled_dimming::OledDimmingMsg;
use crate::components::display::target_mode::TargetModeMsg;
use crate::components::keyboard::auto_backlight::AutoBacklightMsg;
use crate::components::keyboard::auto_backlight::AutoBacklightOutput;
use crate::components::keyboard::backlight_idle::BacklightIdleMsg;
use crate::components::keyboard::fn_key::FnKeyMsg;
use crate::components::touchpad::gestures::GesturesMsg;
use crate::components::touchpad::numberpad::NumberpadMsg;
use crate::components::touchpad::touchpad::TouchpadMsg;
use crate::components::touchpad::typing::TypingMsg;
use crate::components::system::apu_mem::ApuMemMsg;
use crate::components::system::battery::BatteryMsg;
use crate::components::system::gpu::GpuMsg;
use crate::components::animatrix::{AnimatrixModel, AnimatrixMsg};
use crate::components::aura::AuraPageModel;
use crate::components::aura::AuraPageMsg;
use crate::components::keyboard::AutoBacklightModel;
use crate::components::keyboard::BacklightIdleModel;
use crate::components::keyboard::FnKeyModel;
use crate::components::touchpad::GesturesModel;
use crate::components::touchpad::NumberpadModel;
use crate::components::touchpad::TouchpadModel;
use crate::components::touchpad::TypingModel;
use crate::components::system::apu_mem::ApuMemModel;
use crate::components::system::battery::BatteryModel;
use crate::components::system::fan::FanModel;
use crate::components::system::gpu::GpuModel;
use crate::search::sorted_nav_items;
use crate::tray;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::prelude::*;
use rust_i18n::t;
use std::rc::Rc;

/// Builds a Linux *abstract* (per-user-namespace) Unix socket address with the
/// given name. Returns None on non-Linux platforms where abstract sockets
/// are unsupported. Abstract addresses live in a separate namespace, do not
/// touch the filesystem, and are cleaned up automatically when the process
/// exits - exactly what we want for a tiny CLI -> running-GUI handshake.
pub(crate) fn abstract_socket_addr(name: &str) -> Option<std::os::unix::net::SocketAddr> {
    use std::os::linux::net::SocketAddrExt;
    std::os::unix::net::SocketAddr::from_abstract_name(name).ok()
}

macro_rules! launch_component {
    ($type:ty, $sender:expr) => {
        <$type>::builder()
            .launch(())
            .forward($sender.input_sender(), |msg: String| AppMsg::Error(msg))
    };
}

const HOME: &str = "home";
const SEARCH: &str = "search";

#[derive(Debug)]
pub enum AppMsg {
    /// Build this page now, it is about to be seen.
    OpenPage(&'static str),
    /// The search looks at all pages.
    OpenAllPages,
    ShowWindow,
    CloseWindow,
    QuitApp,
    Error(String),
    SetLanguage(String),
    ToggleAutostart(bool),
    ActivateProfile(String),
    LegacyMigrationAccepted,
    LegacyMigrationDeclined,
    TriggerManualMigration,
    /// Ambient keyboard-backlight settings changed; rebuild the idle-timeout resume command.
    AmbientBacklightChanged,
    /// asusd runs, so there may be Aura devices.
    AuraPossible,
}

pub struct AppModel {
    start_hidden: bool,
    window: gtk4::glib::WeakRef<adw::ApplicationWindow>,
    toast_overlay: adw::ToastOverlay,
    /// Only while the window is closed and an older feature still needs this process.
    tray: Option<ksni::Handle<tray::AyuzTray>>,
    _home: Controller<HomeModel>,
    pages: Pages,
}

/// The groups that the search can scroll to, of the pages that exist already.
pub type WidgetMap = Rc<RefCell<HashMap<&'static str, gtk4::Widget>>>;

/// The pages next to the home page. Each is built when it is first needed.
struct Pages {
    /// An empty place in the window for each page.
    places: HashMap<&'static str, adw::Bin>,
    rows: HashMap<&'static str, gtk4::ListBoxRow>,
    widgets: WidgetMap,
    display: Option<DisplayPage>,
    keyboard: Option<KeyboardPage>,
    keyboard_light: Option<Controller<KeyboardLightModel>>,
    fans: Option<Controller<FansModel>>,
    aura: Option<Controller<AuraPageModel>>,
    animatrix: Option<Controller<AnimatrixModel>>,
    touchpad: Option<TouchpadPage>,
    audio: Option<AudioPage>,
    system: Option<SystemPage>,
}

enum DisplayPage {
    Gnome,
    Other {
        oled_dimming: Controller<OledDimmingModel>,
        target_mode: Controller<TargetModeModel>,
        oled_care: Controller<OledCareModel>,
        color_gamut: Controller<ColorGamutModel>,
    },
}

struct KeyboardPage {
    auto_backlight: Controller<AutoBacklightModel>,
    backlight_idle: Controller<BacklightIdleModel>,
    fn_key: Controller<FnKeyModel>,
}

struct TouchpadPage {
    touchpad: Controller<TouchpadModel>,
    numberpad: Controller<NumberpadModel>,
    gestures: Controller<GesturesModel>,
    typing: Controller<TypingModel>,
}

struct AudioPage {
    sound_modes: Controller<SoundModesModel>,
    volume: Controller<VolumeModel>,
}

struct SystemPage {
    battery: Controller<BatteryModel>,
    _fan: Controller<FanModel>,
    gpu: Controller<GpuModel>,
    apu_mem: Controller<ApuMemModel>,
}

/// Whether this laptop and desktop can use a page at all. Cheap: it runs at every start.
fn page_is_possible(page: &str) -> bool {
    use crate::services::commands::{is_cosmic_desktop, is_gnome_desktop, is_kde_desktop};
    match page {
        "display" => is_kde_desktop() || is_cosmic_desktop() || is_gnome_desktop(),
        "fans" => crate::services::fan_service::is_installed(),
        "keyboard_light" => crate::services::lamp_array::is_present(),
        "animatrix" => {
            use crate::services::dbus_animatrix::{AnimatrixHardwareType, detect_animatrix_hardware};
            detect_animatrix_hardware() != AnimatrixHardwareType::Unsupported
        }
        // Follows when asusd has answered, see [`AppMsg::AuraPossible`].
        "aura" => false,
        _ => true,
    }
}

/// Pages with something that works from the start, not only when they are seen.
fn pages_at_start() -> Vec<&'static str> {
    let config = crate::services::config::AppConfig::load();
    let profile = config.active_profile();
    let mut pages = Vec::new();
    if profile.oled_dc_dimming < 100 && crate::services::commands::is_kde_desktop() {
        pages.push("display");
    }
    if crate::services::background::window_has_to_stay() {
        // The backlight, the hotkey with its fan profile, and the NumberPad.
        pages.extend(["keyboard", "touchpad", "system"]);
    }
    pages
}

impl AppModel {
    /// Broadcasts the active profile's settings to every sub-component.
    ///
    /// Each `LoadProfile` message is the canonical entry point that tells a
    /// component to overwrite its in-memory state with the values from
    /// `profile`. Grouped per page so the call sites stay readable. The power
    /// profile is left out on purpose: only a click on it may change it.
    fn distribute_profile(&mut self, p: &crate::services::config::Profile, sender: &ComponentSender<Self>) {
        // Most settings are applied by the component on their page.
        self.open_all_pages(sender);
        let pages = &self.pages;
        match &pages.display {
            Some(DisplayPage::Other { oled_dimming, target_mode, oled_care, color_gamut }) => {
                oled_dimming.sender().emit(OledDimmingMsg::LoadProfile(p.oled_dc_dimming));
                target_mode.sender().emit(TargetModeMsg::LoadProfile(p.target_mode_active));
                color_gamut.sender().emit(ColorGamutMsg::LoadProfile(p.color_profile_index));
                oled_care.sender().emit(OledCareMsg::LoadProfile {
                    pixel_refresh: p.oled_care_pixel_refresh,
                    panel_autohide: p.oled_care_panel_autohide,
                    transparency: p.oled_care_transparency,
                });
            }
            Some(DisplayPage::Gnome) => gnome_oled::load_profile(p),
            None => {}
        }

        if let Some(audio) = &pages.audio {
            audio.sound_modes.sender().emit(SoundModesMsg::LoadProfile(p.audio_profile));
            audio.volume.sender().emit(VolumeMsg::LoadProfile(p.volume));
        }

        if let Some(keyboard) = &pages.keyboard {
            keyboard.auto_backlight.sender().emit(AutoBacklightMsg::LoadProfile {
                brighten: p.kbd_brighten_active,
                dim: p.kbd_dim_active,
                brighten_threshold: p.kbd_brighten_threshold,
                dim_threshold: p.kbd_dim_threshold,
            });
            keyboard.backlight_idle.sender().emit(BacklightIdleMsg::LoadProfile {
                mode: p.kbd_timeout_mode,
                ac_index: p.kbd_timeout_battery_ac_index,
                battery_index: p.kbd_timeout_battery_only_index,
            });
            keyboard.fn_key.sender().emit(FnKeyMsg::LoadProfile(p.input_fn_key_locked));
        }
        if let Some(keyboard_light) = &pages.keyboard_light {
            keyboard_light.sender().emit(KeyboardLightMsg::LoadProfile(p.keyboard_light));
        }
        if let Some(aura) = &pages.aura {
            aura.sender().emit(AuraPageMsg::LoadProfile {
                mode: p.aura_mode,
                zone: p.aura_zone,
                brightness: p.aura_brightness,
                colour_r: p.aura_colour_r,
                colour_g: p.aura_colour_g,
                colour_b: p.aura_colour_b,
                colour2_r: p.aura_colour2_r,
                colour2_g: p.aura_colour2_g,
                colour2_b: p.aura_colour2_b,
                speed: p.aura_speed.clone(),
                direction: p.aura_direction.clone(),
            });
        }
        if let Some(animatrix) = &pages.animatrix {
            animatrix.sender().emit(AnimatrixMsg::LoadProfile {
                enable_display: p.animatrix_enable_display,
                brightness: p.animatrix_brightness,
                builtins_enabled: p.animatrix_builtins_enabled,
                boot_anim: p.animatrix_boot_anim.clone(),
                awake_anim: p.animatrix_awake_anim.clone(),
                sleep_anim: p.animatrix_sleep_anim.clone(),
                shutdown_anim: p.animatrix_shutdown_anim.clone(),
                off_unplugged: p.animatrix_off_when_unplugged,
                off_suspended: p.animatrix_off_when_suspended,
                off_lid_closed: p.animatrix_off_when_lid_closed,
            });
        }
        if let Some(touchpad) = &pages.touchpad {
            touchpad.touchpad.sender().emit(TouchpadMsg::LoadProfile(p.touchpad_active));
            touchpad.gestures.sender().emit(GesturesMsg::LoadProfile(p.input_gestures_active, p.gestures));
            touchpad.numberpad.sender().emit(NumberpadMsg::LoadProfile(p.numberpad_active));
            touchpad.typing.sender().emit(TypingMsg::LoadProfile {
                disable_gestures: p.typing_disable_gestures,
                disable_touchpad: p.typing_disable_touchpad,
                delay_ms: p.typing_reactivation_delay_ms,
            });
        }

        if let Some(system) = &pages.system {
            system.battery.sender().emit(BatteryMsg::LoadProfile(p.battery_deep_sleep_active));
            system.gpu.sender().emit(GpuMsg::LoadProfile(p.gpu_mode));
            system.apu_mem.sender().emit(ApuMemMsg::LoadProfile(p.apu_mem));
        }
    }

    fn open_all_pages(&mut self, sender: &ComponentSender<Self>) {
        for (_, _, page) in crate::search::NAV_ITEMS {
            if self.pages.rows.get(page).is_some_and(|row| row.get_visible()) {
                self.open_page(page, sender);
            }
        }
    }

    /// Builds a page if this has not happened yet.
    fn open_page(&mut self, page: &str, sender: &ComponentSender<Self>) {
        let pages = &mut self.pages;
        let Some(place) = pages.places.get(page) else { return };
        if place.child().is_some() {
            return;
        }
        let content = adw::PreferencesPage::new();
        let mut widgets = pages.widgets.borrow_mut();
        let mut add = |name: &'static str, group: &adw::PreferencesGroup| {
            content.add(group);
            widgets.insert(name, group.clone().upcast());
        };
        match page {
            "display" if crate::services::commands::is_gnome_desktop() => {
                let gnome = GnomeOled::new({
                    let sender = sender.input_sender().clone();
                    move |error| sender.emit(AppMsg::Error(error))
                });
                let names = ["gnome_setup", "oled_dimming", "target_mode", "oled_care"];
                for (name, group) in names.into_iter().zip(gnome.groups()) {
                    add(name, group);
                }
                pages.display = Some(DisplayPage::Gnome);
            }
            "display" => {
                let oled_dimming = launch_component!(OledDimmingModel, sender);
                let target_mode = launch_component!(TargetModeModel, sender);
                let oled_care = launch_component!(OledCareModel, sender);
                let color_gamut = launch_component!(ColorGamutModel, sender);
                add("oled_dimming", oled_dimming.widget());
                add("target_mode", target_mode.widget());
                add("oled_care", oled_care.widget());
                add("color_gamut", color_gamut.widget());
                pages.display = Some(DisplayPage::Other { oled_dimming, target_mode, oled_care, color_gamut });
            }
            "fans" => {
                let fans = launch_component!(FansModel, sender);
                add("fans", fans.widget());
                pages.fans = Some(fans);
            }
            "keyboard_light" => {
                let keyboard_light = launch_component!(KeyboardLightModel, sender);
                add("keyboard_light", keyboard_light.widget());
                pages.keyboard_light = Some(keyboard_light);
            }
            "aura" => {
                let aura = launch_component!(AuraPageModel, sender);
                let widget = aura.widget();
                widgets.insert("aura", widget.clone().upcast());
                if let Some(row) = pages.rows.get(page) {
                    show_with(row, widget.upcast_ref());
                }
                // Aura page hosts a Box of dynamic per-device PreferencesGroups
                // (built by AuraPageModel). PreferencesPage can't host non-PreferencesGroup
                // children directly, so we replicate its clamping/scrolling layout manually.
                let inner = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Vertical)
                    .spacing(24)
                    .margin_top(24)
                    .margin_bottom(24)
                    .margin_start(12)
                    .margin_end(12)
                    .build();
                inner.append(widget);
                let clamp = adw::Clamp::builder()
                    .maximum_size(600)
                    .tightening_threshold(400)
                    .child(&inner)
                    .build();
                let scrolled = gtk4::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk4::PolicyType::Never)
                    .vexpand(true)
                    .child(&clamp)
                    .build();
                place.set_child(Some(&scrolled));
                pages.aura = Some(aura);
                return;
            }
            "animatrix" => {
                let animatrix = launch_component!(AnimatrixModel, sender);
                add("animatrix", animatrix.widget());
                pages.animatrix = Some(animatrix);
            }
            "keyboard" => {
                let auto_backlight = AutoBacklightModel::builder()
                    .launch(())
                    .forward(sender.input_sender(), |msg| match msg {
                        AutoBacklightOutput::Error(e) => AppMsg::Error(e),
                        AutoBacklightOutput::AmbientChanged => AppMsg::AmbientBacklightChanged,
                    });
                let backlight_idle = launch_component!(BacklightIdleModel, sender);
                let fn_key = launch_component!(FnKeyModel, sender);
                add("auto_backlight", auto_backlight.widget());
                add("backlight_idle", backlight_idle.widget());
                add("fn_key", fn_key.widget());
                add("asus_key_hint", &build_asus_key_hint_group(sender));
                pages.keyboard = Some(KeyboardPage { auto_backlight, backlight_idle, fn_key });
            }
            "touchpad" => {
                let touchpad = launch_component!(TouchpadModel, sender);
                let numberpad = launch_component!(NumberpadModel, sender);
                let gestures = launch_component!(GesturesModel, sender);
                let typing = launch_component!(TypingModel, sender);
                add("touchpad", touchpad.widget());
                add("numberpad", numberpad.widget());
                add("gestures", gestures.widget());
                add("typing", typing.widget());
                tokio::spawn(listen_for_numberpad_toggle(numberpad.sender().clone()));
                pages.touchpad = Some(TouchpadPage { touchpad, numberpad, gestures, typing });
            }
            "audio" => {
                let volume = launch_component!(VolumeModel, sender);
                let sound_modes = launch_component!(SoundModesModel, sender);
                add("volume", volume.widget());
                add("sound_modes", sound_modes.widget());
                pages.audio = Some(AudioPage { sound_modes, volume });
            }
            "system" => {
                let battery = launch_component!(BatteryModel, sender);
                let fan = launch_component!(FanModel, sender);
                let gpu = launch_component!(GpuModel, sender);
                let apu_mem = launch_component!(ApuMemModel, sender);
                add("battery", battery.widget());
                add("fan", fan.widget());
                add("gpu", gpu.widget());
                add("apu_mem", apu_mem.widget());
                add("lang", &build_language_and_autostart_group(sender));
                if crate::services::migration::legacy_dir_exists() {
                    add("legacy_migration", &build_legacy_migration_group(sender));
                }
                let press = fan.sender().clone();
                tokio::spawn(crate::services::fan_hotkey::run(move || {
                    if crate::services::config::AppConfig::load().power_profile_hotkey {
                        press.emit(crate::components::system::fan::FanMsg::CycleFromHotkey);
                    }
                }));
                pages.system = Some(SystemPage { battery, _fan: fan, gpu, apu_mem });
            }
            _ => return,
        }
        place.set_child(Some(&content));
    }
}

/// Socket listener for `ayuz --toggle-numberpad`. The CLI short-circuit in
/// main.rs connects and writes one byte; each byte received here flips the
/// NumberPad Active/Idle state at runtime without re-launching the GUI.
async fn listen_for_numberpad_toggle(numberpad: relm4::Sender<NumberpadMsg>) {
    use tokio::io::AsyncReadExt;
    use tokio::net::UnixListener;
    let Some(addr) = abstract_socket_addr(crate::NUMBERPAD_SOCKET) else {
        return;
    };
    let listener = match std::os::unix::net::UnixListener::bind_addr(&addr)
        .and_then(|s| {
            s.set_nonblocking(true)?;
            Ok(s)
        })
        .and_then(UnixListener::from_std)
    {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("NumberPad IPC: failed to bind socket: {}", e);
            return;
        }
    };
    loop {
        match listener.accept().await {
            Ok((mut stream, _)) => {
                let numberpad = numberpad.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 1];
                    let read = tokio::time::timeout(
                        std::time::Duration::from_secs(1),
                        stream.read_exact(&mut buf),
                    )
                    .await;
                    if matches!(read, Ok(Ok(_))) {
                        numberpad.emit(NumberpadMsg::ToggleActive);
                    }
                });
            }
            Err(e) => {
                tracing::warn!("NumberPad IPC: accept failed: {}", e);
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}

#[relm4::component(pub)]
impl SimpleComponent for AppModel {
    type Init = bool;
    type Input = AppMsg;
    type Output = ();

    view! {
        adw::ApplicationWindow {
            set_title: Some(&t!("app_title")),
            set_default_size: (1300, 800),
            set_visible: !model.start_hidden,

            #[wrap(Some)]
            set_content = &model.toast_overlay.clone() -> adw::ToastOverlay {
                #[wrap(Some)]
                set_child = &adw::NavigationSplitView {
                    set_sidebar: Some(&sidebar_nav_page),
                    set_content: Some(&content_nav_page),
                    set_collapsed: false,
                },
            }
        }
    }

    fn update(&mut self, message: AppMsg, sender: ComponentSender<Self>) {
        match message {
            AppMsg::OpenPage(page) => self.open_page(page, &sender),
            AppMsg::OpenAllPages => self.open_all_pages(&sender),
            AppMsg::AuraPossible => self.open_page("aura", &sender),
            AppMsg::CloseWindow => {
                if !crate::services::background::window_has_to_stay() {
                    // Ends this process. Gestures and light go on in the background program.
                    relm4::main_application().quit();
                    return;
                }
                if self.tray.is_none() {
                    let service = ksni::TrayService::new(tray::AyuzTray {
                        app_sender: sender.input_sender().clone(),
                    });
                    self.tray = Some(service.handle());
                    service.spawn();
                }
                if let Some(window) = self.window.upgrade() {
                    window.set_visible(false);
                }
            }
            AppMsg::ShowWindow => {
                if let Some(window) = self.window.upgrade() {
                    window.set_visible(true);
                    window.present();
                }
            }
            AppMsg::QuitApp => {
                relm4::main_application().quit();
            }
            AppMsg::Error(text) => {
                tracing::warn!("{} {}", t!("error_prefix"), text);
                let toast = adw::Toast::new(&text);
                toast.set_timeout(5);
                self.toast_overlay.add_toast(toast);
            }
            AppMsg::SetLanguage(lang) => {
                crate::services::config::AppConfig::update(|c| {
                    c.language = lang.clone();
                });
                rust_i18n::set_locale(&lang);
                let toast = adw::Toast::new(&t!("lang_restart_toast"));
                toast.set_timeout(5);
                self.toast_overlay.add_toast(toast);
            }
            AppMsg::ToggleAutostart(state) => {
                crate::autostart::set_enabled(state);
            }
            AppMsg::ActivateProfile(id) => {
                // The background program reads the file and takes its part from there.
                crate::services::config::AppConfig::update_now(|c| c.active_profile_id = id.clone());
                let config = crate::services::config::AppConfig::load();
                self.distribute_profile(config.active_profile(), &sender);
                crate::services::background::start(true);
            }
            AppMsg::LegacyMigrationAccepted => {
                match crate::services::migration::perform_migration() {
                    Ok(()) => {
                        crate::services::config::AppConfig::invalidate_cache();
                    }
                    Err(e) => {
                        let toast = adw::Toast::new(&e);
                        toast.set_timeout(5);
                        self.toast_overlay.add_toast(toast);
                    }
                }
            }
            AppMsg::LegacyMigrationDeclined => {
                crate::services::config::AppConfig::update(|c| {
                    c.skip_legacy_migration = true;
                });
            }
            AppMsg::AmbientBacklightChanged => {
                if let Some(keyboard) = &self.pages.keyboard {
                    keyboard.backlight_idle.sender().emit(BacklightIdleMsg::AmbientChanged);
                }
            }
            AppMsg::TriggerManualMigration => {
                if !crate::services::migration::legacy_dir_exists() {
                    return;
                }
                let migration_sender = sender.input_sender().clone();
                let window_weak = self.window.clone();
                gtk4::glib::spawn_future_local(async move {
                    let dialog = adw::AlertDialog::builder()
                        .heading(t!("migration_dialog_heading").as_ref())
                        .body(t!("migration_dialog_body").as_ref())
                        .build();
                    dialog.add_response("no", &t!("migration_dialog_no"));
                    dialog.add_response("yes", &t!("migration_dialog_yes"));
                    dialog.set_default_response(Some("yes"));
                    dialog.set_close_response("no");
                    let response = dialog
                        .choose_future(window_weak.upgrade().as_ref())
                        .await;
                    if &*response == "yes" {
                        migration_sender.emit(AppMsg::LegacyMigrationAccepted);
                    } else {
                        migration_sender.emit(AppMsg::LegacyMigrationDeclined);
                    }
                });
            }
        }
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let home = HomeModel::builder()
            .launch(())
            .forward(sender.input_sender(), |msg| match msg {
                HomeOutput::Error(e) => AppMsg::Error(e),
                HomeOutput::ActivateProfile(id) => AppMsg::ActivateProfile(id),
            });
        let widget_map: WidgetMap = Rc::new(RefCell::new(HashMap::from([(
            "home_info",
            home.widget().clone().upcast::<gtk4::Widget>(),
        )])));

        // ViewStack for the content area

        let home_scroll = gtk4::ScrolledWindow::new();
        home_scroll.set_child(Some(home.widget()));
        home_scroll.set_vexpand(true);

        let content_stack = adw::ViewStack::new();
        content_stack.set_transition_duration(250);
        content_stack.set_enable_transitions(true);
        content_stack.add_named(&home_scroll, Some(HOME));
        let mut places = HashMap::new();
        for (_, _, page) in crate::search::NAV_ITEMS {
            if page != HOME {
                let place = adw::Bin::new();
                content_stack.add_named(&place, Some(page));
                places.insert(page, place);
            }
        }
        content_stack.set_visible_child_name(HOME);

        let content_header = adw::HeaderBar::new();
        let content_toolbar = adw::ToolbarView::new();
        content_toolbar.add_top_bar(&content_header);
        content_toolbar.set_content(Some(&content_stack));
        let content_nav_page = adw::NavigationPage::new(&content_toolbar, &t!("tab_display"));

        // Sidebar

        let sidebar_list = gtk4::ListBox::new();
        sidebar_list.add_css_class("navigation-sidebar");
        sidebar_list.set_selection_mode(gtk4::SelectionMode::Single);

        let sorted_nav = Rc::new(sorted_nav_items());

        // `before` is the previous visible row, and Home (0) is always visible.
        sidebar_list.set_header_func(|row, before| {
            if before.is_some_and(|before| before.index() == 0) {
                let sep = gtk4::Separator::new(gtk4::Orientation::Horizontal);
                sep.set_margin_top(4);
                sep.set_margin_bottom(4);
                sep.add_css_class("nav-separator");
                row.set_header(Some(&sep));
            } else {
                row.set_header(None::<&gtk4::Widget>);
            }
        });

        let mut rows = HashMap::new();
        for (icon_name, title_key, page_name) in sorted_nav.iter() {
            let row = gtk4::ListBoxRow::new();
            let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            hbox.set_margin_top(10);
            hbox.set_margin_bottom(10);
            hbox.set_margin_start(12);
            hbox.set_margin_end(12);
            let icon = gtk4::Image::from_icon_name(icon_name);
            icon.set_pixel_size(16);
            let label = gtk4::Label::new(Some(t!(*title_key).as_ref()));
            label.set_halign(gtk4::Align::Start);
            hbox.append(&icon);
            hbox.append(&label);
            row.set_child(Some(&hbox));
            row.set_visible(page_is_possible(page_name));
            sidebar_list.append(&row);
            rows.insert(*page_name, row);
        }

        let stack_c = content_stack.clone();
        let nav_page_c = content_nav_page.clone();
        let sorted_nav_c = sorted_nav.clone();
        let open = sender.input_sender().clone();
        sidebar_list.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                let idx = row.index() as usize;
                if let Some(&(_, title_key, page_name)) = sorted_nav_c.get(idx) {
                    open.emit(AppMsg::OpenPage(page_name));
                    stack_c.set_visible_child_name(page_name);
                    nav_page_c.set_title(&t!(title_key));
                }
            }
        });

        if let Some(first_row) = sidebar_list.row_at_index(0) {
            sidebar_list.select_row(Some(&first_row));
        }

        // Search

        let search_widgets = crate::search::setup(
            (*sorted_nav).clone(),
            &content_stack,
            &content_nav_page,
            &sidebar_list,
            widget_map.clone(),
            {
                let open = sender.input_sender().clone();
                move || open.emit(AppMsg::OpenAllPages)
            },
        );
        content_stack.add_named(&search_widgets.scroll, Some(SEARCH));

        let sidebar_header = adw::HeaderBar::new();
        sidebar_header.pack_end(&search_widgets.toggle);

        {
            let title_label = gtk4::Label::new(Some(&t!("app_title")));
            title_label.add_css_class("title");
            sidebar_header.set_title_widget(Some(&title_label));
        }

        let sidebar_toolbar = adw::ToolbarView::new();
        sidebar_toolbar.add_top_bar(&sidebar_header);
        sidebar_toolbar.add_top_bar(&search_widgets.bar);
        sidebar_toolbar.set_content(Some(&sidebar_list));

        // Bottom bar: GitHub + "Made by Guido" + version
        {
            let bottom_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            bottom_box.set_margin_top(6);
            bottom_box.set_margin_bottom(6);
            bottom_box.set_margin_start(10);
            bottom_box.set_margin_end(10);

            let github_btn = gtk4::Button::new();
            github_btn.add_css_class("flat");
            github_btn.set_tooltip_text(Some("GitHub"));
            let svg_bytes = include_bytes!("../assets/img/github.svg");
            let glib_bytes = gtk4::glib::Bytes::from_static(svg_bytes);
            if let Ok(texture) = gtk4::gdk::Texture::from_bytes(&glib_bytes) {
                let gh_icon = gtk4::Image::from_paintable(Some(&texture));
                gh_icon.set_pixel_size(16);
                github_btn.set_child(Some(&gh_icon));
            }
            github_btn.connect_clicked(|_| {
                let _ = Command::new("xdg-open")
                    .arg("https://github.com/Traciges")
                    .process_group(0)
                    .spawn();
            });

            let made_by_label = gtk4::Label::new(Some("Made by Guido"));
            made_by_label.add_css_class("dim-label");
            made_by_label.set_margin_start(6);
            made_by_label.set_valign(gtk4::Align::Center);

            let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            spacer.set_hexpand(true);

            let about_btn = gtk4::Button::with_label(concat!("v", env!("CARGO_PKG_VERSION")));
            about_btn.set_css_classes(&["flat", "dim-label"]);
            about_btn.set_tooltip_text(Some(&t!("about_title")));
            about_btn.connect_clicked(|btn| about_dialog().present(Some(btn)));

            bottom_box.append(&github_btn);
            bottom_box.append(&made_by_label);
            bottom_box.append(&spacer);
            bottom_box.append(&about_btn);

            sidebar_toolbar.add_bottom_bar(&bottom_box);
        }

        let sidebar_nav_page = adw::NavigationPage::new(&sidebar_toolbar, &t!("app_title"));

        let mut model = AppModel {
            start_hidden: init,
            window: root.downgrade(),
            toast_overlay: adw::ToastOverlay::new(),
            tray: None,
            _home: home,
            pages: Pages {
                places,
                rows,
                widgets: widget_map,
                display: None,
                keyboard: None,
                keyboard_light: None,
                fans: None,
                aura: None,
                animatrix: None,
                touchpad: None,
                audio: None,
                system: None,
            },
        };
        for page in pages_at_start() {
            model.open_page(page, &sender);
        }
        if init {
            // Started at login only for the older features: there has to be a way in.
            sender.input(AppMsg::CloseWindow);
        }
        {
            let sender = sender.input_sender().clone();
            tokio::spawn(async move {
                if crate::services::dbus::is_asusd_running().await {
                    sender.emit(AppMsg::AuraPossible);
                }
            });
        }
        crate::services::background::start(false);

        // Build widget tree

        let widgets = view_output!();

        let close = sender.input_sender().clone();
        root.connect_close_request(move |_| {
            close.emit(AppMsg::CloseWindow);
            gtk4::glib::Propagation::Stop
        });

        // Logout and Ctrl+C quit like the tray does, so that components can clean up.
        for signal in [libc::SIGINT, libc::SIGTERM] {
            gtk4::glib::unix_signal_add_local(signal, || {
                relm4::main_application().quit();
                gtk4::glib::ControlFlow::Break
            });
        }

        // Relm4 calls window.present() internally after init() completes, which
        // overrides set_visible: false and forces the window to show. We schedule
        // a hide in the same GTK frame via idle_add_local_once so the window is
        // invisible again before a single pixel is drawn to the screen.
        if init {
            let win = root.clone();
            gtk4::glib::idle_add_local_once(move || {
                win.set_visible(false);
            });
        }

        if crate::services::migration::should_prompt() {
            let migration_sender = sender.input_sender().clone();
            let window_weak = root.downgrade();
            gtk4::glib::spawn_future_local(async move {
                let dialog = adw::AlertDialog::builder()
                    .heading(t!("migration_dialog_heading").as_ref())
                    .body(t!("migration_dialog_body").as_ref())
                    .build();
                dialog.add_response("no", &t!("migration_dialog_no"));
                dialog.add_response("yes", &t!("migration_dialog_yes"));
                dialog.set_default_response(Some("yes"));
                dialog.set_close_response("no");
                let response = dialog
                    .choose_future(window_weak.upgrade().as_ref())
                    .await;
                if &*response == "yes" {
                    migration_sender.emit(AppMsg::LegacyMigrationAccepted);
                } else {
                    migration_sender.emit(AppMsg::LegacyMigrationDeclined);
                }
            });
        }

        ComponentParts { model, widgets }
    }
}

// ── PreferencesGroup builders ────────────────────────────────────────────────
//
// Each builder constructs one `adw::PreferencesGroup` together with the rows
// inside it and wires up the relevant signals. They are called from `init()`
// so that the top-level component code stays focused on page composition.

/// Shows `row` as long as `group` is visible.
fn show_with(row: &gtk4::ListBoxRow, group: &gtk4::Widget) {
    group.bind_property("visible", row, "visible").sync_create().build();
}

fn about_dialog() -> adw::AboutDialog {
    adw::AboutDialog::builder()
        .application_name(t!("app_title"))
        .application_icon(crate::APP_ID)
        .version(concat!(env!("CARGO_PKG_VERSION"), " · Vivobook build"))
        .developers(["Guido Philipp https://github.com/Traciges/Ayuz", "Coolbuster10 (Vivobook build)"])
        .website("https://github.com/Traciges/Ayuz")
        .license_type(gtk4::License::Gpl30)
        .build()
}

/// Hint group hosted on the keyboard page. Surfaces the ASUS hardware-key
/// shortcut help row plus two app-level toggles (fan-profile hotkey + OSD).
///
/// The hotkey needs the fan group of the system page: turning it on builds that page.
fn build_asus_key_hint_group(sender: &ComponentSender<AppModel>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title(&t!("asus_key_hint_group_title"));

    let hint_row = adw::ActionRow::new();
    hint_row.set_title(&t!("asus_key_hint_row_title"));
    hint_row.set_subtitle(&t!("asus_key_hint_row_subtitle"));
    group.add(&hint_row);

    let cfg = crate::services::config::AppConfig::load();

    let fan_hotkey_row = adw::SwitchRow::new();
    fan_hotkey_row.set_title(&t!("fan_hotkey_enable_title"));
    fan_hotkey_row.set_subtitle(&t!("fan_hotkey_enable_subtitle"));
    fan_hotkey_row.set_active(cfg.power_profile_hotkey);
    let sender = sender.input_sender().clone();
    fan_hotkey_row.connect_active_notify(move |row| {
        let active = row.is_active();
        crate::services::config::AppConfig::update(|c| c.power_profile_hotkey = active);
        sender.emit(AppMsg::OpenPage("system"));
    });
    group.add(&fan_hotkey_row);

    let fan_osd_row = adw::SwitchRow::new();
    fan_osd_row.set_title(&t!("fan_osd_enabled_title"));
    fan_osd_row.set_subtitle(&t!("fan_osd_enabled_subtitle"));
    fan_osd_row.set_active(cfg.fan_osd_enabled);
    fan_osd_row.connect_active_notify(|row| {
        let active = row.is_active();
        crate::services::config::AppConfig::update(|c| c.fan_osd_enabled = active);
    });
    group.add(&fan_osd_row);

    group
}

/// "App settings" group on the system page: language dropdown + autostart switch.
fn build_language_and_autostart_group(
    sender: &ComponentSender<AppModel>,
) -> adw::PreferencesGroup {
    const SUPPORTED_LANGS: &[(&str, &str)] = &[
        ("English", "en"),
        ("Deutsch", "de"),
        ("Português Brasileiro", "pt-br"),
    ];

    let group = adw::PreferencesGroup::new();
    group.set_title(&t!("app_settings_title"));

    let lang_row = adw::ActionRow::new();
    lang_row.set_title(&t!("language_title"));

    let display_names: Vec<&str> = SUPPORTED_LANGS.iter().map(|(name, _)| *name).collect();
    let lang_dropdown = gtk4::DropDown::from_strings(&display_names);
    lang_dropdown.set_valign(gtk4::Align::Center);

    let current_lang = crate::services::config::AppConfig::load().language;
    if let Some(idx) = SUPPORTED_LANGS
        .iter()
        .position(|(_, code)| *code == current_lang)
    {
        lang_dropdown.set_selected(idx as u32);
    }

    let sender_lang = sender.clone();
    lang_dropdown.connect_selected_notify(move |dd| {
        let idx = dd.selected() as usize;
        if let Some(&(_, code)) = SUPPORTED_LANGS.get(idx) {
            sender_lang.input(AppMsg::SetLanguage(code.to_string()));
        }
    });

    lang_row.add_suffix(&lang_dropdown);
    lang_row.set_activatable_widget(Some(&lang_dropdown));
    group.add(&lang_row);

    let autostart_row = adw::SwitchRow::new();
    autostart_row.set_title(&t!("autostart_title"));
    autostart_row.set_subtitle(&t!("autostart_subtitle"));
    autostart_row.set_active(crate::autostart::is_enabled());
    let sender_at = sender.clone();
    autostart_row.connect_active_notify(move |row| {
        sender_at.input(AppMsg::ToggleAutostart(row.is_active()));
    });
    group.add(&autostart_row);

    group
}

/// One-shot migration helper shown on the system page when an
/// `ayuz-old` config directory exists from a pre-1.0 install.
fn build_legacy_migration_group(sender: &ComponentSender<AppModel>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title(&t!("legacy_migration_group_title"));
    group.set_description(Some(&t!("legacy_migration_group_desc")));

    let row = adw::ActionRow::new();
    row.set_title(&t!("legacy_migration_row_title"));
    row.set_subtitle(&t!("legacy_migration_row_subtitle_available"));

    let btn = gtk4::Button::with_label(&t!("legacy_migration_button"));
    btn.add_css_class("suggested-action");
    btn.set_valign(gtk4::Align::Center);

    let sender_clone = sender.clone();
    btn.connect_clicked(move |_| {
        sender_clone.input(AppMsg::TriggerManualMigration);
    });

    row.add_suffix(&btn);
    group.add(&row);
    group
}
