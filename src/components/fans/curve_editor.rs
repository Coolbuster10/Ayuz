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
const FEWEST: usize = 5;
const MOST: usize = 6;

const LEFT: f64 = 48.0;
const RIGHT: f64 = 16.0;
const TOP: f64 = 12.0;
const BOTTOM: f64 = 28.0;
const POINT_RADIUS: f64 = 6.0;
const REACH: f64 = 28.0;

/// The rule of the fan service that has stopped a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Coolest,
    Hottest,
    Slowest,
    Fastest,
    /// Slower than the point before, or faster than the one after.
    NeverFalls,
    /// Next to another point.
    Apart,
    LastIsFull,
}

impl Limit {
    pub fn text(self) -> String {
        match self {
            Self::Coolest => t!("fans_limit_coolest", celsius = COOLEST),
            Self::Hottest => t!("fans_limit_hottest", celsius = HOTTEST),
            Self::Slowest => t!("fans_limit_slowest", percent = SLOWEST),
            Self::Fastest => t!("fans_limit_fastest"),
            Self::NeverFalls => t!("fans_limit_never_falls"),
            Self::Apart => t!("fans_limit_apart", celsius = APART),
            Self::LastIsFull => t!("fans_limit_last", celsius = HOTTEST),
        }
        .to_string()
    }
}

#[derive(Default)]
struct State {
    points: Vec<CurvePoint>,
    selected: usize,
    /// The point that was taken out, to put it back.
    removed: Option<CurvePoint>,
    /// Temperature and speed now.
    live: Option<CurvePoint>,
}

#[derive(Clone)]
pub struct CurveEditor {
    pub area: gtk::DrawingArea,
    state: Rc<RefCell<State>>,
}

impl CurveEditor {
    /// `on_change` runs whenever the user has moved or selected a point, with
    /// the rule that has stopped it.
    pub fn new(on_change: impl Fn(Option<Limit>) + 'static) -> Self {
        let area = gtk::DrawingArea::builder()
            .content_height(260)
            .hexpand(true)
            .focusable(true)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        area.update_property(&[gtk::accessible::Property::Label(&t!("fans_curve_title"))]);
        let state = Rc::new(RefCell::new(State::default()));
        let on_change: Rc<dyn Fn(Option<Limit>)> = Rc::new(on_change);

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
            #[strong]
            on_change,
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
                        drop(state);
                        area.grab_focus();
                        area.queue_draw();
                        on_change(None);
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
            on_change,
            move |drag, dx, dy| {
                let (Some(area), Some((x, y))) = (drag.widget(), drag.start_point()) else {
                    return;
                };
                let target = Plot::of(&area).point_at(x + dx, y + dy);
                on_change(move_selected(&state, target));
                area.queue_draw();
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
                let limit = if matches!(key, gdk::Key::Page_Up | gdk::Key::Page_Down) {
                    None
                } else {
                    move_selected(&state, target)
                };
                area.queue_draw();
                on_change(limit);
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
        let mut state = self.state.borrow_mut();
        state.points = points.to_vec();
        state.selected = state.selected.min(points.len().saturating_sub(1));
        state.removed = None;
        self.area.queue_draw();
    }

    /// The temperature that decides and the speed now.
    pub fn set_live(&self, live: Option<CurvePoint>) {
        self.state.borrow_mut().live = live;
        self.area.queue_draw();
    }

    /// Its number, counted from 1, and its place.
    pub fn selected(&self) -> Option<(usize, CurvePoint)> {
        let state = self.state.borrow();
        let point = *state.points.get(state.selected)?;
        Some((state.selected + 1, point))
    }

    /// Moves the selected point, for numbers that were typed.
    pub fn move_to(&self, target: CurvePoint) -> Option<Limit> {
        self.area.queue_draw();
        move_selected(&self.state, target)
    }

    /// The last point stays: it is the one with 100 %.
    pub fn can_remove(&self) -> bool {
        let state = self.state.borrow();
        state.points.len() > FEWEST && state.selected + 1 < state.points.len()
    }

    pub fn remove(&self) {
        if self.can_remove() {
            let mut state = self.state.borrow_mut();
            let selected = state.selected;
            state.removed = Some(state.points.remove(selected));
            self.area.queue_draw();
        }
    }

    pub fn can_add(&self) -> bool {
        let state = self.state.borrow();
        state.points.len() < MOST && place_for_one_more(&state.points, state.removed).is_some()
    }

    pub fn add(&self) {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        if state.points.len() < MOST
            && let Some((index, point)) = place_for_one_more(&state.points, state.removed.take())
        {
            state.points.insert(index, point);
            state.selected = index;
            self.area.queue_draw();
        }
    }
}

fn move_selected(state: &RefCell<State>, target: CurvePoint) -> Option<Limit> {
    let mut state = state.borrow_mut();
    let index = state.selected;
    let (moved, limit) = limited(&state.points, index, target)?;
    state.points[index] = moved;
    limit
}

/// The allowed place nearest to `target` for the point `index`, between its
/// neighbours, and the rule that made it differ.
fn limited(
    points: &[CurvePoint],
    index: usize,
    target: CurvePoint,
) -> Option<(CurvePoint, Option<Limit>)> {
    points.get(index)?;
    let before = index.checked_sub(1).map(|i| points[i]);
    let after = points.get(index + 1);
    let (coolest, too_cool) = before.map_or((COOLEST, Limit::Coolest), |p| {
        (p.celsius + APART, Limit::Apart)
    });
    let (hottest, too_hot) = after.map_or((HOTTEST, Limit::Hottest), |p| {
        (p.celsius - APART, Limit::Apart)
    });
    let (slowest, too_slow) = match before {
        Some(p) if p.percent > SLOWEST => (p.percent, Limit::NeverFalls),
        _ => (SLOWEST, Limit::Slowest),
    };
    let (fastest, too_fast) = match after {
        Some(p) if p.percent < 100 => (p.percent, Limit::NeverFalls),
        _ => (100, Limit::Fastest),
    };
    let (percent, speed_limit) = if after.is_none() {
        (100, (target.percent < 100).then_some(Limit::LastIsFull))
    } else {
        within(target.percent, (slowest, too_slow), (fastest, too_fast))
    };
    let (celsius, limit) = within(target.celsius, (coolest, too_cool), (hottest, too_hot));
    Some((CurvePoint { celsius, percent }, speed_limit.or(limit)))
}

fn within(value: i32, low: (i32, Limit), high: (i32, Limit)) -> (i32, Option<Limit>) {
    if value < low.0 {
        (low.0, Some(low.1))
    } else if value > high.0 {
        (high.0, Some(high.1))
    } else {
        (value, None)
    }
}

/// Where the removed point was, if it still fits there, or else in the middle of the widest gap.
fn place_for_one_more(
    points: &[CurvePoint],
    removed: Option<CurvePoint>,
) -> Option<(usize, CurvePoint)> {
    if let Some(point) = removed {
        let index = points.partition_point(|p| p.celsius < point.celsius);
        let fits_after = index.checked_sub(1).is_none_or(|i| {
            points[i].celsius + APART <= point.celsius && points[i].percent <= point.percent
        });
        // Never behind the last one, which has the 100 %.
        let fits_before = points.get(index).is_some_and(|p| {
            point.celsius + APART <= p.celsius && point.percent <= p.percent
        });
        if fits_after && fits_before {
            return Some((index, point));
        }
    }
    let (index, pair) = points
        .windows(2)
        .enumerate()
        .max_by_key(|(_, pair)| pair[1].celsius - pair[0].celsius)?;
    let middle = CurvePoint {
        celsius: (pair[0].celsius + pair[1].celsius) / 2,
        percent: (pair[0].percent + pair[1].percent) / 2,
    };
    (pair[1].celsius - pair[0].celsius >= 2 * APART).then_some((index + 1, middle))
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

    if let Some(live) = state.live {
        let x = plot.x(live.celsius.clamp(COOLEST, PLOT_END));
        let y = plot.y(live.percent);
        paint(&text, 0.5);
        cr.set_line_width(1.5);
        cr.set_dash(&[4.0, 4.0], 0.0);
        cr.move_to(x, plot.y(0));
        cr.line_to(x, plot.y(100));
        cr.stroke()?;
        cr.set_dash(&[], 0.0);
        // A diamond, so that nobody takes it for a point of the curve.
        paint(&text, 1.0);
        for (dx, dy) in [(0.0, -7.0), (7.0, 0.0), (0.0, 7.0), (-7.0, 0.0)] {
            cr.line_to(x + dx, y + dy);
        }
        cr.close_path();
        cr.fill()?;
        let label = t!("fans_curve_now", celsius = live.celsius, percent = live.percent);
        let left = x > plot.width * 0.6;
        write(&label, if left { x - 8.0 } else { x + 8.0 }, plot.y(96), f64::from(left));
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
        assert_eq!(to(0, 50, 25), (at(50, 25), None));
        assert_eq!(to(0, 20, 25), (at(30, 25), Some(Limit::Coolest)));
        assert_eq!(to(0, 40, 0), (at(40, 22), Some(Limit::Slowest)));
        assert_eq!(to(0, 99, 30), (at(58, 30), Some(Limit::Apart)));
        assert_eq!(to(0, 40, 50), (at(40, 32), Some(Limit::NeverFalls)));
        assert_eq!(to(1, 0, 40), (at(50, 40), Some(Limit::Apart)));
        assert_eq!(to(1, 70, 200), (at(70, 100), Some(Limit::Fastest)));
        assert_eq!(to(2, 120, 100), (at(90, 100), Some(Limit::Hottest)));
        assert_eq!(to(2, 80, 10), (at(80, 100), Some(Limit::LastIsFull)));
        assert_eq!(limited(&points, 3, at(0, 0)), None);
    }

    #[test]
    fn a_removed_point_comes_back() {
        let points = [at(48, 22), at(60, 32), at(85, 100)];
        assert_eq!(place_for_one_more(&points, Some(at(40, 22))), Some((0, at(40, 22))));
        assert_eq!(place_for_one_more(&points, Some(at(70, 50))), Some((2, at(70, 50))));
        // Its place is taken, it would break a rule, or it is not known.
        let middle = Some((2, at(72, 66)));
        for removed in [Some(at(61, 40)), Some(at(70, 20)), Some(at(88, 100)), None] {
            assert_eq!(place_for_one_more(&points, removed), middle);
        }
        assert_eq!(place_for_one_more(&[at(87, 90), at(90, 100)], None), None);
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
