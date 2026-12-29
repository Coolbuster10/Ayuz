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

use gtk::gdk;
use gtk::glib;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::prelude::*;
use rust_i18n::t;

use crate::services::background;
use crate::services::commands::{is_gnome_desktop, is_kde_desktop, which_exists_blocking};
use crate::services::config::{AppConfig, GestureSettings};
use crate::services::gnome_extension::{self, State};

/// Settings of the edge gestures. The background program carries them out.
pub struct GesturesModel {
    active: bool,
    settings: GestureSettings,
    brightness_possible: bool,
    /// GNOME without our extension: no smooth steps and nothing to see while seeking.
    extension_missing: bool,
}

#[derive(Debug)]
pub enum GesturesMsg {
    Toggle(bool),
    Volume(bool),
    Brightness(bool),
    Seek(bool),
    PlayPause(bool),
    Sensitivity(u32),
    Swap(bool),
    LoadProfile(bool, GestureSettings),
}

const GESTURE_IMG: &[u8] = include_bytes!("../../../assets/img/gesture.png");

#[relm4::component(pub)]
impl Component for GesturesModel {
    type Init = ();
    type Input = GesturesMsg;
    type Output = String;
    /// Whether the extension is missing.
    type CommandOutput = bool;

    view! {
        adw::PreferencesGroup {
            set_title: &t!("gestures_group_title"),
            set_description: Some(&t!("gestures_group_desc")),

            #[template]
            add = &crate::components::widgets::DaemonWarningLabel {
                set_visible: !model.brightness_possible,
                set_label: &t!("gestures_deps_missing_warning"),
            },

            add = &gtk::Label {
                #[watch]
                set_visible: model.extension_missing,
                set_label: &t!("gestures_extension_hint"),
                add_css_class: "dim-label",
                set_wrap: true,
                set_xalign: 0.0,
                set_margin_bottom: 12,
            },

            add = &gtk::Box {
                set_orientation: gtk::Orientation::Horizontal,
                set_spacing: 24,

                #[name = "gesture_image"]
                append = &gtk::Picture {
                    set_width_request: 300,
                    set_valign: gtk::Align::Start,
                },

                append = &gtk::ListBox {
                    set_hexpand: true,
                    set_valign: gtk::Align::Start,
                    set_selection_mode: gtk::SelectionMode::None,
                    add_css_class: "boxed-list",

                    append = &adw::SwitchRow {
                        set_title: &t!("gestures_toggle_title"),
                        #[watch]
                        set_active: model.active,
                        connect_active_notify[sender] => move |s| {
                            sender.input(GesturesMsg::Toggle(s.is_active()));
                        },
                    },

                    append = &adw::SwitchRow {
                        set_title: &t!("gestures_volume_title"),
                        set_subtitle: &t!("gestures_volume_subtitle"),
                        #[watch]
                        set_sensitive: model.active,
                        #[watch]
                        set_active: model.settings.volume,
                        connect_active_notify[sender] => move |s| {
                            sender.input(GesturesMsg::Volume(s.is_active()));
                        },
                    },

                    append = &adw::SwitchRow {
                        set_title: &t!("gestures_brightness_title"),
                        set_subtitle: &t!("gestures_brightness_subtitle"),
                        set_visible: model.brightness_possible,
                        #[watch]
                        set_sensitive: model.active,
                        #[watch]
                        set_active: model.settings.brightness,
                        connect_active_notify[sender] => move |s| {
                            sender.input(GesturesMsg::Brightness(s.is_active()));
                        },
                    },

                    append = &adw::SwitchRow {
                        set_title: &t!("gestures_seek_title"),
                        set_subtitle: &t!("gestures_seek_subtitle"),
                        #[watch]
                        set_sensitive: model.active,
                        #[watch]
                        set_active: model.settings.seek,
                        connect_active_notify[sender] => move |s| {
                            sender.input(GesturesMsg::Seek(s.is_active()));
                        },
                    },

                    append = &adw::SwitchRow {
                        set_title: &t!("gestures_tap_title"),
                        set_subtitle: &t!("gestures_tap_subtitle"),
                        #[watch]
                        set_sensitive: model.active,
                        #[watch]
                        set_active: model.settings.play_pause,
                        connect_active_notify[sender] => move |s| {
                            sender.input(GesturesMsg::PlayPause(s.is_active()));
                        },
                    },

                    append = &adw::ActionRow {
                        set_title: &t!("gestures_sensitivity_title"),
                        #[watch]
                        set_sensitive: model.active,

                        add_suffix = &gtk::Scale {
                            set_orientation: gtk::Orientation::Horizontal,
                            set_range: (50.0, 200.0),
                            set_increments: (10.0, 50.0),
                            set_round_digits: 0,
                            set_width_request: 160,
                            #[watch]
                            set_value: model.settings.sensitivity.into(),
                            connect_value_changed[sender] => move |scale| {
                                let percent = scale.value().round() as u32;
                                sender.input(GesturesMsg::Sensitivity(percent));
                            },
                        },

                        add_suffix = &gtk::Label {
                            #[watch]
                            set_label: &format!("{} %", model.settings.sensitivity),
                            set_width_chars: 5,
                            set_xalign: 1.0,
                        },
                    },

                    append = &adw::SwitchRow {
                        set_title: &t!("gestures_swap_title"),
                        set_subtitle: &t!("gestures_swap_subtitle"),
                        #[watch]
                        set_sensitive: model.active,
                        #[watch]
                        set_active: model.settings.swap,
                        connect_active_notify[sender] => move |s| {
                            sender.input(GesturesMsg::Swap(s.is_active()));
                        },
                    },
                },
            },
        }
    }

    fn init(
        _init: Self::Init,
        _root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let config = AppConfig::load();
        let profile = config.active_profile();
        let model = GesturesModel {
            active: profile.input_gestures_active,
            settings: profile.gestures,
            brightness_possible: is_gnome_desktop()
                || is_kde_desktop()
                || which_exists_blocking("brightnessctl"),
            extension_missing: false,
        };
        let widgets = view_output!();

        if is_gnome_desktop() {
            sender.oneshot_command(async {
                !matches!(gnome_extension::state().await, Ok(State::Ready))
            });
        }

        let bytes = glib::Bytes::from_static(GESTURE_IMG);
        if let Ok(texture) = gdk::Texture::from_bytes(&bytes) {
            widgets.gesture_image.set_paintable(Some(&texture));
        }

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: GesturesMsg, _sender: ComponentSender<Self>, _root: &Self::Root) {
        let before = (self.active, self.settings);
        match msg {
            GesturesMsg::Toggle(active) => self.active = active,
            GesturesMsg::Volume(on) => self.settings.volume = on,
            GesturesMsg::Brightness(on) => self.settings.brightness = on,
            GesturesMsg::Seek(on) => self.settings.seek = on,
            GesturesMsg::PlayPause(on) => self.settings.play_pause = on,
            GesturesMsg::Sensitivity(percent) => self.settings.sensitivity = percent,
            GesturesMsg::Swap(on) => self.settings.swap = on,
            GesturesMsg::LoadProfile(active, settings) => {
                (self.active, self.settings) = (active, settings);
                return;
            }
        }
        let now = (self.active, self.settings);
        // Setting a widget to the value of the model also gets here.
        if now != before {
            AppConfig::update_now(|c| {
                let profile = c.active_profile_mut();
                (profile.input_gestures_active, profile.gestures) = now;
            });
            background::start(false);
        }
    }

    fn update_cmd(&mut self, missing: bool, _sender: ComponentSender<Self>, _root: &Self::Root) {
        self.extension_missing = missing;
    }
}
