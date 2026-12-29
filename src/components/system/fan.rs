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

use gtk4 as gtk;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::prelude::*;
use rust_i18n::t;
use std::cell::Cell;
use std::rc::Rc;

use crate::components::system::fan_osd;
use crate::services::config::AppConfig;
use crate::services::dbus;
use crate::services::dbus::FanProfile;

/// Cycles Balanced → Performance → Quiet → Balanced. `LowPower` is treated as
/// `Quiet` for cycling purposes (TUF laptops); the daemon falls back internally.
fn next_profile(current: FanProfile) -> FanProfile {
    match current {
        FanProfile::Balanced => FanProfile::Performance,
        FanProfile::Performance => FanProfile::Quiet,
        FanProfile::Quiet | FanProfile::LowPower => FanProfile::Balanced,
    }
}

/// Returns `true` when two fan profiles represent the same UI option
/// (`Quiet` and `LowPower` share the Quiet radio button on TUF laptops).
fn profiles_equivalent(a: FanProfile, b: FanProfile) -> bool {
    matches!(
        (a, b),
        (FanProfile::Balanced, FanProfile::Balanced)
            | (FanProfile::Performance, FanProfile::Performance)
            | (
                FanProfile::Quiet | FanProfile::LowPower,
                FanProfile::Quiet | FanProfile::LowPower
            )
    )
}

/// Power profile settings. The profile changes only when the user clicks a row or,
/// if they turned it on, presses FN+F. Starting Ayuz or activating one of its
/// profiles never changes it.
pub struct FanModel {
    /// The active power profile, whoever set it. `None` hides the group: neither
    /// asusd nor power-profiles-daemon has answered.
    current_profile: Option<FanProfile>,
    /// Set while [`Self::show`] moves the radio button, so that it is not taken for a click.
    showing: Rc<Cell<bool>>,
    check_performance: gtk::CheckButton,
    check_balanced: gtk::CheckButton,
    check_quiet: gtk::CheckButton,
}

/// Input messages for the fan profile component.
#[derive(Debug)]
pub enum FanMsg {
    /// The user clicked this profile.
    ChangeProfile(FanProfile),
    /// The group came into view: something else may have changed the profile.
    Refresh,
    /// Cycle to the next profile (triggered by the FN+F global hotkey).
    CycleFromHotkey,
}

/// Async command results for the fan profile component.
#[derive(Debug)]
pub enum FanCommandOutput {
    /// The profile that is active now — sync state without showing the OSD.
    ProfileRead(FanProfile),
    /// Confirmation that the profile was successfully applied.
    ProfileSet(FanProfile),
    /// Setting the profile failed; carries the previous profile for rollback.
    SetError {
        previous: Option<FanProfile>,
        error: String,
    },
}

#[relm4::component(pub)]
impl Component for FanModel {
    type Init = ();
    type Input = FanMsg;
    type Output = String;
    type CommandOutput = FanCommandOutput;

    view! {
        adw::PreferencesGroup {
            set_title: &t!("fan_group_title"),
            set_description: Some(&t!("fan_group_desc")),
            #[watch]
            set_visible: model.current_profile.is_some(),
            connect_map => FanMsg::Refresh,

            add = &adw::ActionRow {
                set_title: &t!("fan_performance_title"),
                set_subtitle: &t!("fan_performance_subtitle"),
                add_prefix = &model.check_performance.clone(),
                set_activatable_widget: Some(&model.check_performance),
            },

            add = &adw::ActionRow {
                set_title: &t!("fan_balanced_title"),
                set_subtitle: &t!("fan_balanced_subtitle"),
                add_prefix = &model.check_balanced.clone(),
                set_activatable_widget: Some(&model.check_balanced),
            },

            add = &adw::ActionRow {
                set_title: &t!("fan_quiet_title"),
                set_subtitle: &t!("fan_quiet_subtitle"),
                add_prefix = &model.check_quiet.clone(),
                set_activatable_widget: Some(&model.check_quiet),
            },
        }
    }

    fn init(
        _init: Self::Init,
        _root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let check_performance = gtk::CheckButton::new();
        let check_balanced = gtk::CheckButton::new();
        let check_quiet = gtk::CheckButton::new();

        check_balanced.set_group(Some(&check_performance));
        check_quiet.set_group(Some(&check_performance));

        let showing = Rc::new(Cell::new(false));
        for (btn, profile) in [
            (&check_performance, FanProfile::Performance),
            (&check_balanced, FanProfile::Balanced),
            (&check_quiet, FanProfile::Quiet),
        ] {
            let sender = sender.clone();
            let showing = showing.clone();
            btn.connect_toggled(move |b| {
                if b.is_active() && !showing.get() {
                    sender.input(FanMsg::ChangeProfile(profile));
                }
            });
        }

        let model = FanModel {
            current_profile: None,
            showing,
            check_performance,
            check_balanced,
            check_quiet,
        };

        let widgets = view_output!();

        sender.input(FanMsg::Refresh);

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: FanMsg, sender: ComponentSender<Self>, _root: &Self::Root) {
        let target = match msg {
            FanMsg::Refresh => {
                sender.command(|out, shutdown| {
                    shutdown
                        .register(async move {
                            if let Ok(profile) = dbus::get_fan_profile().await {
                                out.emit(FanCommandOutput::ProfileRead(profile));
                            }
                        })
                        .drop_on_shutdown()
                });
                return;
            }
            FanMsg::ChangeProfile(profile) => profile,
            FanMsg::CycleFromHotkey => match self.current_profile {
                Some(current) => next_profile(current),
                None => return,
            },
        };
        let previous = self.current_profile;
        if previous.is_none_or(|current| profiles_equivalent(target, current)) {
            return;
        }
        self.show(target);

        sender.command(move |out, shutdown| {
            shutdown
                .register(async move {
                    match dbus::set_fan_profile(target).await {
                        Ok(p) => out.emit(FanCommandOutput::ProfileSet(p)),
                        Err(error) => out.emit(FanCommandOutput::SetError { previous, error }),
                    }
                })
                .drop_on_shutdown()
        });
    }

    fn update_cmd(
        &mut self,
        msg: FanCommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            FanCommandOutput::ProfileRead(profile) => self.show(profile),
            FanCommandOutput::ProfileSet(profile) => {
                let name = match profile {
                    FanProfile::Balanced => "Balanced",
                    FanProfile::Performance => "Performance",
                    FanProfile::Quiet => "Quiet",
                    FanProfile::LowPower => "LowPower",
                };
                tracing::info!("{}", t!("fan_profile_set", profile = name));
                self.show(profile);
                fan_osd::show(profile, AppConfig::load().fan_osd_enabled);
            }
            FanCommandOutput::SetError { previous, error } => {
                if let Some(previous) = previous {
                    self.show(previous);
                }
                let _ = sender.output(error);
            }
        }
    }
}

impl FanModel {
    fn show(&mut self, profile: FanProfile) {
        self.current_profile = Some(profile);
        self.showing.set(true);
        match profile {
            FanProfile::Performance => &self.check_performance,
            FanProfile::Balanced => &self.check_balanced,
            FanProfile::Quiet | FanProfile::LowPower => &self.check_quiet,
        }
        .set_active(true);
        self.showing.set(false);
    }
}
