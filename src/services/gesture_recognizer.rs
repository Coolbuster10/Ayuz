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

//! Turns the touches of one finger into gestures along the edges of the touchpad.
//!
//! All lengths are millimetres from the top left corner.

use std::time::Duration;

use super::config::GestureSettings;

/// Width of the zones at the sides and height of the one at the top, as parts of the pad.
/// libinput keeps the pointer still for touches that begin there.
const EDGE: f64 = 0.04;
const TOP_EDGE: f64 = 0.05;

/// A finger that has moved this far along its edge is swiping.
const SWIPE_FROM: f64 = 2.5;
/// A finger that has moved this far away from its edge first is doing something else.
const LEAVES_FROM: f64 = 4.0;
/// A touch that has not moved by then is a resting palm.
const RESTING_AFTER: Duration = Duration::from_millis(1000);

const TAP_AT_MOST: Duration = Duration::from_millis(250);
const TAP_MOVES_AT_MOST: f64 = 1.5;

/// Seconds of media per millimetre for a slow (mm/s) and for a fast finger.
const SLOW: (f64, f64) = (40.0, 0.3);
const FAST: (f64, f64) = (400.0, 3.0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// Change by this part of the full range.
    Volume(f64),
    Brightness(f64),
    /// The finger is this many seconds away from where the swipe began.
    Seek(f64),
    SeekDone,
    SeekCancelled,
    PlayPause,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Edge {
    Left,
    Right,
    Top,
}

enum State {
    /// No finger.
    Idle,
    /// Not a gesture, until the finger is lifted.
    Ignored,
    Undecided {
        edge: Edge,
        start: (f64, f64),
        since: Duration,
        farthest: f64,
    },
    Slide {
        edge: Edge,
        y: f64,
    },
    Seek(SeekPath),
}

pub struct Recognizer {
    width: f64,
    height: f64,
    settings: GestureSettings,
    state: State,
}

impl Recognizer {
    pub fn new(width: f64, height: f64, settings: GestureSettings) -> Self {
        Self {
            width,
            height,
            settings,
            state: State::Idle,
        }
    }

    fn edge_at(&self, x: f64, y: f64) -> Option<Edge> {
        if x < self.width * EDGE {
            self.settings.volume.then_some(Edge::Left)
        } else if x > self.width * (1.0 - EDGE) {
            self.settings.brightness.then_some(Edge::Right)
        } else if y < self.height * TOP_EDGE {
            (self.settings.seek || self.settings.play_pause).then_some(Edge::Top)
        } else {
            None
        }
    }

    /// The only finger on the pad is at `x`, `y`.
    pub fn finger(&mut self, x: f64, y: f64, at: Duration) -> Option<Action> {
        let factor = f64::from(self.settings.sensitivity.clamp(50, 200)) / 100.0
            * if self.settings.swap { -1.0 } else { 1.0 };
        match &mut self.state {
            State::Ignored => None,
            State::Idle => {
                self.state = match self.edge_at(x, y) {
                    Some(edge) => State::Undecided {
                        edge,
                        start: (x, y),
                        since: at,
                        farthest: 0.0,
                    },
                    None => State::Ignored,
                };
                None
            }
            State::Undecided {
                edge,
                start,
                since,
                farthest,
            } => {
                let (across, down) = (x - start.0, y - start.1);
                *farthest = farthest.max(across.hypot(down));
                let (along, away) = match edge {
                    Edge::Top => (across.abs(), down.abs()),
                    Edge::Left | Edge::Right => (down.abs(), across.abs()),
                };
                if at.saturating_sub(*since) > RESTING_AFTER || away > LEAVES_FROM {
                    self.state = State::Ignored;
                } else if along > SWIPE_FROM && along > 1.5 * away {
                    // It counts from here, so nothing jumps.
                    self.state = match edge {
                        Edge::Top if !self.settings.seek => State::Ignored,
                        Edge::Top => State::Seek(SeekPath::new(x, at)),
                        edge => State::Slide { edge: *edge, y },
                    };
                }
                None
            }
            State::Slide { edge, y: last } => {
                // The height of the pad is the full range.
                let change = (*last - y) / self.height * factor;
                *last = y;
                (change != 0.0).then_some(match edge {
                    Edge::Left => Action::Volume(change),
                    _ => Action::Brightness(change),
                })
            }
            State::Seek(path) => Some(Action::Seek(path.moved_to(x, at) * factor)),
        }
    }

    /// The finger was lifted.
    pub fn lifted(&mut self, at: Duration) -> Option<Action> {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Seek(_) => Some(Action::SeekDone),
            State::Undecided {
                edge: Edge::Top,
                start,
                since,
                farthest,
            } => {
                let in_the_middle =
                    start.0 > self.width / 3.0 && start.0 < self.width * 2.0 / 3.0;
                (self.settings.play_pause
                    && in_the_middle
                    && farthest <= TAP_MOVES_AT_MOST
                    && at.saturating_sub(since) <= TAP_AT_MOST)
                    .then_some(Action::PlayPause)
            }
            _ => None,
        }
    }

    /// A second finger, a palm or typing: this touch is no gesture (any more).
    pub fn reject(&mut self) -> Option<Action> {
        let was = std::mem::replace(&mut self.state, State::Ignored);
        matches!(was, State::Seek(_)).then_some(Action::SeekCancelled)
    }
}

/// How far the finger has moved the media. A faster finger covers more, and
/// going back takes the same way, so that back at the start nothing has changed.
struct SeekPath {
    /// Finger and offset, from the start outwards to one side.
    way: Vec<(f64, f64)>,
    at: Duration,
    x: f64,
    speed: f64,
}

impl SeekPath {
    fn new(x: f64, at: Duration) -> Self {
        Self {
            way: vec![(x, 0.0)],
            at,
            x,
            speed: 0.0,
        }
    }

    fn moved_to(&mut self, x: f64, at: Duration) -> f64 {
        let seconds = at.saturating_sub(self.at).as_secs_f64().max(0.001);
        self.speed += ((x - self.x).abs() / seconds - self.speed) * 0.3;
        self.at = at;
        self.x = x;

        let start = self.way[0].0;
        let mut last = self.way[self.way.len() - 1];
        let side = (last.0 - start).signum();
        while self.way.len() > 1 && (x - last.0) * side < 0.0 {
            self.way.pop();
            let before = self.way[self.way.len() - 1];
            if (x - before.0) * side >= 0.0 {
                let part = (x - before.0) / (last.0 - before.0);
                let offset = before.1 + (last.1 - before.1) * part;
                self.way.push((x, offset));
                return offset;
            }
            last = before;
        }
        let part = ((self.speed - SLOW.0) / (FAST.0 - SLOW.0)).clamp(0.0, 1.0);
        let offset = last.1 + (x - last.0) * (SLOW.1 + (FAST.1 - SLOW.1) * part);
        if x != last.0 {
            self.way.push((x, offset));
        }
        offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = 120.0;
    const H: f64 = 75.0;

    struct Pad(Recognizer, f64);

    impl Pad {
        fn new(settings: GestureSettings) -> Self {
            Self(Recognizer::new(W, H, settings), 0.0)
        }

        fn at(&self) -> Duration {
            Duration::from_secs_f64(self.1)
        }

        /// Through all points, at `speed` mm/s, with a report every 8 ms.
        fn draw(&mut self, points: &[(f64, f64)], speed: f64) -> Vec<Action> {
            let mut actions = Vec::new();
            actions.extend(self.0.finger(points[0].0, points[0].1, self.at()));
            for pair in points.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                let steps = ((x1 - x0).hypot(y1 - y0) / speed / 0.008).ceil().max(1.0);
                for step in 1..=steps as u32 {
                    self.1 += 0.008;
                    let part = f64::from(step) / steps;
                    let (x, y) = (x0 + (x1 - x0) * part, y0 + (y1 - y0) * part);
                    actions.extend(self.0.finger(x, y, self.at()));
                }
            }
            actions
        }

        fn lift(&mut self) -> Option<Action> {
            self.1 += 0.008;
            let action = self.0.lifted(self.at());
            self.1 += 0.5;
            action
        }
    }

    fn pad() -> Pad {
        Pad::new(GestureSettings::default())
    }

    fn last_seek(actions: &[Action]) -> f64 {
        match actions.last() {
            Some(Action::Seek(offset)) => *offset,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn sides_change_volume_and_brightness_in_small_steps() {
        let mut pad = pad();
        let up = pad.draw(&[(2.0, 60.0), (3.0, 20.0)], 80.0);
        let steps: Vec<f64> = up
            .iter()
            .map(|a| match a {
                Action::Volume(change) => *change,
                other => panic!("{other:?}"),
            })
            .collect();
        assert!(steps.iter().all(|step| *step > 0.0 && *step < 0.02));
        let sum: f64 = steps.iter().sum();
        assert!((sum - (40.0 - SWIPE_FROM) / H).abs() < 0.02, "{sum}");
        assert_eq!(pad.lift(), None);
        let down = pad.draw(&[(118.0, 20.0), (118.0, 60.0)], 80.0);
        assert!(!down.is_empty());
        assert!(down.iter().all(|a| matches!(a, Action::Brightness(c) if *c < 0.0)));
    }

    #[test]
    fn slow_is_precise_and_fast_covers_more() {
        let slow = last_seek(&pad().draw(&[(20.0, 1.0), (100.0, 1.0)], 30.0));
        let fast = last_seek(&pad().draw(&[(20.0, 1.0), (100.0, 1.0)], 500.0));
        assert!((slow - 77.5 * 0.3).abs() < 1.0, "{slow}");
        assert!(fast > 6.0 * slow, "{fast}");
    }

    #[test]
    fn sliding_back_undoes_it_at_any_speed() {
        let mut pad = pad();
        // It counts from where the swipe is recognized, a bit after 40.
        let out = pad.draw(&[(40.0, 1.0), (43.0, 1.0), (100.0, 2.0)], 400.0);
        assert!(last_seek(&out) > 60.0);
        let back = pad.draw(&[(100.0, 2.0), (43.0, 1.0)], 25.0);
        assert!(last_seek(&back).abs() < 1.0, "{}", last_seek(&back));
        let beyond = pad.draw(&[(43.0, 1.0), (20.0, 1.0)], 30.0);
        assert!(last_seek(&beyond) < -5.0);
        assert_eq!(pad.lift(), Some(Action::SeekDone));
    }

    #[test]
    fn the_offset_never_jumps() {
        let mut pad = pad();
        let there_and_back = [(30.0, 1.0), (90.0, 1.0), (50.0, 1.0), (110.0, 1.0), (10.0, 1.0)];
        let offsets: Vec<f64> = pad
            .draw(&there_and_back, 300.0)
            .iter()
            .map(|a| last_seek(&[*a]))
            .collect();
        assert!(offsets[0].abs() < 8.0);
        assert!(offsets.windows(2).all(|o| (o[1] - o[0]).abs() < 8.0));
    }

    #[test]
    fn a_tap_is_a_tap_and_a_swipe_is_not() {
        let mut pad = pad();
        pad.draw(&[(60.0, 1.0), (60.4, 1.2)], 10.0);
        assert_eq!(pad.lift(), Some(Action::PlayPause));
        // Not in the middle, too long, moved, came back.
        pad.draw(&[(20.0, 1.0)], 1.0);
        assert_eq!(pad.lift(), None);
        pad.draw(&[(60.0, 1.0), (60.5, 1.0)], 1.0);
        assert_eq!(pad.lift(), None);
        pad.draw(&[(60.0, 1.0), (62.0, 1.0), (60.0, 1.0)], 60.0);
        assert_eq!(pad.lift(), None);
        pad.draw(&[(60.0, 1.0), (64.0, 1.0)], 400.0);
        assert_eq!(pad.lift(), Some(Action::SeekDone));
    }

    #[test]
    fn palms_and_the_pointer_are_ignored() {
        let mut pad = pad();
        // Starts in the middle and ends at the edge.
        assert!(pad.draw(&[(60.0, 40.0), (2.0, 40.0), (2.0, 5.0)], 100.0).is_empty());
        assert_eq!(pad.lift(), None);
        // Starts at the edge and goes inwards.
        assert!(pad.draw(&[(2.0, 40.0), (30.0, 38.0), (30.0, 5.0)], 100.0).is_empty());
        assert_eq!(pad.lift(), None);
        assert!(pad.draw(&[(60.0, 1.0), (62.0, 30.0)], 100.0).is_empty());
        assert_eq!(pad.lift(), None);
        // Rests, rolls a little, and only then moves.
        assert!(pad.draw(&[(2.0, 40.0), (2.5, 41.0), (2.0, 20.0)], 0.8).is_empty());
        assert_eq!(pad.lift(), None);
        // A second finger ends it.
        assert!(!pad.draw(&[(40.0, 1.0), (80.0, 1.0)], 100.0).is_empty());
        assert_eq!(pad.0.reject(), Some(Action::SeekCancelled));
        assert!(pad.draw(&[(80.0, 1.0), (40.0, 1.0)], 100.0).is_empty());
        assert_eq!(pad.lift(), None);
    }

    #[test]
    fn settings_are_respected() {
        let swapped = GestureSettings {
            swap: true,
            sensitivity: 200,
            ..Default::default()
        };
        let normal = last_seek(&pad().draw(&[(20.0, 1.0), (60.0, 1.0)], 30.0));
        let other = last_seek(&Pad::new(swapped).draw(&[(20.0, 1.0), (60.0, 1.0)], 30.0));
        assert!((other + 2.0 * normal).abs() < 0.01);
        let none = GestureSettings {
            volume: false,
            brightness: false,
            seek: false,
            play_pause: false,
            ..Default::default()
        };
        let mut pad = Pad::new(none);
        assert!(pad.draw(&[(2.0, 60.0), (2.0, 20.0)], 80.0).is_empty());
        assert_eq!(pad.lift(), None);
        assert!(pad.draw(&[(60.0, 1.0), (90.0, 1.0)], 80.0).is_empty());
        assert_eq!(pad.lift(), None);
    }
}
