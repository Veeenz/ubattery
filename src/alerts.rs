//! Alerts for when the battery drains unnoticed: an app that uses a lot, or a Mac that stays awake
//! with the display off.

use std::{borrow::Cow, collections::HashSet, mem};

use gpui_kit::{App, SystemNotification};
use objc2_foundation::{NSUserDefaults, ns_string};
use rust_i18n::t;

use crate::{
    dashboard::keepers,
    engine::{Keeper, Report, Row},
    format,
    sys::Battery,
};

/// An app uses a lot if by itself it takes these watts and this share of what the Mac uses.
const HEAVY_WATTS: f64 = 2.;
const HEAVY_SHARE: f64 = 0.2;
/// How many measured seconds are needed, out of the five minutes it looks at.
const ENOUGH_SECS: f64 = 240.;
/// How many seconds after being unplugged those five minutes are all on battery.
const SETTLED_SECS: i64 = 300;
/// How many seconds before saying again that the Mac is awake with the display off.
const DARK_SECS: i64 = 15 * 60;
/// Two readings are at most ten seconds apart: if more went by, the Mac was asleep.
const LONGEST_GAP: i64 = 60;

pub fn are_on() -> bool {
    NSUserDefaults::standardUserDefaults().boolForKey(ns_string!("alerts"))
}

// shortcut: the check mark stays on even if macOS has been told not to show our notifications, read
// the permission from macOS when GPUI can ask for it.
pub fn toggle(cx: &mut App) {
    let on = !are_on();
    NSUserDefaults::standardUserDefaults().setBool_forKey(on, ns_string!("alerts"));
    if on {
        // Sending one right away makes macOS ask for permission now, not at the first real alert.
        cx.show_system_notification(SystemNotification {
            tag: "alerts".into(),
            title: t!("Alerts are on").into(),
            body: t!(
                "On battery, µBattery tells you when an app uses a lot of energy or the Mac stays \
                 awake with the display off."
            )
            .into(),
            actions: Vec::new(),
        });
    }
}

/// The Mac awake with the display off.
struct Dark {
    since: i64,
    told: i64,
    joules: f64,
}

/// What has already been said since the Mac was unplugged.
#[derive(Default)]
pub struct Alerts {
    /// When the Mac was unplugged, or µBattery opened.
    since: Option<i64>,
    heavy: HashSet<u32>,
    dark: Option<Dark>,
    last: i64,
}

impl Alerts {
    /// To be called at every reading, with the report of the last five minutes.
    pub fn check(&mut self, report: &Report, display_is_asleep: bool) -> Vec<SystemNotification> {
        let Some(battery) = report.battery.filter(|battery| !battery.plugged) else {
            *self = Self::default();
            return Vec::new();
        };
        let gap = report.at - mem::replace(&mut self.last, report.at);
        if !display_is_asleep || gap > LONGEST_GAP {
            self.dark = None;
        }
        let since = *self.since.get_or_insert(report.at);
        let settled = report.at - since >= SETTLED_SECS;
        let heavy = settled.then(|| self.heavy_app(report, battery)).flatten();
        let awake = display_is_asleep.then(|| self.awake_in_the_dark(report, battery, gap));
        heavy.into_iter().chain(awake.flatten()).collect()
    }

    fn heavy_app(&mut self, report: &Report, battery: Battery) -> Option<SystemNotification> {
        let total = report.total();
        let told = &self.heavy;
        let blame =
            |row: &&Row| row.live.is_some() && !row.app.is_service() && !told.contains(&row.app.id);
        let rows = report.rows.iter().filter(blame);
        let row = rows.max_by(|a, b| a.energy.total().total_cmp(&b.energy.total()))?;
        let (watts, mac) = (row.energy.total() / total.secs, total.system / total.secs);
        if total.secs < ENOUGH_SECS || watts < HEAVY_WATTS || watts < mac * HEAVY_SHARE {
            return None;
        }
        self.heavy.insert(row.app.id);
        // A Mac that is on never uses less than 1 W: this way the gain is never exaggerated.
        let gain = battery.remaining_wh / (mac - watts).max(1.) - battery.remaining_wh / mac;
        Some(notification(
            row.app.id.to_string(),
            t!("%{app} is using a lot of energy", app = row.app.name),
            t!(
                "%{watts} in the last 5 minutes, %{share} of the Mac's total. Without it, the \
                 battery would last about %{time} longer.",
                watts = format::watts(watts),
                share = format::percent(watts / mac, 0),
                time = format::duration(gain * 3_600.),
            ),
        ))
    }

    fn awake_in_the_dark(
        &mut self,
        report: &Report,
        battery: Battery,
        gap: i64,
    ) -> Option<SystemNotification> {
        // What plays sound with the display off usually has someone listening.
        let blame = |keeper: &&Keeper| !keeper.audio && !keeper.app.is_service();
        let Some(keeper) = report.awake.iter().find(blame) else {
            self.dark = None;
            return None;
        };
        let at = report.at;
        let dark = self.dark.get_or_insert(Dark {
            since: at,
            told: at,
            joules: 0.,
        });
        if at > dark.since {
            dark.joules += report.now.system * gap as f64;
        }
        if at - dark.told < DARK_SECS {
            return None;
        }
        dark.told = at;
        Some(notification(
            format!("{} awake", keeper.app.id),
            t!("The Mac is not going to sleep"),
            t!(
                "%{keepers}. In %{time} with the display off, the Mac used %{energy}, %{share} of a \
                 full charge.",
                keepers = keepers(report),
                time = format::duration((at - dark.since) as f64),
                energy = format::energy(dark.joules),
                share = format::percent(dark.joules / 3_600. / battery.full_wh, 1),
            ),
        ))
    }
}

/// The app an alert is about, from its tag. An alert takes the place of the last one with the same
/// tag, so the two kinds have different ones.
pub fn app_of(tag: &str) -> Option<u32> {
    tag.split(' ').next()?.parse().ok()
}

fn notification(
    tag: String,
    title: Cow<'static, str>,
    body: Cow<'static, str>,
) -> SystemNotification {
    SystemNotification {
        tag: tag.into(),
        title: title.into(),
        body: body.into(),
        actions: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use jiff::tz::Offset;

    use super::*;
    use crate::{
        engine::{self, Live, Period, Query},
        store::{Bucket, Habits},
        sys::Energy,
    };

    fn app(id: u32, key: &str) -> Arc<engine::App> {
        Arc::new(engine::App {
            id,
            key: key.into(),
            name: key.rsplit('/').next().unwrap().replace(".app", ""),
        })
    }

    /// Five minutes at 9 W, with these apps open and their watts.
    fn on_battery(at: i64, apps: &[(&Arc<engine::App>, f64)]) -> Report {
        let rows = apps.iter().map(|(app, watts)| Row {
            app: Arc::clone(app),
            energy: Energy {
                cpu: watts * 300.,
                ..Default::default()
            },
            live: Some(Live::default()),
        });
        Report {
            query: Query {
                period: Period::FiveMinutes,
                app: None,
            },
            at,
            battery: Some(Battery {
                remaining_wh: 27.,
                full_wh: 75.,
                ..Default::default()
            }),
            habits: Habits::default(),
            now: Bucket {
                system: 9.,
                ..Default::default()
            },
            recent_watts: Some(9.),
            awake: Vec::new(),
            window: None,
            offset: Offset::UTC,
            buckets: vec![Bucket {
                secs: 300.,
                system: 2_700.,
                ..Default::default()
            }],
            rows: rows.collect(),
            detail: None,
            problem: None,
        }
    }

    #[test]
    fn a_heavy_app_is_told_once_per_discharge() {
        let game = app(7, "/Applications/Game.app");
        let editor = app(8, "/Applications/Editor.app");
        let screen = app(9, "/System/Library/WindowServer");
        let mut alerts = Alerts::default();
        let mut report = on_battery(0, &[(&screen, 5.), (&game, 3.), (&editor, 1.9)]);
        let mut check = |report: &mut Report, at: i64| {
            report.at = at;
            alerts.check(report, false)
        };
        for at in [0, 290] {
            let told = check(&mut report, at);
            assert!(told.is_empty(), "some of it was with the power adapter");
        }
        let mut short = report.clone();
        short.buckets[0].secs = 60.;
        assert!(check(&mut short, 300).is_empty(), "too little measured");
        let told = check(&mut report, 300);
        assert_eq!(told.len(), 1);
        assert_eq!(
            (&*told[0].tag, &*told[0].title),
            ("7", "Game is using a lot of energy")
        );
        assert_eq!(
            &*told[0].body,
            "3.00 W in the last 5 minutes, 33% of the Mac's total. Without it, the battery would \
             last about 1 h 30 min longer."
        );
        assert!(check(&mut report, 900).is_empty(), "already said");

        let mut plugged = report.clone();
        plugged.battery.as_mut().unwrap().plugged = true;
        assert!(check(&mut plugged, 910).is_empty());
        assert!(check(&mut report, 920).is_empty(), "just unplugged");
        assert_eq!(check(&mut report, 1_220).len(), 1, "another discharge");
    }

    #[test]
    fn a_mac_awake_in_the_dark_is_told_every_quarter_of_an_hour() {
        let keeper = |app, audio| Keeper {
            app,
            processes: Vec::new(),
            audio,
            display: false,
            since: -3_600,
        };
        let terminal = app(3, "/Applications/Terminal.app");
        let music = app(4, "/Applications/Music.app");
        let mut report = on_battery(0, &[]);
        let mut alerts = Alerts::default();
        // Ten minutes, two minutes of sleep, then half an hour.
        let mut run = |report: &mut Report, from: i64, secs: i64| {
            let ticks = (from..=from + secs).step_by(10);
            ticks
                .flat_map(|at| {
                    report.at = at;
                    alerts.check(report, true)
                })
                .collect::<Vec<_>>()
        };
        report.awake = vec![keeper(music, true)];
        assert!(
            run(&mut report, 0, 1_800).is_empty(),
            "someone is listening"
        );
        report.awake.push(keeper(terminal, false));
        assert!(run(&mut report, 1_810, 600).is_empty(), "still too early");
        let told = run(&mut report, 2_530, 1_800);
        assert_eq!(told.len(), 2, "it starts again after a sleep");
        assert_eq!(
            (&*told[1].tag, &*told[1].body),
            (
                "3 awake",
                "Keeping the Mac awake: Music (audio) for 2 h 12 min, Terminal for 2 h 12 min. In \
                 30 min with the display off, the Mac used 4.50 Wh, 6.0% of a full charge."
            )
        );
        assert_eq!(app_of(&told[1].tag), Some(3));
        assert!(alerts.check(&report, false).is_empty(), "display on");
        assert!(alerts.dark.is_none());
    }
}
