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

use gtk4 as gtk;
use gtk4::{gdk, glib};
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::prelude::*;
use rust_i18n::t;

use crate::services::background;
use crate::services::config::{AppConfig, KeyboardLight, LightMode};
use crate::services::lamp_array;
use crate::sys_paths::SYS_KBD_BACKLIGHT;

/// Shown until the user picks something; nothing is sent before that.
const FIRST_LIGHT: KeyboardLight = KeyboardLight {
    mode: LightMode::Static,
    color: [255, 255, 255],
    brightness: 100,
};

/// Color and effects of a HID LampArray keyboard. Hidden when there is none.
///
/// This page only saves the choice. The background program sends it to the keyboard.
pub struct KeyboardLightModel {
    light: KeyboardLight,
    /// The user has picked a light, now or in an earlier session.
    chosen: bool,
    zones: Option<u16>,
    permission_missing: bool,
    failed: bool,
    /// The keyboard light key has switched the backlight off, so no color can be seen.
    backlight_off: bool,
    restore: bool,
}

#[derive(Debug)]
pub enum KeyboardLightMsg {
    SetMode(LightMode),
    SetColor([u8; 3]),
    SetBrightness(u8),
    /// Apply the light of an Ayuz profile without saving.
    LoadProfile(Option<KeyboardLight>),
    SetRestore(bool),
    /// Look at the keyboard, and at the level that its light key has set.
    Look,
}

impl KeyboardLightModel {
    fn mode_is(&self, mode: LightMode) -> bool {
        self.chosen && self.light.mode == mode
    }

    fn pick(&mut self, light: KeyboardLight) {
        // Setting a widget to the value of the model also gets here.
        if self.chosen && light == self.light && !self.permission_missing {
            return;
        }
        self.light = light;
        self.chosen = true;
        self.show();
    }

    fn show(&self) {
        let light = self.light;
        AppConfig::update_now(|c| c.active_profile_mut().keyboard_light = Some(light));
        background::start(true);
    }

    fn rgba(&self) -> gdk::RGBA {
        let [r, g, b] = self.light.color.map(|c| f32::from(c) / 255.0);
        gdk::RGBA::new(r, g, b, 1.0)
    }
}

fn to_bytes(color: gdk::RGBA) -> [u8; 3] {
    [color.red(), color.green(), color.blue()].map(|c| (c * 255.0).round() as u8)
}

/// What the user has to run once, on one line for a copy and paste.
fn permission_command() -> String {
    format!(
        "echo '{}' | sudo tee {} && sudo udevadm control --reload && sudo udevadm trigger -s hidraw",
        lamp_array::UDEV_RULE,
        lamp_array::UDEV_RULE_FILE,
    )
}

#[relm4::component(pub)]
impl SimpleComponent for KeyboardLightModel {
    type Init = ();
    type Input = KeyboardLightMsg;
    type Output = String;

    view! {
        adw::PreferencesGroup {
            set_title: &t!("kbd_light_group_title"),
            set_description: Some(&t!("kbd_light_group_desc")),
            set_visible: present,
            connect_map => KeyboardLightMsg::Look,

            add = &adw::ActionRow {
                #[watch]
                set_visible: model.permission_missing,
                set_title: &t!("kbd_light_permission_title"),
                set_subtitle: &glib::markup_escape_text(&permission_command()),
                set_subtitle_selectable: true,
                add_css_class: "property",
            },

            add = &adw::ActionRow {
                #[watch]
                set_visible: model.backlight_off,
                set_title: &t!("kbd_light_backlight_off_title"),
                set_subtitle: &t!("kbd_light_backlight_off_subtitle"),
            },

            add = &adw::ActionRow {
                set_title: &t!("kbd_light_mode_title"),
                #[watch]
                set_subtitle: &match model.zones {
                    Some(1) => t!("kbd_light_one_zone").to_string(),
                    Some(zones) => t!("kbd_light_zones", count = zones).to_string(),
                    None => String::new(),
                },

                add_suffix = &gtk::Box {
                    set_valign: gtk::Align::Center,
                    add_css_class: "linked",

                    append = &gtk::ToggleButton {
                        set_label: &t!("kbd_light_mode_off"),
                        #[watch]
                        set_active: model.mode_is(LightMode::Off),
                        connect_clicked => KeyboardLightMsg::SetMode(LightMode::Off),
                    },
                    append = &gtk::ToggleButton {
                        set_label: &t!("kbd_light_mode_static"),
                        #[watch]
                        set_active: model.mode_is(LightMode::Static),
                        connect_clicked => KeyboardLightMsg::SetMode(LightMode::Static),
                    },
                    append = &gtk::ToggleButton {
                        set_label: &t!("kbd_light_mode_breathing"),
                        #[watch]
                        set_active: model.mode_is(LightMode::Breathing),
                        connect_clicked => KeyboardLightMsg::SetMode(LightMode::Breathing),
                    },
                    append = &gtk::ToggleButton {
                        set_label: &t!("kbd_light_mode_rainbow"),
                        #[watch]
                        set_active: model.mode_is(LightMode::Rainbow),
                        connect_clicked => KeyboardLightMsg::SetMode(LightMode::Rainbow),
                    },
                },
            },

            add = &adw::ActionRow {
                set_title: &t!("kbd_light_color_title"),
                #[watch]
                set_sensitive: matches!(model.light.mode, LightMode::Static | LightMode::Breathing),

                #[name = "color_button"]
                add_suffix = &gtk::ColorDialogButton {
                    set_valign: gtk::Align::Center,
                    set_dialog: &gtk::ColorDialog::builder().with_alpha(false).build(),
                    #[watch]
                    set_rgba: &model.rgba(),
                    connect_rgba_notify[sender] => move |button| {
                        sender.input(KeyboardLightMsg::SetColor(to_bytes(button.rgba())));
                    },
                },
            },

            add = &adw::ActionRow {
                set_title: &t!("kbd_light_brightness_title"),
                #[watch]
                set_sensitive: model.light.mode != LightMode::Off,

                add_suffix = &gtk::Scale {
                    set_orientation: gtk::Orientation::Horizontal,
                    set_range: (1.0, 100.0),
                    set_increments: (1.0, 10.0),
                    set_round_digits: 0,
                    set_width_request: 200,
                    #[watch]
                    set_value: model.light.brightness.into(),
                    connect_value_changed[sender] => move |scale| {
                        sender.input(KeyboardLightMsg::SetBrightness(scale.value().round() as u8));
                    },
                },

                add_suffix = &gtk::Label {
                    #[watch]
                    set_label: &format!("{} %", model.light.brightness),
                    set_width_chars: 5,
                    set_xalign: 1.0,
                },
            },

            add = &adw::SwitchRow {
                set_title: &t!("kbd_light_restore_title"),
                set_subtitle: &t!("kbd_light_restore_subtitle"),
                #[watch]
                set_active: model.restore,
                connect_active_notify[sender] => move |row| {
                    sender.input(KeyboardLightMsg::SetRestore(row.is_active()));
                },
            },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let present = lamp_array::is_present();
        let config = AppConfig::load();
        let profile = config.active_profile();
        let saved = profile.keyboard_light;
        let model = KeyboardLightModel {
            light: saved.unwrap_or(FIRST_LIGHT),
            chosen: saved.is_some(),
            zones: None,
            permission_missing: false,
            failed: false,
            backlight_off: false,
            restore: profile.keyboard_light_restore,
        };
        let widgets = view_output!();

        if present {
            let group = root.downgrade();
            let input = sender.input_sender().clone();
            glib::timeout_add_seconds_local(2, move || {
                let Some(group) = group.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if group.is_mapped() {
                    input.emit(KeyboardLightMsg::Look);
                }
                glib::ControlFlow::Continue
            });
        }

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: KeyboardLightMsg, sender: ComponentSender<Self>) {
        match msg {
            KeyboardLightMsg::SetMode(mode) => self.pick(KeyboardLight { mode, ..self.light }),
            KeyboardLightMsg::SetColor(color) if color != self.light.color => {
                self.pick(KeyboardLight {
                    color,
                    ..self.light
                });
            }
            KeyboardLightMsg::SetBrightness(brightness) if brightness != self.light.brightness => {
                self.pick(KeyboardLight {
                    brightness,
                    ..self.light
                });
            }
            KeyboardLightMsg::SetColor(_) | KeyboardLightMsg::SetBrightness(_) => {}
            KeyboardLightMsg::LoadProfile(light) => {
                if let Some(light) = light {
                    self.light = light;
                    self.chosen = true;
                }
                self.restore = AppConfig::load().active_profile().keyboard_light_restore;
            }
            KeyboardLightMsg::SetRestore(restore) => {
                if restore != self.restore {
                    self.restore = restore;
                    AppConfig::update_now(|c| {
                        c.active_profile_mut().keyboard_light_restore = restore;
                    });
                    background::start(false);
                }
            }
            KeyboardLightMsg::Look => {
                if self.zones.is_none() {
                    match lamp_array::zones() {
                        Ok(zones) => {
                            self.zones = Some(zones);
                            // The user has just given the permission.
                            if std::mem::take(&mut self.permission_missing) && self.chosen {
                                self.show();
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                            self.permission_missing = true;
                        }
                        // Said once: the page looks again every two seconds.
                        Err(e) if !self.failed => {
                            self.failed = true;
                            let error = t!("error_kbd_light", error = e.to_string());
                            let _ = sender.output(error.to_string());
                        }
                        Err(_) => {}
                    }
                }
                self.backlight_off = std::fs::read_to_string(SYS_KBD_BACKLIGHT)
                    .is_ok_and(|level| level.trim() == "0");
            }
        }
    }
}
