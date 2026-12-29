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

//! The OLED features on GNOME. The extension does the work; the switches here
//! are bound to its settings, so both always show the same.

use gtk4 as gtk;
use gtk4::{gio, glib};
use relm4::adw;
use relm4::adw::prelude::*;
use rust_i18n::t;
use std::path::Path;
use std::rc::Rc;

use crate::services::config::{AppConfig, Profile};
use crate::services::gnome_extension::{self, Job, Other, State};

const DARKEST: f64 = 20.0;
const FEATURES: [&str; 4] = [
    "target-mode",
    "autohide-top-bar",
    "transparent-top-bar",
    "pixel-refresh",
];

const AUTOHIDE_SUBTITLE: &str = "oled_care_panel_autohide_subtitle_gnome";
const TRANSPARENCY_SUBTITLE: &str = "oled_care_transparency_subtitle_gnome";
const PIXEL_REFRESH_SUBTITLE: &str = "oled_care_pixel_refresh_subtitle_gnome";

/// `None` until the extension is installed.
fn settings() -> Option<gio::Settings> {
    settings_of(&gnome_extension::dir()?, gnome_extension::SCHEMA)
}

fn settings_of(extension: &Path, schema: &str) -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::from_directory(
        extension.join("schemas"),
        gio::SettingsSchemaSource::default().as_ref(),
        false,
    )
    .ok()?;
    let schema = source.lookup(schema, false)?;
    Some(gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None))
}

/// Reads the switch of the other extension, if it has one for this.
fn does_its_job(other: &Other) -> bool {
    let Some((schema, key, value)) = other.condition else {
        return true;
    };
    settings_of(&other.dir, schema).is_some_and(|settings| {
        // Reading a key that a later version no longer has would end the program.
        settings.settings_schema().is_some_and(|s| s.has_key(key)) && settings.boolean(key) == value
    })
}

#[derive(Clone)]
pub struct GnomeOled(Rc<Groups>);

struct Groups {
    setup: adw::PreferencesGroup,
    setup_row: adw::ActionRow,
    setup_button: gtk::Button,
    dimming: adw::PreferencesGroup,
    target_mode: adw::PreferencesGroup,
    oled_care: adw::PreferencesGroup,
    autohide_row: adw::SwitchRow,
    transparency_row: adw::SwitchRow,
    pixel_refresh_row: adw::SwitchRow,
}

fn group(title: &str, description: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder()
        .title(t!(title))
        .description(t!(description))
        .visible(false)
        .build()
}

fn switch(title: &str, subtitle: &str) -> adw::SwitchRow {
    adw::SwitchRow::builder()
        .title(t!(title))
        .subtitle(t!(subtitle))
        .build()
}

fn note(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(t!(text))
        .css_classes(["dim-label", "caption"])
        .wrap(true)
        .xalign(0.0)
        .margin_top(12)
        .build()
}

impl GnomeOled {
    pub fn new(on_error: impl Fn(String) + 'static) -> Self {
        let setup = adw::PreferencesGroup::builder()
            .title(t!("gnome_setup_title"))
            .visible(false)
            .build();
        let setup_row = adw::ActionRow::builder().title_lines(0).build();
        let setup_button = gtk::Button::builder()
            .valign(gtk::Align::Center)
            .css_classes(["suggested-action"])
            .build();
        setup_row.add_suffix(&setup_button);
        setup.add(&setup_row);

        let groups = Rc::new(Groups {
            setup,
            setup_row,
            setup_button,
            dimming: group("oled_dimming_group_title", "oled_dimming_group_desc_gnome"),
            target_mode: group("target_mode_group_title", "target_mode_group_desc"),
            oled_care: group("oled_care_group_title", "oled_care_group_desc"),
            autohide_row: switch("oled_care_panel_autohide_title_gnome", AUTOHIDE_SUBTITLE),
            transparency_row: switch("oled_care_transparency_title_gnome", TRANSPARENCY_SUBTITLE),
            pixel_refresh_row: switch("oled_care_pixel_refresh_title", PIXEL_REFRESH_SUBTITLE),
        });
        let this = Self(groups);
        this.0.setup_button.connect_clicked({
            let this = this.clone();
            move |_| {
                if let Err(e) = gnome_extension::install() {
                    on_error(t!("error_gnome_extension", error = e).to_string());
                }
                this.look();
            }
        });
        this.look();
        this
    }

    pub fn groups(&self) -> [&adw::PreferencesGroup; 4] {
        let groups = &self.0;
        [
            &groups.setup,
            &groups.dimming,
            &groups.target_mode,
            &groups.oled_care,
        ]
    }

    /// Shows what works now, and hides the rest.
    fn look(&self) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            let state = relm4::spawn(gnome_extension::state()).await;
            let state = match state {
                Ok(Ok(state)) => state,
                _ => State::Unsupported,
            };
            let groups = &this.0;
            let (text, button) = match state {
                State::Unsupported => ("gnome_setup_unsupported", None),
                State::NotInstalled => ("gnome_setup_install", Some("gnome_setup_install_button")),
                State::Outdated => ("gnome_setup_update", Some("gnome_setup_update_button")),
                State::WaitsForLogin => ("gnome_setup_login", None),
                State::Ready => ("", None),
            };
            groups.setup.set_visible(!text.is_empty());
            groups.setup_button.set_visible(button.is_some());
            if !text.is_empty() {
                groups.setup_row.set_title(&t!(text));
            }
            if let Some(button) = button {
                groups.setup_button.set_label(&t!(button));
            }
            let loaded = matches!(state, State::Ready | State::Outdated);
            if loaded
                && !groups.dimming.is_visible()
                && let Some(settings) = settings()
            {
                this.fill(&settings);
                for group in [&groups.dimming, &groups.target_mode, &groups.oled_care] {
                    group.set_visible(true);
                }
                this.warn();
            }
        });
    }

    /// Names other extensions that do the same as one of our switches.
    fn warn(&self) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            let others = relm4::spawn(gnome_extension::others()).await;
            let others = others.unwrap_or_default();
            let groups = &this.0;
            for (row, subtitle, job, warning) in [
                (&groups.autohide_row, AUTOHIDE_SUBTITLE, Job::HideBar, "gnome_other_hides_bar"),
                (
                    &groups.transparency_row,
                    TRANSPARENCY_SUBTITLE,
                    Job::BarBackground,
                    "gnome_other_bar_background",
                ),
                (
                    &groups.pixel_refresh_row,
                    PIXEL_REFRESH_SUBTITLE,
                    Job::ProtectBar,
                    "gnome_other_protects_bar",
                ),
            ] {
                let mut text = t!(subtitle).into_owned();
                for other in others.iter().filter(|o| o.job == job && does_its_job(o)) {
                    let name = glib::markup_escape_text(&other.name);
                    text += &format!("\n⚠ {}", t!(warning, name = name));
                }
                row.set_subtitle(&text);
            }
        });
    }

    fn fill(&self, settings: &gio::Settings) {
        let groups = &self.0;

        let row = adw::ActionRow::builder()
            .title(t!("oled_dimming_slider_title"))
            .subtitle(t!("oled_dimming_reset_hint"))
            .build();
        let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, DARKEST, 100.0, 1.0);
        slider.set_width_request(200);
        slider.set_draw_value(true);
        slider.set_value_pos(gtk::PositionType::Right);
        slider.set_round_digits(0);
        slider.set_format_value_func(|_, value| format!("{value:.0} %"));
        settings.bind("dimming", &slider.adjustment(), "value").build();
        row.add_suffix(&slider);
        groups.dimming.add(&row);
        groups.dimming.add(&note("oled_dimming_warning"));

        let target_mode = switch("target_mode_switch_title", "target_mode_switch_subtitle_gnome");
        groups.target_mode.add(&target_mode);
        for row in [&groups.autohide_row, &groups.transparency_row, &groups.pixel_refresh_row] {
            groups.oled_care.add(row);
            // The user may have changed the other extensions since the page was opened.
            let this = self.clone();
            row.connect_active_notify(move |row| {
                if row.is_active() {
                    this.warn();
                }
            });
        }
        for (key, row) in FEATURES.into_iter().zip([
            &target_mode,
            &groups.autohide_row,
            &groups.transparency_row,
            &groups.pixel_refresh_row,
        ]) {
            settings.bind(key, row, "active").build();
        }

        let minutes = adw::SpinRow::with_range(1.0, 60.0, 1.0);
        minutes.set_title(&t!("oled_care_pixel_refresh_minutes"));
        settings.bind("pixel-refresh-minutes", &minutes, "value").build();
        groups
            .pixel_refresh_row
            .bind_property("active", &minutes, "sensitive")
            .sync_create()
            .build();
        let hint = |row: &adw::SpinRow| {
            // GNOME locks or blanks the screen by itself after this time; 0 is never.
            let blank = gio::Settings::new("org.gnome.desktop.session").uint("idle-delay");
            let too_late = blank > 0 && row.value() * 60.0 >= f64::from(blank);
            row.set_subtitle(&if too_late {
                t!("oled_care_pixel_refresh_too_late", minutes = blank / 60)
            } else {
                "".into()
            });
        };
        hint(&minutes);
        minutes.connect_value_notify(hint);
        groups.oled_care.add(&minutes);
        groups.oled_care.add(&note("oled_care_group_notice"));

        settings.connect_changed(None, |settings, key| {
            AppConfig::update(|c| save_in(c.active_profile_mut(), settings));
            if key != "reset-dimming" {
                // It may have been turned off in the Extensions app.
                relm4::spawn(async {
                    if let Err(e) = gnome_extension::enable().await {
                        tracing::warn!("GNOME Shell: {e}");
                    }
                });
            }
        });
        // The signal lives as long as the settings object, and that as long as the page.
        let keep = settings.clone();
        groups.dimming.connect_destroy(move |_| {
            let _ = &keep;
        });
    }
}

fn save_in(profile: &mut Profile, settings: &gio::Settings) {
    profile.oled_dc_dimming = settings.int("dimming").unsigned_abs();
    profile.target_mode_active = settings.boolean("target-mode");
    profile.oled_care_panel_autohide = settings.boolean("autohide-top-bar");
    profile.oled_care_transparency = settings.boolean("transparent-top-bar");
    profile.oled_care_pixel_refresh = settings.boolean("pixel-refresh");
}

/// Switching to another profile of Ayuz.
pub fn load_profile(profile: &Profile) {
    let Some(settings) = settings() else { return };
    let dimming = i32::try_from(profile.oled_dc_dimming).unwrap_or(100);
    // One change for the extension and for the rows.
    settings.delay();
    let _ = settings.set_int("dimming", dimming.clamp(DARKEST as i32, 100));
    for (key, value) in FEATURES.into_iter().zip([
        profile.target_mode_active,
        profile.oled_care_panel_autohide,
        profile.oled_care_transparency,
        profile.oled_care_pixel_refresh,
    ]) {
        let _ = settings.set_boolean(key, value);
    }
    settings.apply();
}
