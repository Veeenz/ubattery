//! The history on disk: for every minute, a row for the Mac and one for each app that used energy.

use std::{
    collections::HashMap,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use rusqlite::{Connection, ErrorCode, OptionalExtension as _, Result, params};

use crate::sys::Energy;

pub const KEEP_SECS: i64 = 8 * 86_400;
/// The charge alone takes little room, and the monthly figures need it.
pub const KEEP_CHARGE_SECS: i64 = 31 * 86_400;
pub const HABIT_DAYS: i64 = 30;
/// How long to wait for another copy to let go of the history: an answer with the app closed takes
/// under 1 s.
const PATIENCE: Duration = Duration::from_secs(5);

/// A stretch of time split into equal buckets. Instants are Unix seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub start: i64,
    pub step: i64,
    /// The last bucket can be shorter than the others.
    pub end: i64,
}

impl Window {
    pub fn count(&self) -> usize {
        ((self.end - self.start) as u64).div_ceil(self.step as u64) as usize
    }
}

/// What the Mac used in a bucket of time, in joules.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bucket {
    /// Seconds really measured: fewer if the Mac was asleep or µBattery was closed.
    pub secs: f64,
    /// The whole Mac: `display`, `apps` and what nothing measures.
    pub system: f64,
    pub display: f64,
    pub apps: Energy,
}

impl Bucket {
    pub fn scale(self, k: f64) -> Self {
        Self {
            secs: self.secs * k,
            system: self.system * k,
            display: self.display * k,
            apps: self.apps.scale(k),
        }
    }
}

impl std::ops::AddAssign for Bucket {
    fn add_assign(&mut self, other: Self) {
        self.secs += other.secs;
        self.system += other.system;
        self.display += other.display;
        self.apps += other.apps;
    }
}

/// A minute with the Mac awake, as the battery sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Charge {
    pub start: i64,
    pub secs: f64,
    pub percent: f64,
    pub plugged: bool,
    pub charging: bool,
}

/// Seconds with the Mac awake, split in two ways.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AwakeTime {
    /// With the charge below 40%, from 40 to 80%, above 80%.
    pub levels: [f64; 3],
    /// On battery, charging, plugged in without charging.
    pub states: [f64; 3],
}

impl std::ops::AddAssign for AwakeTime {
    fn add_assign(&mut self, other: Self) {
        for ix in 0..3 {
            self.levels[ix] += other.levels[ix];
            self.states[ix] += other.states[ix];
        }
    }
}

/// How the battery is used.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Habits {
    pub today: AwakeTime,
    /// The last `HABIT_DAYS` days, today included.
    pub month: AwakeTime,
    /// How many of those days have gone by since the first one with any data.
    pub days: f64,
    /// The last minute plugged in, with the charge it had.
    pub last_charge: Option<(i64, f64)>,
    /// Percentage points lost in a second of use on battery. `None` if it was used too little.
    pub drain: Option<f64>,
}

pub struct Minute {
    pub start: i64,
    pub total: Bucket,
    /// Seconds in use: dark wakes are only in the total.
    pub used: f64,
    pub percent: f64,
    pub plugged: bool,
    pub charging: bool,
    pub apps: HashMap<u32, Energy>,
}

/// What the charge tells about a stretch of time.
#[derive(Clone, Copy, Default)]
struct Span {
    first: Option<i64>,
    time: AwakeTime,
    /// Percentage points lost on battery, and in how many seconds.
    lost: f64,
    lost_secs: f64,
}

pub struct Store {
    db: Connection,
    /// Today's midnight and the figures of the days before it, which no longer change.
    before: Option<(i64, Span)>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let start = Instant::now();
        loop {
            let db = Connection::open(path)?;
            // Not `busy_timeout()`: it needs a function that the SQLite of macOS 15 does not have, and
            // without it the app does not even open there.
            db.pragma_update(None, "busy_timeout", 0)?;
            match Self::prepare(db) {
                // Waiting with the file open would block the other copy: let go and try again.
                Err(error)
                    if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                        && start.elapsed() < PATIENCE =>
                {
                    thread::sleep(Duration::from_millis(20))
                }
                done => return done,
            }
        }
    }

    /// For a question: what is added from here on goes away when the history is closed.
    pub fn without_saving(self) -> Result<Self> {
        self.db.execute_batch("BEGIN")?;
        Ok(self)
    }

    pub fn in_memory() -> Self {
        Self::prepare(Connection::open_in_memory().unwrap()).expect("SQLite in memory")
    }

    fn prepare(db: Connection) -> Result<Self> {
        // Exclusive lock: two copies of µBattery would count everything twice.
        db.execute_batch(
            "PRAGMA locking_mode = EXCLUSIVE;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS app(
                 id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS power(
                 t INTEGER PRIMARY KEY,
                 secs REAL NOT NULL, system REAL NOT NULL, display REAL NOT NULL,
                 cpu REAL NOT NULL, gpu REAL NOT NULL, ane REAL NOT NULL,
                 percent REAL NOT NULL, plugged INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS usage(
                 t INTEGER NOT NULL, app INTEGER NOT NULL,
                 cpu REAL NOT NULL, gpu REAL NOT NULL, ane REAL NOT NULL,
                 PRIMARY KEY(t, app)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS charge(
                 t INTEGER PRIMARY KEY, secs REAL NOT NULL, percent REAL NOT NULL,
                 plugged INTEGER NOT NULL, charging INTEGER NOT NULL);",
        )?;
        Ok(Self { db, before: None })
    }

    /// All the apps seen so far: id, key, name.
    pub fn apps(&self) -> Result<Vec<(u32, String, String)>> {
        self.db
            .prepare("SELECT id, key, name FROM app")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect()
    }

    pub fn add_app(&self, key: &str, name: &str) -> Result<u32> {
        self.db
            .prepare_cached(
                "INSERT INTO app(key, name) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET name = excluded.name RETURNING id",
            )?
            .query_row([key, name], |row| row.get(0))
    }

    /// Adds the minutes to those already saved and drops the ones that are too old.
    pub fn add(&mut self, minutes: &[Minute]) -> Result<()> {
        self.forget(minutes.first().map(|minute| minute.start));
        let tx = self.db.savepoint()?;
        for minute in minutes {
            let Bucket {
                secs,
                system,
                display,
                apps,
            } = minute.total;
            tx.prepare_cached(
                "INSERT INTO power VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(t) DO UPDATE SET
                     secs = secs + excluded.secs, system = system + excluded.system,
                     display = display + excluded.display,
                     cpu = cpu + excluded.cpu, gpu = gpu + excluded.gpu, ane = ane + excluded.ane,
                     percent = excluded.percent, plugged = excluded.plugged",
            )?
            .execute(params![
                minute.start,
                secs,
                system,
                display,
                apps.cpu,
                apps.gpu,
                apps.ane,
                minute.percent,
                minute.plugged
            ])?;
            tx.prepare_cached(
                // Part of the same minute may have come already from the logs of macOS.
                "INSERT INTO charge VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(t) DO UPDATE SET
                     secs = MIN(60, secs + excluded.secs), percent = excluded.percent,
                     plugged = excluded.plugged, charging = excluded.charging",
            )?
            .execute(params![
                minute.start,
                minute.used,
                minute.percent,
                minute.plugged,
                minute.charging
            ])?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO usage VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(t, app) DO UPDATE SET
                     cpu = cpu + excluded.cpu, gpu = gpu + excluded.gpu, ane = ane + excluded.ane",
            )?;
            for (app, energy) in &minute.apps {
                insert.execute(params![
                    minute.start,
                    app,
                    energy.cpu,
                    energy.gpu,
                    energy.ane
                ])?;
            }
        }
        // A clock set ahead by mistake would make everything look too old: the age is counted from
        // the last minute saved at least a day before this one, so a new time is believed after a day.
        // And at most an hour goes at every save: a clock set ahead twice would take it all at once.
        if let Some(last) = minutes.last() {
            for (table, keep) in [
                ("power", KEEP_SECS),
                ("usage", KEEP_SECS),
                ("charge", KEEP_CHARGE_SECS),
            ] {
                tx.execute(
                    &format!(
                        "DELETE FROM {table}
                         WHERE t < MIN((SELECT MAX(t) FROM power WHERE t <= ?1 - 86400) - ?2,
                                       (SELECT MIN(t) FROM {table}) + 3600)"
                    ),
                    [last.start, keep - 86_400],
                )?;
            }
        }
        tx.commit()
    }

    /// A disk that cannot be written, and then can again.
    #[cfg(test)]
    pub fn write_protect(&self, on: bool) {
        self.db.pragma_update(None, "query_only", on).unwrap();
    }

    /// Adds the rebuilt minutes; those measured by µBattery stay as they are.
    pub fn add_past(&mut self, minutes: &[Charge]) -> Result<()> {
        self.forget(minutes.first().map(|minute| minute.start));
        let tx = self.db.savepoint()?;
        for minute in minutes {
            let Charge {
                start,
                secs,
                percent,
                plugged,
                charging,
            } = minute;
            tx.prepare_cached("INSERT OR IGNORE INTO charge VALUES (?1, ?2, ?3, ?4, ?5)")?
                .execute(params![start, secs, percent, plugged, charging])?;
        }
        // As many old minutes go as new ones come: the hour that goes at every save is not enough
        // for people who open µBattery for a few minutes a day.
        if let Some(last) = minutes.last() {
            tx.execute(
                "DELETE FROM charge
                 WHERE t < (SELECT MAX(t) FROM power WHERE t <= ?1 - 86400) - ?2
                     AND t IN (SELECT t FROM charge ORDER BY t LIMIT ?3)",
                [last.start, KEEP_CHARGE_SECS - 86_400, minutes.len() as i64],
            )?;
        }
        tx.commit()
    }

    /// The figures of the past days are worked out again if one of their minutes changes.
    fn forget(&mut self, changed: Option<i64>) {
        self.before = self
            .before
            .filter(|(today, _)| changed.is_none_or(|changed| changed >= *today));
    }

    // Minutes in the future were written while the clock was wrong. They stay on disk, because the
    // wrong clock may be the one of now, but no answer about today can start from them.

    /// The last minute with a known charge.
    pub fn last_charge(&self) -> Result<Option<Charge>> {
        self.db
            .prepare_cached("SELECT * FROM charge WHERE t <= unixepoch() ORDER BY t DESC LIMIT 1")?
            .query_row([], |row| {
                Ok(Charge {
                    start: row.get(0)?,
                    secs: row.get(1)?,
                    percent: row.get(2)?,
                    plugged: row.get(3)?,
                    charging: row.get(4)?,
                })
            })
            .optional()
    }

    /// `today` is the midnight that today started with.
    pub fn habits(&mut self, today: i64) -> Result<Habits> {
        let before = match self.before.filter(|(midnight, _)| *midnight == today) {
            Some((_, before)) => before,
            None => self.span(today - (HABIT_DAYS - 1) * 86_400, today)?,
        };
        self.before = Some((today, before));
        let now = self.span(today, i64::MAX)?;
        let last_charge = self
            .db
            .prepare_cached(
                "SELECT t, percent FROM charge
                 WHERE plugged AND t <= unixepoch() ORDER BY t DESC LIMIT 1",
            )?
            .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let mut month = before.time;
        month += now.time;
        let days = before.first.or(now.first).map_or(1, |first| {
            1 + (today - first).max(0).unsigned_abs().div_ceil(86_400)
        });
        let lost_secs = before.lost_secs + now.lost_secs;
        Ok(Habits {
            today: now.time,
            month,
            days: days as f64,
            last_charge,
            drain: (lost_secs >= 3_600.).then(|| (before.lost + now.lost) / lost_secs),
        })
    }

    fn span(&self, start: i64, end: i64) -> Result<Span> {
        // `was` is the minute before, if the Mac was in use and on battery in both.
        self.db
            .prepare_cached(
                "SELECT MIN(charge.t),
                     TOTAL(charge.secs) FILTER (WHERE charge.percent < 40),
                     TOTAL(charge.secs) FILTER (WHERE charge.percent BETWEEN 40 AND 80),
                     TOTAL(charge.secs) FILTER (WHERE charge.percent > 80),
                     TOTAL(charge.secs) FILTER (WHERE NOT charge.plugged),
                     TOTAL(charge.secs) FILTER (WHERE charge.charging),
                     TOTAL(charge.secs) FILTER (WHERE charge.plugged AND NOT charge.charging),
                     TOTAL(was.percent - charge.percent),
                     TOTAL(charge.secs) FILTER (WHERE was.t IS NOT NULL)
                 FROM charge LEFT JOIN charge AS was
                     ON was.t = charge.t - 60 AND NOT was.plugged AND NOT charge.plugged
                     AND was.secs > 0 AND charge.secs > 0
                 WHERE charge.t >= ?1 AND charge.t < ?2 AND charge.t <= unixepoch()",
            )?
            .query_row([start, end], |row| {
                Ok(Span {
                    first: row.get(0)?,
                    time: AwakeTime {
                        levels: [row.get(1)?, row.get(2)?, row.get(3)?],
                        states: [row.get(4)?, row.get(5)?, row.get(6)?],
                    },
                    lost: row.get(7)?,
                    lost_secs: row.get(8)?,
                })
            })
    }

    pub fn buckets(&self, window: Window) -> Result<Vec<Bucket>> {
        let mut buckets = vec![Bucket::default(); window.count()];
        let mut query = self.db.prepare_cached(
            "SELECT (t - ?1) / ?2,
                 SUM(secs), SUM(system), SUM(display), SUM(cpu), SUM(gpu), SUM(ane)
             FROM power WHERE t >= ?1 AND t < ?3 GROUP BY 1",
        )?;
        let mut rows = query.query([window.start, window.step, window.end])?;
        while let Some(row) = rows.next()? {
            buckets[row.get::<_, i64>(0)? as usize] = Bucket {
                secs: row.get(1)?,
                system: row.get(2)?,
                display: row.get(3)?,
                apps: Energy {
                    cpu: row.get(4)?,
                    gpu: row.get(5)?,
                    ane: row.get(6)?,
                },
            };
        }
        Ok(buckets)
    }

    pub fn app_buckets(&self, window: Window, app: u32) -> Result<Vec<Energy>> {
        let mut buckets = vec![Energy::default(); window.count()];
        // From the Mac's minutes it jumps straight to the app's row, without scanning the others.
        let mut query = self.db.prepare_cached(
            "SELECT (power.t - ?1) / ?2, SUM(usage.cpu), SUM(usage.gpu), SUM(usage.ane)
             FROM power CROSS JOIN usage ON usage.t = power.t AND usage.app = ?4
             WHERE power.t >= ?1 AND power.t < ?3 GROUP BY 1",
        )?;
        let mut rows = query.query(params![window.start, window.step, window.end, app])?;
        while let Some(row) = rows.next()? {
            buckets[row.get::<_, i64>(0)? as usize] = Energy {
                cpu: row.get(1)?,
                gpu: row.get(2)?,
                ane: row.get(3)?,
            };
        }
        Ok(buckets)
    }

    pub fn energy_by_app(&self, window: Window) -> Result<HashMap<u32, Energy>> {
        let mut by_app: HashMap<u32, Energy> = HashMap::new();
        // The sums are done here: with GROUP BY, SQLite first sorts all the rows by app.
        let mut query = self
            .db
            .prepare_cached("SELECT app, cpu, gpu, ane FROM usage WHERE t >= ?1 AND t < ?2")?;
        let mut rows = query.query([window.start, window.end])?;
        while let Some(row) = rows.next()? {
            *by_app.entry(row.get(0)?).or_default() += Energy {
                cpu: row.get(1)?,
                gpu: row.get(2)?,
                ane: row.get(3)?,
            };
        }
        Ok(by_app)
    }

    /// The last stretch on battery, since the Mac was unplugged.
    /// `now` is the current minute with its charge, if the Mac is on battery right now.
    pub fn battery_session(&self, now: Option<(i64, f64)>) -> Result<Option<(i64, i64)>> {
        let mut session = now.map(|(minute, _)| (minute, minute + 60));
        let mut percent_after = now.map_or(0., |(_, percent)| percent);
        // If it is plugged in now, start from the last minute measured on battery. `charge` also
        // knows when the Mac was plugged in while µBattery was closed.
        let mut query = self.db.prepare_cached(
            "SELECT t, percent, plugged FROM charge
             WHERE t >= (SELECT MIN(t) FROM power) AND t <= IFNULL(?1,
                 (SELECT MAX(t) FROM power WHERE NOT plugged AND t <= unixepoch()))
             ORDER BY t DESC",
        )?;
        let mut rows = query.query([now.map(|(minute, _)| minute)])?;
        while let Some(row) = rows.next()? {
            let (minute, percent, plugged): (i64, f64, bool) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            if let Some((start, _)) = &mut session {
                // If the charge then went up, the Mac was plugged in, even if the logs do not say
                // so. By more than two points: the reading can wobble by one.
                if plugged || percent_after > percent + 2. {
                    break;
                }
                *start = minute;
            } else if !plugged {
                session = Some((minute, minute + 60));
            }
            percent_after = percent;
        }
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written while the clock was wrong.
    const YEAR_2100: i64 = 4_102_444_800;

    fn minute(start: i64, percent: f64, plugged: bool, app: u32, joules: f64) -> Minute {
        let energy = Energy {
            cpu: joules,
            ..Default::default()
        };
        Minute {
            start,
            total: Bucket {
                secs: 60.,
                system: joules * 2.,
                display: joules / 2.,
                apps: energy,
            },
            used: 60.,
            percent,
            plugged,
            charging: plugged,
            apps: HashMap::from([(app, energy)]),
        }
    }

    #[test]
    fn keeps_every_joule_and_drops_old_days() {
        let mut store = Store::in_memory();
        let app = store.add_app("/Applications/A.app", "A").unwrap();
        assert_eq!(store.add_app("/Applications/A.app", "A2").unwrap(), app);
        assert_eq!(
            store.apps().unwrap(),
            [(app, "/Applications/A.app".into(), "A2".into())]
        );

        store.add(&[minute(600, 50., false, app, 3.)]).unwrap();
        // Restarted within the same minute: it adds up, it does not overwrite.
        store
            .add(&[
                minute(600, 50., false, app, 4.),
                minute(720, 49., false, app, 5.),
            ])
            .unwrap();

        let window = Window {
            start: 600,
            step: 120,
            end: 840,
        };
        let buckets = store.buckets(window).unwrap();
        let Bucket {
            secs,
            system,
            display,
            apps,
        } = buckets[0];
        assert_eq!((secs, system, display, apps.cpu), (120., 14., 3.5, 7.));
        assert_eq!(buckets[1].apps.cpu, 5.);
        let of_app = store.app_buckets(window, app).unwrap();
        assert_eq!((of_app[0].cpu, of_app[1].cpu), (7., 5.));
        assert_eq!(store.energy_by_app(window).unwrap()[&app].cpu, 12.);

        store
            .add(&[
                minute(720 + KEEP_SECS - 86_400, 49., false, app, 1.),
                minute(720 + KEEP_SECS, 49., false, app, 1.),
            ])
            .unwrap();
        let all = Window {
            start: 0,
            step: 60,
            end: 1_200,
        };
        assert_eq!(
            store.energy_by_app(all).unwrap()[&app].cpu,
            5.,
            "minute 600 has expired"
        );
    }

    #[test]
    fn a_wrong_clock_does_not_empty_the_history() {
        let mut store = Store::in_memory();
        let mut left = |start| {
            store.add(&[minute(start, 50., false, 1, 3.)]).unwrap();
            let first = Window {
                start: 600,
                step: 60,
                end: 660,
            };
            (
                store.energy_by_app(first).unwrap().len(),
                store.last_charge(),
            )
        };
        assert_eq!(left(600).0, 1);
        assert_eq!(left(YEAR_2100).0, 1, "it may be a mistake");
        let (rows, last) = left(YEAR_2100 + 86_340);
        assert_eq!((rows, last.unwrap().unwrap().start), (1, 600));
        assert_eq!(left(YEAR_2100 + 86_400).0, 0, "after a day it is not");
    }

    #[test]
    fn old_days_go_only_when_a_later_day_confirms_the_time() {
        let left = |days: &[i64]| {
            let mut store = Store::in_memory();
            for day in days {
                let minute = minute(600 + day * 86_400, 50., false, 1, 3.);
                store.add(&[minute]).unwrap();
            }
            let all = Window {
                start: 0,
                step: 60,
                end: i64::MAX / 2,
            };
            store.energy_by_app(all).unwrap()[&1].cpu / 3.
        };
        assert_eq!(left(&[0, 1, 2, 3, 4, 5, 6, 7, 14]), 9., "a week ahead");
        assert_eq!(left(&[0, 10, 20, 30]), 2., "used once every ten days");
    }

    #[test]
    fn habits_join_the_past_with_what_was_measured() {
        let mut store = Store::in_memory();
        assert_eq!(
            store.habits(0).unwrap(),
            Habits {
                days: 1.,
                ..Default::default()
            }
        );

        let (day, today) = (86_400, 40 * 86_400);
        let past = |start, percent, plugged| Charge {
            start,
            secs: 60.,
            percent,
            plugged,
            charging: false,
        };
        store
            .add(&[minute(today + 60, 39., false, 1, 600.)])
            .unwrap();
        let old = [
            past(today - 30 * day, 90., false), // outside the 30 days
            past(today - 2 * day, 90., true),
            past(today - day - 60, 80., false),
            past(today + 60, 90., true), // this minute was already measured
            past(YEAR_2100, 90., true),
        ];
        store.add_past(&old).unwrap();
        store.add_past(&old).unwrap();
        // The current minute, half of it already rebuilt, cannot last more than 60 seconds.
        store
            .add_past(&[Charge {
                secs: 30.,
                ..past(today + 120, 40., false)
            }])
            .unwrap();
        store
            .add(&[minute(today + 120, 40., false, 1, 600.)])
            .unwrap();

        assert_eq!(
            store.habits(today).unwrap(),
            Habits {
                today: AwakeTime {
                    levels: [60., 60., 0.],
                    states: [120., 0., 0.]
                },
                month: AwakeTime {
                    levels: [60., 120., 60.],
                    states: [180., 0., 60.]
                },
                days: 3.,
                last_charge: Some((today - 2 * day, 90.)),
                drain: None,
            }
        );

        // Two hours on battery, then the night: what is lost while asleep is not use.
        let used = |minute: i64| past(today + minute * 60, 80. - minute as f64 / 4., false);
        store
            .add_past(&(4..124).map(used).collect::<Vec<_>>())
            .unwrap();
        store
            .add_past(&[past(today + 50_000 * 60, 10., false)])
            .unwrap();
        let drain = store.habits(today).unwrap().drain.unwrap() * 60.;
        assert!((drain - 0.25).abs() < 0.02, "{drain} points a minute");

        // A minute of the past days that is found later counts too.
        let plugged = |store: &mut Store| store.habits(today).unwrap().month.states[2];
        let known = plugged(&mut store);
        store.add_past(&[past(today - 5 * day, 90., true)]).unwrap();
        assert_eq!(plugged(&mut store), known + 60.);
    }

    #[test]
    fn what_is_lost_when_the_mac_wakes_up_by_itself_is_not_use() {
        let mut store = Store::in_memory();
        for ix in 0..130 {
            let in_use = ix < 120;
            let lost = if in_use { 0.25 } else { 5. } * ix as f64;
            let minute = minute(600 + ix * 60, 90. - lost / 10., false, 1, 1.);
            let used = if in_use { 60. } else { 0. };
            store.add(&[Minute { used, ..minute }]).unwrap();
        }
        let drain = store.habits(0).unwrap().drain.unwrap() * 60.;
        assert!((drain - 0.025).abs() < 1e-6, "{drain} points a minute");
    }

    fn remove(path: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn copies_opening_together_take_turns() {
        let path = std::env::temp_dir().join(format!("ubattery-turns-{}.db", std::process::id()));
        let start = std::sync::Barrier::new(4);
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    let store = Store::open(&path).unwrap();
                    thread::sleep(Duration::from_millis(50));
                    drop(store);
                });
            }
        });
        remove(&path);
    }

    #[test]
    fn only_one_copy_writes_the_history() {
        let path = std::env::temp_dir().join(format!("ubattery-{}.db", std::process::id()));
        let first = Store::open(&path).unwrap();
        let second = Connection::open(&path).unwrap();
        second.pragma_update(None, "busy_timeout", 0).unwrap();
        assert!(Store::prepare(second).is_err());
        drop(first);
        assert!(Store::open(&path).is_ok());
        remove(&path);
    }

    #[test]
    fn finds_the_last_stretch_on_battery() {
        let mut store = Store::in_memory();
        assert_eq!(store.battery_session(None).unwrap(), None);
        assert_eq!(
            store.battery_session(Some((60, 80.))).unwrap(),
            Some((60, 120))
        );

        store
            .add(&[
                minute(60, 90., false, 1, 1.),
                minute(120, 91., true, 1, 1.),
                minute(180, 91., false, 1, 1.),
                minute(9_000, 80., false, 1, 1.), // it slept: still the same discharge
                minute(YEAR_2100, 70., false, 1, 1.),
            ])
            .unwrap();
        assert_eq!(
            store.battery_session(Some((9_060, 80.))).unwrap(),
            Some((180, 9_120))
        );
        assert_eq!(
            store.battery_session(None).unwrap(),
            Some((180, 9_060)),
            "it is charging now"
        );
        // Recharged while µBattery was closed.
        assert_eq!(
            store.battery_session(Some((20_040, 100.))).unwrap(),
            Some((20_040, 20_100))
        );
        // Recharged and used again: only the logs of macOS know.
        let plugged = |start, plugged| Charge {
            start,
            secs: 60.,
            percent: 79.,
            plugged,
            charging: plugged,
        };
        store
            .add_past(&[plugged(9_600, true), plugged(9_660, false)])
            .unwrap();
        assert_eq!(
            store.battery_session(Some((20_040, 78.))).unwrap(),
            Some((9_660, 20_100))
        );
    }

    #[test]
    fn a_clock_set_ahead_twice_does_not_empty_the_history() {
        let mut store = Store::in_memory();
        for day in [0, 1, 2, 3, 30, 60] {
            let minute = minute(600 + day * 86_400, 50., false, 1, 3.);
            store.add(&[minute]).unwrap();
        }
        let first = Window {
            start: 0,
            step: 86_400,
            end: 4 * 86_400,
        };
        let days = store.buckets(first).unwrap();
        let left = days.iter().filter(|day| day.secs > 0.).count();
        assert_eq!(left, 3, "only the oldest hour goes");

        let charges = |store: &Store| -> i64 {
            let count = "SELECT COUNT(*) FROM charge";
            store.db.query_row(count, [], |row| row.get(0)).unwrap()
        };
        let before = charges(&store);
        let logged = Charge {
            start: 600 + 90 * 86_400,
            secs: 60.,
            percent: 50.,
            plugged: false,
            charging: false,
        };
        store.add_past(&[logged]).unwrap();
        assert_eq!(charges(&store), before, "one comes from the logs, one goes");
    }

    #[test]
    fn opened_a_few_minutes_a_day_it_still_forgets_the_old_days() {
        let mut store = Store::in_memory();
        for day in 0..60 {
            // Ten hours that only the logs of macOS know, then five minutes with µBattery open.
            let closed = |minute: i64| Charge {
                start: day * 86_400 + minute * 60,
                secs: 60.,
                percent: 50.,
                plugged: false,
                charging: false,
            };
            store
                .add_past(&(0..600).map(closed).collect::<Vec<_>>())
                .unwrap();
            for open in 600..605 {
                let start = day * 86_400 + open * 60;
                store.add(&[minute(start, 50., false, 1, 1.)]).unwrap();
            }
        }
        let days: i64 = store
            .db
            .query_row("SELECT (MAX(t) - MIN(t)) / 86400 FROM charge", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(days <= 32, "{days} days are still there");
    }
}
