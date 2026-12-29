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

//! Client for `fan-curve.service` (github.com/Coolbuster10/vivobook-fan-curve).
//!
//! The service owns the fans, the limits and the saved curve. This file only
//! sends it one request per connection and reads the answer.

use rust_i18n::t;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const UNIT_FILE: &str = "/etc/systemd/system/fan-curve.service";
const SOCKET: &str = "/run/fan-curve/socket";

/// One point of the user's own curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurvePoint {
    pub celsius: i32,
    pub percent: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanSpeeds {
    pub rpm: Vec<u32>,
    pub duty_percent: u32,
    /// `false` while the automatic ASUS curve has the fans.
    pub controlled_by_service: bool,
}

/// The answer to `status` and to every request that changes the mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanStatus {
    pub mode: String,
    pub fault: Option<String>,
    /// CPU and GPU in °C, `None` when a sensor failed.
    pub temperatures: Option<(i32, i32)>,
    pub fans: Option<FanSpeeds>,
}

pub fn is_installed() -> bool {
    Path::new(UNIT_FILE).exists()
}

/// Sends `status` or a mode (`normal`, `quiet`, `max`, `asus`, `custom`).
pub async fn request(word: &str) -> Result<FanStatus, String> {
    let answer = exchange(word).await?;
    parse_status(&answer).ok_or_else(|| answer.trim().to_string())
}

/// Asks the service to check, save and use `points`.
pub async fn set_curve(points: &[CurvePoint]) -> Result<FanStatus, String> {
    request(&format!("curve {}", format_curve(points))).await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnCurve {
    pub points: Vec<CurvePoint>,
    /// `false`: a copy of the normal curve, until the user saves one.
    pub saved: bool,
}

/// `Ok(None)`: this version of the service has no curves of the user's own.
pub async fn curve() -> Result<Option<OwnCurve>, String> {
    Ok(parse_curve(&exchange("curve").await?))
}

async fn exchange(request: &str) -> Result<String, String> {
    let talk = async {
        let mut stream = tokio::net::UnixStream::connect(SOCKET).await?;
        stream.write_all(request.as_bytes()).await?;
        let mut answer = String::new();
        stream.take(4096).read_to_string(&mut answer).await?;
        Ok::<_, std::io::Error>(answer)
    };
    // As long as the `fan` command waits: the service may be busy retrying a write.
    match tokio::time::timeout(Duration::from_secs(15), talk).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(e)) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            Err(t!("fans_service_stopped").to_string())
        }
        Ok(Err(e)) if e.kind() == ErrorKind::PermissionDenied => {
            Err(t!("fans_service_other_user").to_string())
        }
        Ok(Err(e)) => Err(t!("error_fans_service", error = e.to_string()).to_string()),
        Err(_) => Err(t!("error_fans_service", error = "timeout").to_string()),
    }
}

fn parse_status(answer: &str) -> Option<FanStatus> {
    let field = |name: &str| {
        answer
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .map(str::trim)
    };
    let mode = field("Mode:")?;
    let (mode, fault) = match mode.split_once(" (") {
        Some((mode, fault)) => (mode, Some(fault.trim_end_matches(')').to_string())),
        None => (mode, None),
    };
    Some(FanStatus {
        mode: mode.to_string(),
        fault,
        temperatures: field("Temp:").and_then(parse_temperatures),
        fans: field("Fans:").and_then(parse_fans),
    })
}

/// "CPU 51 °C, GPU 46 °C"
fn parse_temperatures(text: &str) -> Option<(i32, i32)> {
    let (cpu, gpu) = text.split_once(", ")?;
    let celsius = |part: &str, name: &str| {
        part.strip_prefix(name)?
            .strip_suffix("°C")?
            .trim()
            .parse()
            .ok()
    };
    Some((celsius(cpu, "CPU")?, celsius(gpu, "GPU")?))
}

/// "2986 and 2965 rpm, duty 27%, controlled by this curve"
fn parse_fans(text: &str) -> Option<FanSpeeds> {
    let (rpm, rest) = text.split_once(" rpm, duty ")?;
    let (duty, owner) = rest.split_once("%, controlled by ")?;
    Some(FanSpeeds {
        rpm: rpm
            .split(" and ")
            .map(|n| n.parse().ok())
            .collect::<Option<_>>()?,
        duty_percent: duty.parse().ok()?,
        controlled_by_service: owner != "ASUS",
    })
}

/// "48:22 50:25 …", and a second line as long as the curve is not saved.
fn parse_curve(answer: &str) -> Option<OwnCurve> {
    let mut lines = answer.lines();
    let points = lines
        .next()?
        .split_whitespace()
        .map(|point| {
            let (celsius, percent) = point.split_once(':')?;
            Some(CurvePoint {
                celsius: celsius.parse().ok()?,
                percent: percent.parse().ok()?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .filter(|points| (5..=6).contains(&points.len()))?;
    Some(OwnCurve {
        points,
        saved: lines.next().is_none(),
    })
}

fn format_curve(points: &[CurvePoint]) -> String {
    let points: Vec<_> = points
        .iter()
        .map(|p| format!("{}:{}", p.celsius, p.percent))
        .collect();
    points.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_real_answer() {
        let status = parse_status(
            "Mode:  normal\nTemp:  CPU 51 °C, GPU 46 °C\n\
             Fans:  2986 and 2965 rpm, duty 27%, controlled by this curve\n",
        )
        .unwrap();
        assert_eq!((status.mode.as_str(), status.fault), ("normal", None));
        assert_eq!(status.temperatures, Some((51, 46)));
        let fans = status.fans.unwrap();
        assert_eq!((fans.rpm, fans.duty_percent), (vec![2986, 2965], 27));
        assert!(fans.controlled_by_service);
    }

    #[test]
    fn reads_a_fault() {
        let status = parse_status(
            "Mode:  asus (A temperature sensor failed)\nTemp:  unreadable\nFans:  unreadable\n",
        )
        .unwrap();
        assert_eq!(status.mode, "asus");
        assert_eq!(status.fault.as_deref(), Some("A temperature sensor failed"));
        assert_eq!((status.temperatures, status.fans), (None, None));
    }

    #[test]
    fn a_refusal_is_not_a_status() {
        assert_eq!(
            parse_status("Refused: the last point must be 100%.\n"),
            None
        );
    }

    #[test]
    fn curve_round_trip() {
        let text = "48:22 50:25 60:32 68:45 80:80 85:100";
        let saved = parse_curve(&format!("{text}\n")).unwrap();
        assert_eq!((format_curve(&saved.points).as_str(), saved.saved), (text, true));
        let copy = parse_curve(&format!("{text}\nNot saved yet.\n")).unwrap();
        assert_eq!((copy.points, copy.saved), (saved.points, false));
        assert_eq!(parse_curve("Unknown word.\n"), None);
    }
}
