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

//! A curve whose points can be dragged, or moved with the arrow keys.
//!
//! Moving a point respects the limits of the fan service only so that the user
//! sees them. The service checks every curve itself.

use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{cairo, gdk, glib, pango};
use relm4::adw;
use rust_i18n::t;
use std::cell::RefCell;
use std::rc::Rc;

use crate::services::fan_service::CurvePoint;

const COOLEST: i32 = 30;
const HOTTEST: i32 = 90;
const SLOWEST: i32 = 22;
const APART: i32 = 2;

/// The plot shows 30 to 100 °C and 0 to 100 %.
const PLOT_END: i32 = 100;
const LEFT: f64 = 48.0;
const RIGHT: f64 = 16.0;
const TOP: f64 = 12.0;
const BOTTOM: f64 = 28.0;
const POINT_RADIUS: f64 = 6.0;
const REACH: f64 = 28.0;

#[derive(Default)]
struct State {
    points: Vec<CurvePoint>,
    selected: usize,
    celsius: Option<i32>,
}

#[derive(Clone)]
pub struct CurveEditor {
    pub area: gtk::DrawingArea,
    state: Rc<RefCell<State>>,
}

impl CurveEditor {
    /// `on_move` runs whenever the user has moved a point.
    pub fn new(on_move: impl Fn() + 'static) -> Self {
        let area = gtk::DrawingArea::builder()
            .content_height(260)
            .hexpand(true)
            .focusable(true)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        area.update_property(&[gtk::accessible::Property::Label(&t!("fans_curve_title"))]);
        let state = Rc::new(RefCell::new(State::default()));
        let on_move = Rc::new(on_move);

        area.set_draw_func(glib::clone!(
            #[strong]
            state,
            move |area, cr, width, height| {
                let plot = Plot {
                    width: width.into(),
                    height: height.into(),
                };
                // Drawing on a surface that is still valid cannot fail in a way we could repair.
                let _ = draw(area, cr, &plot, &state.borrow());
            }
        ));

        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin(glib::clone!(
            #[strong]
            state,
            move |drag, x, y| {
                let Some(area) = drag.widget() else { return };
                let plot = Plot::of(&area);
                let mut state = state.borrow_mut();
                let nearest = (0..state.points.len())
                    .map(|i| (i, plot.distance(state.points[i], x, y)))
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                match nearest {
                    Some((index, distance)) if distance <= REACH => {
                        state.selected = index;
                        // Keeps the scrolled page from taking over the movement.
                        drag.set_state(gtk::EventSequenceState::Claimed);
                        area.grab_focus();
                        area.queue_draw();
                    }
                    _ => {
                        drag.set_state(gtk::EventSequenceState::Denied);
                    }
                }
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[strong]
            state,
            #[strong]
            on_move,
            move |drag, dx, dy| {
                let (Some(area), Some((x, y))) = (drag.widget(), drag.start_point()) else {
                    return;
                };
                let target = Plot::of(&area).point_at(x + dx, y + dy);
                move_selected(&state, target, &area, on_move.as_ref());
            }
        ));
        area.add_controller(drag);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[strong]
            state,
            move |keys, key, _, _| {
                let Some(area) = keys.widget() else {
                    return glib::Propagation::Proceed;
                };
                let (selected, count) = (state.borrow().selected, state.borrow().points.len());
                let Some(mut target) = state.borrow().points.get(selected).copied() else {
                    return glib::Propagation::Proceed;
                };
                match key {
                    gdk::Key::Page_Up => state.borrow_mut().selected = selected.saturating_sub(1),
                    gdk::Key::Page_Down => {
                        state.borrow_mut().selected = (selected + 1).min(count - 1);
                    }
                    gdk::Key::Left => target.celsius -= 1,
                    gdk::Key::Right => target.celsius += 1,
                    gdk::Key::Up => target.percent += 1,
                    gdk::Key::Down => target.percent -= 1,
                    _ => return glib::Propagation::Proceed,
                }
                if matches!(key, gdk::Key::Page_Up | gdk::Key::Page_Down) {
                    area.queue_draw();
                } else {
                    move_selected(&state, target, &area, on_move.as_ref());
                }
                glib::Propagation::Stop
            }
        ));
        area.add_controller(keys);

        Self { area, state }
    }

    pub fn points(&self) -> Vec<CurvePoint> {
        self.state.borrow().points.clone()
    }

    pub fn set_points(&self, points: &[CurvePoint]) {
        self.state.borrow_mut().points = points.to_vec();
        self.area.queue_draw();
    }

    /// The temperature that decides now, drawn as a vertical line.
    pub fn set_temperature(&self, celsius: Option<i32>) {
        self.state.borrow_mut().celsius = celsius;
        self.area.queue_draw();
    }
}

fn move_selected(
    state: &RefCell<State>,
    target: CurvePoint,
    area: &gtk::Widget,
    on_move: &dyn Fn(),
) {
    let mut borrowed = state.borrow_mut();
    let index = borrowed.selected;
    let Some(moved) = limited(&borrowed.points, index, target) else {
        return;
    };
    if borrowed.points[index] == moved {
        return;
    }
    borrowed.points[index] = moved;
    drop(borrowed);
    area.queue_draw();
    on_move();
}

/// The allowed place nearest to `target` for the point `index`, between its neighbours.
fn limited(points: &[CurvePoint], index: usize, target: CurvePoint) -> Option<CurvePoint> {
    points.get(index)?;
    let before = index.checked_sub(1).map(|i| points[i]);
    let after = points.get(index + 1);
    let coolest = before.map_or(COOLEST, |p| p.celsius + APART);
    let hottest = after.map_or(HOTTEST, |p| p.celsius - APART);
    let slowest = before.map_or(SLOWEST, |p| p.percent);
    let fastest = after.map_or(100, |p| p.percent);
    Some(CurvePoint {
        celsius: target.celsius.max(coolest).min(hottest),
        // The last point is always 100 %.
        percent: if after.is_none() {
            100
        } else {
            target.percent.max(slowest).min(fastest)
        },
    })
}

struct Plot {
    width: f64,
    height: f64,
}

impl Plot {
    fn of(area: &gtk::Widget) -> Self {
        Self {
            width: area.width().into(),
            height: area.height().into(),
        }
    }

    fn x(&self, celsius: i32) -> f64 {
        let part = f64::from(celsius - COOLEST) / f64::from(PLOT_END - COOLEST);
        LEFT + part * (self.width - LEFT - RIGHT)
    }

    fn y(&self, percent: i32) -> f64 {
        self.height - BOTTOM - f64::from(percent) / 100.0 * (self.height - TOP - BOTTOM)
    }

    fn point_at(&self, x: f64, y: f64) -> CurvePoint {
        let across = (x - LEFT) / (self.width - LEFT - RIGHT).max(1.0);
        let up = (self.height - BOTTOM - y) / (self.height - TOP - BOTTOM).max(1.0);
        CurvePoint {
            celsius: COOLEST + (across * f64::from(PLOT_END - COOLEST)).round() as i32,
            percent: (up * 100.0).round() as i32,
        }
    }

    fn distance(&self, point: CurvePoint, x: f64, y: f64) -> f64 {
        (self.x(point.celsius) - x).hypot(self.y(point.percent) - y)
    }
}

fn draw(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    plot: &Plot,
    state: &State,
) -> Result<(), cairo::Error> {
    let text = area.color();
    let accent = adw::StyleManager::default().accent_color_rgba();
    let paint = |color: &gdk::RGBA, alpha: f32| {
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            (color.alpha() * alpha).into(),
        );
    };
    let write = |label: &str, x: f64, y: f64, align: f64| {
        let layout = area.create_pango_layout(Some(label));
        let mut font = pango::FontDescription::new();
        font.set_size(9 * pango::SCALE);
        layout.set_font_description(Some(&font));
        let (width, height) = layout.pixel_size();
        cr.move_to(x - f64::from(width) * align, y - f64::from(height) / 2.0);
        pangocairo::functions::show_layout(cr, &layout);
    };

    cr.set_line_width(1.0);
    for percent in (0..=100).step_by(25) {
        paint(&text, 0.15);
        cr.move_to(plot.x(COOLEST), plot.y(percent));
        cr.line_to(plot.x(PLOT_END), plot.y(percent));
        cr.stroke()?;
        paint(&text, 0.7);
        write(&format!("{percent} %"), LEFT - 8.0, plot.y(percent), 1.0);
    }
    for celsius in (COOLEST..=PLOT_END).step_by(10) {
        paint(&text, 0.15);
        cr.move_to(plot.x(celsius), plot.y(0));
        cr.line_to(plot.x(celsius), plot.y(100));
        cr.stroke()?;
        paint(&text, 0.7);
        write(
            &format!("{celsius}°"),
            plot.x(celsius),
            plot.height - BOTTOM / 2.0,
            0.5,
        );
    }

    let (Some(first), Some(last)) = (state.points.first(), state.points.last()) else {
        return Ok(());
    };

    // Below the first point ASUS has the fans.
    paint(&text, 0.07);
    cr.rectangle(
        plot.x(COOLEST),
        plot.y(100),
        plot.x(first.celsius) - plot.x(COOLEST),
        plot.y(0) - plot.y(100),
    );
    cr.fill()?;
    if first.celsius >= COOLEST + 8 {
        paint(&text, 0.7);
        write(
            "ASUS",
            (plot.x(COOLEST) + plot.x(first.celsius)) / 2.0,
            plot.y(50),
            0.5,
        );
    }

    paint(&accent, 1.0);
    cr.set_line_width(2.5);
    // Text leaves a current point behind.
    cr.new_path();
    for point in &state.points {
        cr.line_to(plot.x(point.celsius), plot.y(point.percent));
    }
    cr.line_to(plot.x(PLOT_END), plot.y(last.percent));
    cr.stroke()?;

    if let Some(celsius) = state.celsius {
        paint(&text, 0.8);
        cr.set_line_width(1.5);
        cr.set_dash(&[4.0, 4.0], 0.0);
        let x = plot.x(celsius.clamp(COOLEST, PLOT_END));
        cr.move_to(x, plot.y(0));
        cr.line_to(x, plot.y(100));
        cr.stroke()?;
        cr.set_dash(&[], 0.0);
    }

    for (index, point) in state.points.iter().enumerate() {
        let (x, y) = (plot.x(point.celsius), plot.y(point.percent));
        paint(&accent, 1.0);
        cr.arc(x, y, POINT_RADIUS, 0.0, std::f64::consts::TAU);
        cr.fill()?;
        if index == state.selected {
            paint(&text, 1.0);
            cr.set_line_width(2.0);
            cr.arc(x, y, POINT_RADIUS + 3.0, 0.0, std::f64::consts::TAU);
            cr.stroke()?;
            // Away from the edge and from the curve, which rises to the right.
            let label = format!("{} °C, {} %", point.celsius, point.percent);
            let below = if y > plot.y(12) { -18.0 } else { 18.0 };
            write(
                &label,
                x + 10.0,
                y + below,
                if x > plot.width * 0.75 { 1.0 } else { 0.0 },
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(celsius: i32, percent: i32) -> CurvePoint {
        CurvePoint { celsius, percent }
    }

    #[test]
    fn points_stay_within_the_limits_of_the_service() {
        let points = [at(48, 22), at(60, 32), at(85, 100)];
        let to = |index, celsius, percent| limited(&points, index, at(celsius, percent)).unwrap();
        assert_eq!(to(0, -99, 0), at(30, 22));
        assert_eq!(to(0, 99, 99), at(58, 32));
        assert_eq!(to(1, 0, 0), at(50, 22));
        assert_eq!(to(1, 99, 200), at(83, 100));
        assert_eq!(to(2, 120, 10), at(90, 100));
        assert_eq!(to(2, 0, 0), at(62, 100));
        assert_eq!(limited(&points, 3, at(0, 0)), None);
    }

    #[test]
    fn plot_round_trip() {
        let plot = Plot {
            width: 600.0,
            height: 260.0,
        };
        for point in [at(30, 0), at(48, 22), at(90, 100)] {
            assert_eq!(
                plot.point_at(plot.x(point.celsius), plot.y(point.percent)),
                point
            );
        }
    }
}
