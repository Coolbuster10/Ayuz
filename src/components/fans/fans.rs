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
use gtk4::glib;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::prelude::*;
use rust_i18n::t;

use super::curve_editor::{CurveEditor, Limit};
use crate::services::fan_service::{self, CurvePoint, FanStatus, OwnCurve};

/// The service itself looks at the temperatures this often.
const REFRESH_SECONDS: u32 = 2;

/// The curves of the service with 6 points instead of 7. Between the points
/// they are never slower than the original.
const NORMAL: [(i32, i32); 6] = [(48, 22), (50, 25), (60, 32), (68, 45), (80, 80), (85, 100)];
const QUIET: [(i32, i32); 6] = [(58, 22), (60, 25), (70, 32), (78, 45), (84, 65), (90, 100)];

/// Live view and controls of `fan-curve.service`. Hidden when it is not installed.
pub struct FansModel {
    /// The last answer, or why there is none.
    status: Result<FanStatus, String>,
    /// A question about the status is under way.
    waiting: bool,
    /// The curve that the service has. `None`: this version cannot save one.
    saved_curve: Option<OwnCurve>,
    /// The curve in the editor differs from the saved one.
    curve_changed: bool,
    /// Why the last point stopped.
    limit: Option<Limit>,
    editor: CurveEditor,
}

#[derive(Debug)]
pub enum FansMsg {
    /// The page came into view.
    Shown,
    Refresh,
    /// The user picked a mode of the service.
    Use(&'static str),
    CurveMoved(Option<Limit>),
    /// A number was typed for the selected point.
    SetCelsius(i32),
    SetPercent(i32),
    RemovePoint,
    AddPoint,
    StartFrom(&'static [(i32, i32); 6]),
    ApplyCurve,
    ResetCurve,
}

#[derive(Debug)]
pub enum FansCommandOutput {
    Status(Result<FanStatus, String>),
    /// The answer to something the user clicked.
    Changed(Result<FanStatus, String>),
    Curve(Result<Option<OwnCurve>, String>),
    CurveSaved(Vec<CurvePoint>, Result<FanStatus, String>),
}

impl FansModel {
    fn mode_is(&self, mode: &str) -> bool {
        self.status.as_ref().is_ok_and(|s| s.mode == mode)
    }

    fn problem(&self) -> String {
        match &self.status {
            Err(error) => error.clone(),
            Ok(status) => status.fault.clone().unwrap_or_default(),
        }
    }

    fn temperatures(&self) -> String {
        match self.status.as_ref().ok().and_then(|s| s.temperatures) {
            Some((cpu, gpu)) => t!("fans_temperatures_value", cpu = cpu, gpu = gpu).to_string(),
            None => "–".to_string(),
        }
    }

    fn speeds(&self) -> String {
        match self.status.as_ref().ok().and_then(|s| s.fans.as_ref()) {
            Some(fans) => {
                let rpm: Vec<_> = fans.rpm.iter().map(u32::to_string).collect();
                t!("fans_speeds_value", rpm = rpm.join(" / ")).to_string()
            }
            None => "–".to_string(),
        }
    }

    fn controller(&self) -> String {
        match self.status.as_ref().ok().and_then(|s| s.fans.as_ref()) {
            Some(fans) if fans.controlled_by_service => {
                t!("fans_controlled_by_service", percent = fans.duty_percent).to_string()
            }
            Some(_) => t!("fans_controlled_by_asus").to_string(),
            None => String::new(),
        }
    }

    fn point(&self) -> CurvePoint {
        let selected = self.editor.selected();
        selected.map_or(CurvePoint { celsius: 0, percent: 0 }, |(_, point)| point)
    }

    fn moved(&mut self, limit: Option<Limit>) {
        self.limit = limit;
        self.curve_changed =
            self.saved_curve.as_ref().map(|c| &c.points) != Some(&self.editor.points());
    }

    fn set_status(&mut self, status: Result<FanStatus, String>) {
        let live = status.as_ref().ok().and_then(|s| {
            let (cpu, gpu) = s.temperatures?;
            Some(CurvePoint {
                celsius: cpu.max(gpu),
                percent: i32::try_from(s.fans.as_ref()?.duty_percent).ok()?,
            })
        });
        self.editor.set_live(live);
        self.status = status;
    }
}

#[relm4::component(pub)]
impl Component for FansModel {
    type Init = ();
    type Input = FansMsg;
    type Output = String;
    type CommandOutput = FansCommandOutput;

    view! {
        adw::PreferencesGroup {
            set_title: &t!("fans_group_title"),
            set_description: Some(&t!("fans_group_desc")),
            set_visible: installed,
            connect_map => FansMsg::Shown,

            add = &adw::ActionRow {
                #[watch]
                set_visible: !model.problem().is_empty(),
                #[watch]
                set_title: &glib::markup_escape_text(&model.problem()),
                set_title_lines: 0,
                add_css_class: "error",
            },

            add = &adw::ActionRow {
                set_title: &t!("fans_temperatures_title"),
                add_suffix = &gtk::Label {
                    #[watch]
                    set_label: &model.temperatures(),
                    add_css_class: "numeric",
                },
            },

            add = &adw::ActionRow {
                set_title: &t!("fans_speeds_title"),
                #[watch]
                set_subtitle: &model.controller(),
                add_suffix = &gtk::Label {
                    #[watch]
                    set_label: &model.speeds(),
                    add_css_class: "numeric",
                },
            },

            add = &adw::ActionRow {
                set_title: &t!("fans_mode_title"),
                #[watch]
                set_sensitive: model.status.is_ok(),

                add_suffix = &gtk::Box {
                    set_valign: gtk::Align::Center,
                    add_css_class: "linked",

                    append = &gtk::ToggleButton {
                        set_label: &t!("fans_mode_normal"),
                        #[watch]
                        set_active: model.mode_is("normal"),
                        connect_clicked => FansMsg::Use("normal"),
                    },
                    append = &gtk::ToggleButton {
                        set_label: &t!("fans_mode_quiet"),
                        #[watch]
                        set_active: model.mode_is("quiet"),
                        connect_clicked => FansMsg::Use("quiet"),
                    },
                    append = &gtk::ToggleButton {
                        set_label: &t!("fans_mode_max"),
                        #[watch]
                        set_active: model.mode_is("max"),
                        connect_clicked => FansMsg::Use("max"),
                    },
                    append = &gtk::ToggleButton {
                        set_label: "ASUS",
                        #[watch]
                        set_active: model.mode_is("asus"),
                        connect_clicked => FansMsg::Use("asus"),
                    },
                    append = &gtk::ToggleButton {
                        set_label: &t!("fans_mode_custom"),
                        #[watch]
                        set_visible: model.saved_curve.is_some(),
                        #[watch]
                        set_active: model.mode_is("custom"),
                        connect_clicked => FansMsg::Use("custom"),
                    },
                },
            },

            add = &adw::ActionRow {
                #[watch]
                set_visible: model.saved_curve.is_none() && model.status.is_ok(),
                set_title: &t!("fans_curve_title"),
                set_subtitle: &t!("fans_curve_needs_update"),
            },

            add = &gtk::Box {
                set_orientation: gtk::Orientation::Vertical,
                set_spacing: 12,
                set_margin_top: 24,
                #[watch]
                set_visible: model.saved_curve.is_some(),
                #[watch]
                set_sensitive: model.status.is_ok(),

                append = &gtk::Label {
                    set_label: &t!("fans_curve_title"),
                    add_css_class: "heading",
                    set_xalign: 0.0,
                },

                append = &gtk::Label {
                    set_label: &t!("fans_curve_desc"),
                    add_css_class: "dim-label",
                    set_wrap: true,
                    set_xalign: 0.0,
                },

                append = &model.editor.area.clone(),

                append = &gtk::Label {
                    // Always there, so that nothing moves while a point is dragged.
                    #[watch]
                    set_label: &model.limit.map(Limit::text).unwrap_or_default(),
                    add_css_class: "warning",
                    set_wrap: true,
                    set_xalign: 0.0,
                },

                append = &gtk::Box {
                    set_spacing: 6,

                    append = &gtk::Label {
                        #[watch]
                        set_label: &t!(
                            "fans_curve_point",
                            number = model.editor.selected().map_or(0, |(number, _)| number)
                        ),
                        set_width_chars: 8,
                        set_xalign: 0.0,
                    },
                    append = &gtk::SpinButton::with_range(0.0, 120.0, 1.0) {
                        #[watch]
                        #[block_signal(celsius_handler)]
                        set_value: model.point().celsius.into(),
                        connect_value_changed[sender] => move |spin| {
                            sender.input(FansMsg::SetCelsius(spin.value_as_int()));
                        } @celsius_handler,
                    },
                    append = &gtk::Label { set_label: "°C" },
                    append = &gtk::SpinButton::with_range(0.0, 100.0, 1.0) {
                        set_margin_start: 12,
                        #[watch]
                        #[block_signal(percent_handler)]
                        set_value: model.point().percent.into(),
                        connect_value_changed[sender] => move |spin| {
                            sender.input(FansMsg::SetPercent(spin.value_as_int()));
                        } @percent_handler,
                    },
                    append = &gtk::Label { set_label: "%" },
                    append = &gtk::Button {
                        set_hexpand: true,
                        set_halign: gtk::Align::End,
                        set_label: &t!("fans_curve_remove"),
                        #[watch]
                        set_visible: !model.editor.can_add(),
                        #[watch]
                        set_sensitive: model.editor.can_remove(),
                        connect_clicked => FansMsg::RemovePoint,
                    },
                    append = &gtk::Button {
                        set_hexpand: true,
                        set_halign: gtk::Align::End,
                        set_label: &t!("fans_curve_add"),
                        #[watch]
                        set_visible: model.editor.can_add(),
                        connect_clicked => FansMsg::AddPoint,
                    },
                },

                append = &gtk::Box {
                    set_spacing: 12,

                    append = &gtk::Button {
                        set_label: &t!("fans_curve_from_normal"),
                        connect_clicked => FansMsg::StartFrom(&NORMAL),
                    },
                    append = &gtk::Button {
                        set_label: &t!("fans_curve_from_quiet"),
                        connect_clicked => FansMsg::StartFrom(&QUIET),
                    },
                    append = &gtk::Button {
                        set_hexpand: true,
                        set_halign: gtk::Align::End,
                        set_label: &t!("fans_curve_reset"),
                        #[watch]
                        set_sensitive: model.curve_changed,
                        connect_clicked => FansMsg::ResetCurve,
                    },
                    append = &gtk::Button {
                        set_label: &t!("fans_curve_apply"),
                        add_css_class: "suggested-action",
                        #[watch]
                        set_sensitive: model.curve_changed || !model.mode_is("custom"),
                        connect_clicked => FansMsg::ApplyCurve,
                    },
                },
            },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let installed = fan_service::is_installed();
        let editor = CurveEditor::new({
            let sender = sender.clone();
            move |limit| sender.input(FansMsg::CurveMoved(limit))
        });

        let model = FansModel {
            status: Err(String::new()),
            waiting: false,
            saved_curve: None,
            curve_changed: false,
            limit: None,
            editor,
        };
        let widgets = view_output!();

        if installed {
            // The service is asked only while somebody looks at the page.
            let group = root.downgrade();
            glib::timeout_add_seconds_local(REFRESH_SECONDS, move || {
                let Some(group) = group.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if group.is_mapped() {
                    sender.input(FansMsg::Refresh);
                }
                glib::ControlFlow::Continue
            });
        }

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: FansMsg, sender: ComponentSender<Self>, _root: &Self::Root) {
        match msg {
            FansMsg::Shown => {
                sender.input(FansMsg::Refresh);
                sender.oneshot_command(async {
                    FansCommandOutput::Curve(fan_service::curve().await)
                });
            }
            FansMsg::Refresh => {
                if !self.waiting {
                    self.waiting = true;
                    sender.oneshot_command(async {
                        FansCommandOutput::Status(fan_service::request("status").await)
                    });
                }
            }
            // Nothing saved yet: what the editor shows becomes the curve.
            FansMsg::Use("custom") if self.saved_curve.as_ref().is_some_and(|c| !c.saved) => {
                sender.input(FansMsg::ApplyCurve);
            }
            FansMsg::Use(mode) => sender.oneshot_command(async move {
                FansCommandOutput::Changed(fan_service::request(mode).await)
            }),
            FansMsg::CurveMoved(limit) => self.moved(limit),
            FansMsg::SetCelsius(celsius) => {
                let target = CurvePoint {
                    celsius,
                    ..self.point()
                };
                let limit = self.editor.move_to(target);
                self.moved(limit);
            }
            FansMsg::SetPercent(percent) => {
                let target = CurvePoint {
                    percent,
                    ..self.point()
                };
                let limit = self.editor.move_to(target);
                self.moved(limit);
            }
            FansMsg::RemovePoint => {
                self.editor.remove();
                self.moved(None);
            }
            FansMsg::AddPoint => {
                self.editor.add();
                self.moved(None);
            }
            FansMsg::StartFrom(curve) => {
                self.editor
                    .set_points(&curve.map(|(celsius, percent)| CurvePoint { celsius, percent }));
                self.moved(None);
            }
            FansMsg::ApplyCurve => {
                let points = self.editor.points();
                sender.oneshot_command(async move {
                    let answer = fan_service::set_curve(&points).await;
                    FansCommandOutput::CurveSaved(points, answer)
                });
            }
            FansMsg::ResetCurve => {
                if let Some(saved) = &self.saved_curve {
                    self.editor.set_points(&saved.points);
                }
                self.moved(None);
            }
        }
    }

    fn update_cmd(
        &mut self,
        msg: FansCommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            FansCommandOutput::Status(status) => {
                self.waiting = false;
                // The service was started again, perhaps in another version.
                if self.status.is_err() && status.is_ok() && self.saved_curve.is_none() {
                    sender.oneshot_command(async {
                        FansCommandOutput::Curve(fan_service::curve().await)
                    });
                }
                self.set_status(status);
            }
            FansCommandOutput::Changed(Ok(status)) => self.set_status(Ok(status)),
            FansCommandOutput::CurveSaved(points, Ok(status)) => {
                self.curve_changed = points != self.editor.points();
                self.saved_curve = Some(OwnCurve {
                    points,
                    saved: true,
                });
                self.set_status(Ok(status));
            }
            // The next refresh shows whether the service is still there.
            FansCommandOutput::Changed(Err(error))
            | FansCommandOutput::CurveSaved(_, Err(error)) => {
                let _ = sender.output(error);
            }
            FansCommandOutput::Curve(Ok(curve)) => {
                if let Some(curve) = curve.as_ref().filter(|_| !self.curve_changed) {
                    self.editor.set_points(&curve.points);
                }
                self.saved_curve = curve;
            }
            FansCommandOutput::Curve(Err(_)) => {}
        }
    }
}
