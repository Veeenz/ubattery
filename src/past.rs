//! How the battery was used while µBattery was closed, from the logs that macOS keeps.

use std::{
    collections::BTreeMap,
    ffi::{CStr, CString, c_char, c_void},
    fs,
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

use jiff::Timestamp;

use crate::{
    store::{Charge, KEEP_CHARGE_SECS},
    sys,
};

unsafe extern "C" {
    fn asl_open_path(path: *const c_char, options: u32) -> *mut c_void;
    fn asl_next(log: *mut c_void) -> *mut c_void;
    fn asl_get(message: *mut c_void, key: *const c_char) -> *const c_char;
    fn asl_release(object: *mut c_void);
}

/// macOS drops its logs after fourteen days: nothing is known about a longer gap.
const LOGGED_SECS: i64 = 13 * 86_400;

/// A moment that a log talks about. `None` is what the line does not say.
#[derive(Clone, Copy, Debug, Default)]
struct Point {
    at: i64,
    percent: Option<f64>,
    plugged: Option<bool>,
    awake: Option<bool>,
}

/// A message of the power log, with the fields needed here.
struct Entry<'a> {
    at: i64,
    domain: &'a str,
    text: &'a str,
    /// "AC", "BATT" or "Batt".
    source: Option<&'a str>,
    percent: Option<&'a str>,
}

/// The minutes since `last`, the last one already known; without it, all those macOS remembers.
pub fn read(last: Option<Charge>) -> Vec<Charge> {
    let now = Timestamp::now().as_second();
    let last = last.filter(|last| now - last.start < LOGGED_SECS);
    let mut points: Vec<Point> = last.into_iter().map(known).collect();
    let since = points
        .first()
        .map_or(now - KEEP_CHARGE_SECS, |point| point.at);
    // One file a day: they are what `pmset -g log` prints, but it always reads them all.
    let mut seen = since;
    for file in written_since("/var/log/powermanagement", ".asl", since) {
        each_entry(&file, since, |entry| {
            add_entry(&mut points, &mut seen, entry)
        });
    }
    // The battery diary is undocumented: without it, the charge is known only when the Mac falls
    // asleep, wakes up or is plugged in, and in between it is assumed to change evenly.
    for file in written_since("/private/var/db/Battery/BDC", ".csv", since) {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("BDC_SBC") {
            let diary = from_diary(&fs::read_to_string(&file).unwrap_or_default());
            points.extend(diary.into_iter().filter(|point| point.at >= since));
        }
    }
    let percent = sys::battery().map(|battery| battery.percent);
    add_now(&mut points, seen, now, percent);
    awake_minutes(points, now)
}

/// How the Mac was in a minute already measured. It starts again from the beginning of that
/// minute, because the Mac may have fallen asleep before the end.
fn known(minute: Charge) -> Point {
    Point {
        at: minute.start,
        percent: Some(minute.percent),
        plugged: Some(minute.plugged),
        awake: Some(minute.secs > 0.),
    }
}

/// The files of a folder touched after `since`. The date is in the name: they come out in order.
fn written_since(folder: &str, extension: &str, since: i64) -> Vec<PathBuf> {
    let since = UNIX_EPOCH + Duration::from_secs(since.max(0) as u64);
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = files
        .filter(|file| {
            let touched = file.metadata().and_then(|data| data.modified());
            touched.is_ok_and(|touched| touched >= since)
        })
        .map(|file| file.path())
        .filter(|path| path.to_string_lossy().ends_with(extension))
        .collect();
    paths.sort();
    paths
}

/// Hands `read` the messages of a file written from `since` on.
fn each_entry(file: &Path, since: i64, mut read: impl FnMut(Entry)) {
    let Ok(file) = CString::new(file.as_os_str().as_bytes()) else {
        return;
    };
    // SAFETY: the texts belong to the message, and are only read before it is released.
    unsafe {
        let log = asl_open_path(file.as_ptr(), 0);
        if log.is_null() {
            return;
        }
        loop {
            let message = asl_next(log);
            if message.is_null() {
                break;
            }
            let get = |key: &CStr| {
                let value = asl_get(message, key.as_ptr());
                (!value.is_null()).then(|| CStr::from_ptr(value).to_str().ok())?
            };
            let at = get(c"Time").and_then(|at| at.parse().ok());
            if let Some(at) = at.filter(|at| *at >= since) {
                read(Entry {
                    at,
                    domain: get(c"com.apple.iokit.domain").unwrap_or_default(),
                    text: get(c"Message").unwrap_or_default(),
                    source: get(c"powersource"),
                    percent: get(c"batterypercentage"),
                });
            }
            asl_release(message);
        }
        asl_release(log);
    }
}

/// `seen` is the time of the last message read.
fn add_entry(points: &mut Vec<Point>, seen: &mut i64, entry: Entry) {
    let at = entry.at;
    // The Mac has just been turned on: it was off since the last line written. Or lines are missing:
    // while it is awake the logs never stay silent this long.
    if entry.domain == "Start" || at - *seen > 3_600 {
        points.push(Point {
            at: *seen,
            awake: Some(false),
            ..Default::default()
        });
    }
    let awake = match entry.domain {
        "Start" | "Wake" => Some(true),
        // In a dark wake the display stays off: it is not time in use.
        "Sleep" | "DarkWake" => Some(false),
        _ => None,
    };
    *seen = at;
    // The periodic summaries say it only in the text: "Summary- [System: …] Using AC(Charge: 38)".
    let in_text = || {
        let (_, power) = entry.text.rsplit_once("Using ")?;
        power.strip_suffix(')')?.split_once("(Charge: ")
    };
    let power = entry.source.zip(entry.percent).or_else(in_text);
    if awake.is_some() || power.is_some() {
        points.push(Point {
            at,
            percent: power.and_then(|(_, percent)| percent.parse().ok()),
            plugged: power.map(|(source, _)| source.starts_with("AC")),
            awake,
        });
    }
}

/// Ends the list with the present. `seen` is the time of the last message read.
fn add_now(points: &mut Vec<Point>, seen: i64, now: i64, percent: Option<f64>) {
    // While the Mac is awake the logs never stay silent this long: the clock was moved ahead.
    if now - seen > 3_600 {
        points.push(Point {
            at: seen,
            awake: Some(false),
            ..Default::default()
        });
    }
    points.push(Point {
        at: now,
        percent,
        ..Default::default()
    });
}

fn time(text: &str) -> Option<i64> {
    let time = Timestamp::strptime("%Y-%m-%d %H:%M:%S %z", text);
    Some(time.ok()?.as_second())
}

/// The CSV with the charge every five minutes, if it changed. Its times are UTC.
fn from_diary(csv: &str) -> Vec<Point> {
    let mut lines = csv.lines().map(|line| line.split(',').collect::<Vec<_>>());
    let titles = lines.next().unwrap_or_default();
    let column = |name| titles.iter().position(|title| *title == name);
    let (Some(at), Some(percent)) = (column("TimeStamp"), column("CurrentCapacity")) else {
        return Vec::new();
    };
    let point = |cells: Vec<&str>| {
        Some(Point {
            at: time(&format!("{} +0000", cells.get(at)?))?,
            percent: Some(cells.get(percent)?.parse().ok()?),
            ..Default::default()
        })
    };
    lines.filter_map(point).collect()
}

/// What comes after `now` was written while the clock was wrong.
fn awake_minutes(mut points: Vec<Point>, now: i64) -> Vec<Charge> {
    points.retain(|point| point.at <= now);
    points.sort_by_key(|point| point.at);
    let mut minutes: BTreeMap<i64, Charge> = BTreeMap::new();
    let (mut awake, mut plugged, mut percent, mut begin) = (false, false, None, 0);
    for point in points {
        let state = (
            point.awake.unwrap_or(awake),
            point.plugged.unwrap_or(plugged),
        );
        if point.percent.is_none() && state == (awake, plugged) {
            continue; // It says nothing new.
        }
        let end = point.at;
        if let Some(before) = percent.filter(|_| awake && end > begin) {
            let after = point.percent.unwrap_or(before);
            for start in (begin.div_euclid(60) * 60..end).step_by(60) {
                let along = (start.max(begin) - begin) as f64 / (end - begin) as f64;
                let secs = minutes.get(&start).map_or(0., |minute| minute.secs);
                minutes.insert(
                    start,
                    Charge {
                        start,
                        secs: secs + (end.min(start + 60) - begin.max(start)) as f64,
                        percent: before + (after - before) * along,
                        plugged,
                        charging: plugged && after > before,
                    },
                );
            }
        }
        (awake, plugged) = state;
        percent = point.percent.or(percent);
        begin = end;
        // It charges while it sleeps too: no time in use, but it is the last charge.
        if let (false, Some(true), Some(percent)) = (awake, point.plugged, point.percent) {
            let start = end.div_euclid(60) * 60;
            minutes.entry(start).or_insert(Charge {
                start,
                secs: 0.,
                percent,
                plugged,
                charging: false,
            });
        }
    }
    minutes.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Time, subject, text, power source and charge.
    const LOG: &str = "\
2026-12-24 07:00:00 +0100|Assertions|Summary- [System: PrevIdle] Using Batt(Charge: 90)||
2026-12-24 08:00:00 +0100|Wake|Wake from Deep Idle [CDNVA] : due to lid|BATT|50
2026-12-24 08:00:30 +0100|ClientWakeRequests|[process=dasd request=SleepService deltaSecs=900]||
2026-12-24 08:10:00 +0100|Assertions|[System: DeclUser] Using the lid||
2026-12-24 08:20:00 +0100|Assertions|Summary- [System: DeclUser kDisp] Using Batt(Charge: 4||
2026-12-24 08:30:00 +0100|Assertions|Summary- [System: DeclUser] Using AC(Charge: 38)||
2026-12-24 09:30:00 +0100|Sleep|Entering Sleep state due to 'Clamshell Sleep'|AC|80
2026-12-24 09:45:00 +0100|DarkWake|DarkWake from Deep Idle [CDNP] : due to rtc|AC|80
2026-12-24 10:00:00 +0100|Wake|DarkWake to FullWake from Deep Idle [CDNVAP]|AC|80
2026-12-24 10:05:00 +0100|Assertions|Summary- [System: DeclUser] Using Batt(Charge: 80)||
2026-12-24 12:00:00 +0100|Start|powerd process is started||";
    // At 9:00 it was already at 80%: without the diary it would seem to charge until 9:30.
    // When the Mac is turned on, the diary writes a minute before the log.
    const DIARY: &str = "\
TimeStamp,PresentDOD0,CurrentCapacity,IsCharging
2026-12-24 08:00:00,20,80,1
2026-12-24 10:59:00,20,75,0
2026-12-24 08:59";

    fn from_log(last: Option<Charge>, log: &str) -> Vec<Point> {
        let mut points: Vec<Point> = last.into_iter().map(known).collect();
        let mut seen = points.first().map_or(0, |point| point.at);
        for line in log.lines() {
            let cells: Vec<&str> = line.split('|').collect();
            let filled = |ix: usize| Some(cells[ix]).filter(|cell| !cell.is_empty());
            let entry = Entry {
                at: time(cells[0]).unwrap(),
                domain: cells[1],
                text: cells[2],
                source: filled(3),
                percent: filled(4),
            };
            add_entry(&mut points, &mut seen, entry);
        }
        points
    }

    #[test]
    fn the_past_is_rebuilt_from_both_logs() {
        let points = [from_log(None, LOG), from_diary(DIARY)].concat();
        let minutes = awake_minutes(points, 1_798_200_000);
        let secs = |of: &dyn Fn(&Charge) -> bool| -> f64 {
            minutes
                .iter()
                .filter(|minute| of(minute))
                .map(|minute| minute.secs)
                .sum::<f64>()
                / 60.
        };
        assert_eq!(
            secs(&|m| !m.plugged),
            30.,
            "awake on battery, without the stretch before it was turned off"
        );
        assert_eq!(secs(&|m| m.charging), 30.);
        assert_eq!(secs(&|m| m.plugged && !m.charging), 35.);
        // From 50 to 38 in half an hour: below 40% in the last five minutes.
        assert_eq!(secs(&|m| !m.plugged && m.percent < 40.), 4.);
        assert_eq!(minutes[0].start, 1_798_095_600, "8:00 in Rome");
    }

    #[test]
    fn a_long_silence_is_not_time_awake() {
        let last = Charge {
            start: 600_000,
            secs: 60.,
            percent: 50.,
            plugged: false,
            charging: false,
        };
        let awake_for = |silence| -> f64 {
            let mut points = vec![known(last)];
            add_now(&mut points, last.start, last.start + silence, Some(49.));
            let minutes = awake_minutes(points, last.start + silence);
            minutes.iter().map(|minute| minute.secs).sum()
        };
        assert_eq!(awake_for(600), 600.);
        assert_eq!(awake_for(5 * 86_400), 0.);
    }

    #[test]
    fn the_past_goes_on_from_the_last_known_minute() {
        let last = Charge {
            start: 1_798_095_600, // 8:00 in Rome
            secs: 60.,
            percent: 50.,
            plugged: false,
            charging: false,
        };
        let until = |now, log| -> Vec<(i64, f64)> {
            let minutes = awake_minutes(from_log(Some(last), log), now);
            assert!(minutes.iter().all(|minute| !minute.plugged));
            let told = |minute: &Charge| ((minute.start - last.start) / 60, minute.percent);
            minutes.iter().map(told).collect()
        };
        let told = |log| until(last.start + 86_400, log);
        let asleep = "2026-12-24 08:04:00 +0100|Sleep|Entering Sleep state|BATT|47";
        assert_eq!(told(asleep), [(0, 50.), (1, 49.25), (2, 48.5), (3, 47.75)]);
        // Asleep before the last minute was over: sleep is not time in use.
        let at_once = "\
2026-12-24 08:00:40 +0100|Sleep|Entering Sleep state|BATT|50
2026-12-24 08:10:00 +0100|DarkWake|DarkWake from Deep Idle|BATT|50";
        assert_eq!(told(at_once), [(0, 50.)]);
        // Hours of the log are missing: nobody knows whether it was in use.
        let late = "2026-12-24 20:00:00 +0100|Sleep|Entering Sleep state|BATT|40";
        assert_eq!(told(late), []);
        // Turned off right after the last minute: until it is turned on, it is not time in use.
        let off = "\
2026-12-24 09:00:00 +0100|Start|powerd process is started||
2026-12-24 09:00:00 +0100|Wake|Wake from Deep Idle|BATT|40
2026-12-24 09:02:00 +0100|Sleep|Entering Sleep state|BATT|40";
        assert_eq!(told(off), [(60, 40.), (61, 40.)]);
        assert_eq!(
            until(last.start + 3_600, off),
            [],
            "written by a wrong clock"
        );
    }

    #[test]
    fn it_charges_while_asleep_too() {
        let night = "\
2026-12-24 01:00:00 +0100|Wake|Wake from Deep Idle [CDNVA] : due to lid|AC|35
2026-12-24 01:01:00 +0100|Sleep|Entering Sleep state due to 'Clamshell Sleep'|AC|35
2026-12-24 06:45:00 +0100|DarkWake|DarkWake from Deep Idle [CDNP] : due to rtc|AC|100
2026-12-24 07:30:00 +0100|Wake|Wake from Deep Idle [CDNVA] : due to lid|BATT|99";
        let minutes = awake_minutes(from_log(None, night), 1_798_200_000);
        let last = minutes.iter().rfind(|minute| minute.plugged).unwrap();
        assert_eq!((last.percent, last.secs), (100., 0.));
    }

    #[test]
    fn a_dark_wake_does_not_go_on_as_time_awake() {
        let last = Charge {
            start: 600_000,
            secs: 0.,
            percent: 50.,
            plugged: true,
            charging: true,
        };
        let points = vec![
            known(last),
            Point {
                at: last.start + 600,
                percent: Some(60.),
                ..Default::default()
            },
        ];
        let minutes = awake_minutes(points, last.start + 600);
        assert_eq!(minutes.iter().map(|minute| minute.secs).sum::<f64>(), 0.);
    }
}
