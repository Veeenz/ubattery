//! The engine: at every tick it reads the counters, shares the energy out among the apps
//! and prepares what the window has to show.

use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
    fmt, mem,
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use jiff::{
    Timestamp,
    tz::{Offset, TimeZone},
};
use rusqlite::ErrorCode;
use rust_i18n::t;

use crate::{
    describe::describe,
    past,
    store::{Bucket, HABIT_DAYS, Habits, Minute, Store, Window},
    sys::{self, Assertion, Battery, Energy, Gauge, Smc, Title, Usage},
};

/// How many processes to list in the details of an app.
const TOP_PROCESSES: usize = 12;
/// An app that uses less than this in a minute (0.1 mW on average) stays out of the history.
const NEGLIGIBLE_JOULES: f64 = 0.006;
const FIVE_MINUTES: i64 = 300;
/// Over a shorter time the power would be noise.
pub const SHORTEST_TICK: Duration = Duration::from_millis(500);
/// Between two readings of the processes of an app that the window is not already following.
const GLANCE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Period {
    FiveMinutes,
    Hour,
    OnBattery,
    Day,
    Week,
}

impl Period {
    /// The buckets follow the clock, so the columns do not change value while they scroll.
    /// `session` is the last stretch on battery, `offset` the time zone in seconds.
    fn window(self, now: i64, session: Option<(i64, i64)>, offset: i64) -> Option<Window> {
        let last = |span: i64, step: i64| {
            let end = ((now + offset).div_euclid(step) + 1) * step - offset;
            Window {
                start: end - span,
                step,
                end,
            }
        };
        Some(match self {
            Self::FiveMinutes => last(FIVE_MINUTES, 5),
            Self::Hour => last(3_600, 60),
            Self::Day => last(86_400, 1_800),
            Self::Week => last(7 * 86_400, 3 * 3_600),
            Self::OnBattery => {
                let (start, end) = session?;
                let steps = [60, 120, 300, 600, 900, 1_800, 3_600, 7_200, 10_800];
                let step = steps
                    .into_iter()
                    .find(|s| (end - start) / s < 60)
                    .unwrap_or(21_600);
                // Start and end are the exact minutes: before and after, the Mac was plugged in.
                Window { start, step, end }
            }
        })
    }
}

/// What the user is looking at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query {
    pub period: Period,
    pub app: Option<u32>,
}

#[derive(Debug, PartialEq)]
pub struct App {
    pub id: u32,
    /// The outermost `.app` bundle, or the executable followed by what it is running.
    pub key: String,
    pub name: String,
}

impl App {
    pub fn is_bundle(&self) -> bool {
        self.key.ends_with(".app")
    }

    /// Whether it is a piece of macOS, which nobody opened and nobody can close.
    pub fn is_service(&self) -> bool {
        let system = ["/System/", "/usr/libexec/", "/usr/sbin/", MOUNTS, KERNEL];
        !self.is_bundle() && system.iter().any(|start| self.key.starts_with(start))
    }
}

const KERNEL: &str = "kernel_task";
/// Where macOS mounts what Xcode installs for the Simulator.
const MOUNTS: &str = "/private/var/run/com.apple.security.cryptexd/mnt/";

/// The path of a program without the random letters that macOS adds to the name of a mounted folder:
/// they change at every restart, and the same program would be another app every time.
fn steady(mut path: String) -> String {
    if let Some(rest) = path.strip_prefix(MOUNTS)
        && let Some(end) = rest.find('/')
        && let Some(dot) = rest[..end].rfind('.')
    {
        path.replace_range(MOUNTS.len() + dot..MOUNTS.len() + end, "");
    }
    path
}

/// Key and name of the app a coalition belongs to.
fn identify(coalition: u64, leader: i32) -> Option<(String, String)> {
    // Coalition 1 holds the kernel and launchd.
    if coalition == 1 {
        return Some((KERNEL.into(), KERNEL.into()));
    }
    // shortcut: macOS does not tell the path of a root program replaced by an update while it runs,
    // so its energy goes to "Other hardware". If it ever matters, fall back to the name.
    // shortcut: an app opened from the folder of the downloads runs from a new random folder every
    // time, so it is another app every time. If it ever matters, ask macOS where it comes from.
    let path = steady(sys::path_of(leader)?);
    // launchd starts a service with this program, which becomes the real one a moment later.
    if path == "/usr/libexec/xpcproxy" {
        return None;
    }
    let title = sys::title_of(leader);
    Some(match (&title, path.find(".app/")) {
        // For an interpreter the script is what counts, even inside a bundle like Python.app.
        (
            Some(Title {
                script: Some(script),
                ..
            }),
            _,
        ) => (format!("{path} {script}"), title.unwrap().label()),
        (_, Some(at)) => {
            let bundle = &path[..at + 4];
            (bundle.into(), sys::display_name(bundle))
        }
        (Some(Title { name, .. }), _) if file_name(&path) != name => {
            (format!("{path} {name}"), name.clone())
        }
        // shortcut: a path with the version in it, as in Homebrew's Cellar, is another app after an
        // update. If it ever matters, leave the version out of the key.
        _ => (path.clone(), file_name(&path).into()),
    })
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn process_name(pid: i32) -> String {
    let title = sys::title_of(pid).map(|title| title.label());
    let file = || Some(file_name(&sys::path_of(pid)?).to_owned());
    let unknown = || if pid == 0 { KERNEL } else { "–" }.to_owned();
    title.or_else(file).unwrap_or_else(unknown)
}

/// The name of a process, unless it is the app's executable or something inside its bundle.
fn other_process(app: &App, pid: i32) -> Option<String> {
    let path = steady(sys::path_of(pid)?);
    let own = if app.is_bundle() {
        path.starts_with(&app.key)
    } else {
        app.key.starts_with(&path)
    };
    (!own).then(|| process_name(pid))
}

struct Coalition {
    app: u32,
    usage: Usage,
    /// How many processes it has: none, if the app has been closed.
    tasks: u32,
}

/// What happened between two ticks.
struct Sample {
    /// Unix seconds.
    end: f64,
    total: Bucket,
    apps: Vec<(u32, Energy)>,
    percent: f64,
    plugged: bool,
    charging: bool,
    /// Apps use energy in a dark wake too, but it is not time in use.
    dark: bool,
    saved: bool,
}

/// The start of the minute an instant falls in, in Unix seconds.
fn minute(at: f64) -> i64 {
    (at as i64).div_euclid(60) * 60
}

impl Sample {
    fn minute(&self) -> i64 {
        minute(self.end)
    }

    /// The buckets the sample touches and the share that falls in each one.
    fn shares(&self, window: Window) -> impl Iterator<Item = (usize, f64)> {
        let (begin, end, secs) = (self.end - self.total.secs, self.end, self.total.secs);
        let first = ((begin - window.start as f64) / window.step as f64).max(0.) as usize;
        let end = end.min(window.end as f64);
        (first..window.count()).map_while(move |ix| {
            let bucket = (window.start + ix as i64 * window.step) as f64;
            let covered = end.min(bucket + window.step as f64) - begin.max(bucket);
            (covered > 0.).then_some((ix, covered / secs))
        })
    }
}

/// An app that is open right now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Live {
    /// Amounts per second: the energy is in watts.
    pub rate: Usage,
    pub since_open: Usage,
    pub processes: usize,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub app: Arc<App>,
    /// Joules in the chosen period.
    pub energy: Energy,
    /// `None` if the app is closed.
    pub live: Option<Live>,
}

#[derive(Clone, Debug)]
pub struct Process {
    pub pid: i32,
    pub name: String,
    /// CPU joules since it started; `None` if macOS does not show them to this user.
    pub energy: Option<f64>,
    /// Watts; `None` until there is a second reading.
    pub power: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Detail {
    pub row: Row,
    pub buckets: Vec<Energy>,
    /// The processes that use the most.
    pub processes: Vec<Process>,
}

/// An app that keeps the Mac from going to sleep by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Keeper {
    pub app: Arc<App>,
    /// The processes that do it, if they are not the app itself.
    pub processes: Vec<String>,
    /// It does so also because it is using audio.
    pub audio: bool,
    /// It keeps the display on too.
    pub display: bool,
    /// Since when, in Unix seconds.
    pub since: i64,
}

/// "Terminal (caffeinate, display too)"
impl fmt::Display for Keeper {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let processes = self.processes.iter().map(|name| name.as_str().into());
        let notes: Vec<Cow<str>> = describe(&self.app)
            .into_iter()
            .chain(processes)
            .chain(self.audio.then(|| t!("audio")))
            .chain(self.display.then(|| t!("display too")))
            .collect();
        f.write_str(&self.app.name)?;
        if !notes.is_empty() {
            write!(f, " ({})", notes.join(", "))?;
        }
        Ok(())
    }
}

/// Joins what the same app does, starting from the one that has been doing it the longest.
/// The name is that of the process, if it is not the app itself.
fn keepers(
    found: impl IntoIterator<Item = (Arc<App>, Option<String>, Assertion)>,
    now: i64,
) -> Vec<Keeper> {
    let mut keepers: Vec<Keeper> = Vec::new();
    for (app, process, assertion) in found {
        let ix = keepers
            .iter()
            .position(|keeper| keeper.app == app)
            .unwrap_or_else(|| {
                keepers.push(Keeper {
                    app,
                    processes: Vec::new(),
                    audio: false,
                    display: false,
                    since: assertion.since,
                });
                keepers.len() - 1
            });
        let keeper = &mut keepers[ix];
        // For audio it is enough to know it is there: its process often has an obscure name.
        let process = process.filter(|_| !assertion.audio);
        let new = process.filter(|process| !keeper.processes.contains(process));
        keeper.processes.extend(new);
        keeper.audio |= assertion.audio;
        keeper.display |= assertion.display;
        keeper.since = keeper.since.min(assertion.since);
    }
    // macOS services do it all the time for a few seconds: they count only if they insist.
    keepers.retain(|keeper| !keeper.app.is_service() || now - keeper.since >= 60);
    keepers.sort_by_key(|keeper| (keeper.since, keeper.app.id));
    keepers
}

#[derive(Clone, Debug)]
pub struct Report {
    pub query: Query,
    /// Unix seconds of the last reading.
    pub at: i64,
    pub battery: Option<Battery>,
    pub habits: Habits,
    /// Watts now: the whole Mac and the part measured in the apps.
    pub now: Bucket,
    /// Average watts of the last five minutes. `None` until a minute has been measured: before
    /// that it would be a guess, and so would the time left.
    pub recent_watts: Option<f64>,
    /// Who keeps the Mac from going to sleep by itself.
    pub awake: Vec<Keeper>,
    /// `None` if the period is "on battery" and the Mac has never been unplugged.
    pub window: Option<Window>,
    /// The time zone the buckets are aligned to.
    pub offset: Offset,
    pub buckets: Vec<Bucket>,
    pub rows: Vec<Row>,
    pub detail: Option<Detail>,
    /// Why the history is not being saved, if it is not.
    pub problem: Option<String>,
}

impl Report {
    /// Everything measured in the period.
    pub fn total(&self) -> Bucket {
        let mut total = Bucket::default();
        self.buckets.iter().for_each(|bucket| total += *bucket);
        total
    }

    /// Seconds of battery left at the pace of the last five minutes.
    pub fn left_secs(&self) -> Option<f64> {
        let secs = self.battery?.remaining_wh / self.recent_watts? * 3_600.;
        Some(secs).filter(|secs| secs.is_finite())
    }

    /// How many seconds a day on battery are enough to use one full charge a month.
    pub fn advised_secs(&self) -> Option<f64> {
        // Without enough history on battery, start from what the Mac is using now.
        let recent = || Some(self.recent_watts? / 36. / self.battery?.full_wh);
        let drain = self
            .habits
            .drain
            .filter(|drain| *drain > 0.)
            .or_else(recent)?;
        Some(100. / HABIT_DAYS as f64 / drain).filter(|secs| secs.is_finite())
    }
}

/// What the history on disk says about a period. It is read only once: then whatever gets saved
/// is added to it.
struct Saved {
    window: Window,
    buckets: Vec<Bucket>,
    by_app: HashMap<u32, Energy>,
    /// The buckets of the app open in the details.
    app: Option<(u32, Vec<Energy>)>,
}

impl Saved {
    fn add(&mut self, minute: &Minute) {
        let Window { start, step, end } = self.window;
        if !(start..end).contains(&minute.start) {
            return;
        }
        let ix = ((minute.start - start) / step) as usize;
        self.buckets[ix] += minute.total;
        for (app, energy) in &minute.apps {
            *self.by_app.entry(*app).or_default() += *energy;
        }
        if let Some((app, buckets)) = &mut self.app
            && let Some(energy) = minute.apps.get(app)
        {
            buckets[ix] += *energy;
        }
    }
}

pub struct Engine {
    smc: Option<Smc>,
    store: Store,
    /// Why the history is only in memory, if it is.
    open_error: Option<String>,
    save_error: Option<String>,
    apps: HashMap<u32, Arc<App>>,
    ids: HashMap<String, u32>,
    coalitions: HashMap<u64, Coalition>,
    /// The highest number of a coalition at the last tick.
    newest: u64,
    last_tick: Option<Instant>,
    gauge: Gauge,
    battery: Option<Battery>,
    live: HashMap<u32, Live>,
    awake: Vec<Keeper>,
    /// The last five minutes.
    samples: VecDeque<Sample>,
    /// The app whose single processes are followed, with the last energy read for each.
    followed: Option<u32>,
    process_energy: HashMap<i32, f64>,
    processes: Vec<Process>,
    session: Option<(i64, i64)>,
    habits: Habits,
    saved: Option<Saved>,
}

impl Engine {
    pub fn open(path: &Path) -> Self {
        Self::start(Store::open(path))
    }

    /// `None` while somebody else still has the history.
    pub fn open_again(path: &Path) -> Option<Self> {
        Some(Self::start(Ok(Store::open(path).ok()?)))
    }

    /// Whether the history is on disk, and not only in memory.
    pub fn has_history(&self) -> bool {
        self.open_error.is_none()
    }

    /// For a question with the app closed: the history stays as it is.
    pub fn open_to_answer(path: &Path) -> Self {
        Self::start(Store::open(path).and_then(Store::without_saving))
    }

    fn start(store: rusqlite::Result<Store>) -> Self {
        let mut engine = match store {
            Ok(store) => Self::new(store),
            Err(error) => {
                let reason = match error.sqlite_error_code() {
                    Some(ErrorCode::DatabaseBusy) => {
                        t!("another copy of µBattery or another app is using it").into()
                    }
                    _ => error.to_string(),
                };
                Self {
                    open_error: Some(reason),
                    ..Self::new(Store::in_memory())
                }
            }
        };
        // Before any reading: what this costs must not show up as energy used by µBattery.
        let last = engine.store.last_charge();
        let added = last.and_then(|last| engine.store.add_past(&past::read(last)));
        engine.save_error = added.err().map(|error| error.to_string());
        engine
    }

    fn new(store: Store) -> Self {
        let mut known = store.apps().unwrap_or_default();
        // 0.1.0 saved the random letters too.
        for (_, key, _) in &mut known {
            *key = steady(mem::take(key));
        }
        Self {
            smc: Smc::open(),
            store,
            open_error: None,
            save_error: None,
            ids: known
                .iter()
                .map(|(id, key, _)| (key.clone(), *id))
                .collect(),
            apps: known
                .into_iter()
                .map(|(id, key, name)| (id, Arc::new(App { id, key, name })))
                .collect(),
            coalitions: HashMap::new(),
            newest: 0,
            last_tick: None,
            gauge: Gauge::default(),
            battery: None,
            live: HashMap::new(),
            awake: Vec::new(),
            samples: VecDeque::new(),
            followed: None,
            process_energy: HashMap::new(),
            processes: Vec::new(),
            session: None,
            habits: Habits::default(),
            saved: None,
        }
    }

    /// One reading. The first one is only a starting point.
    pub fn tick(&mut self) {
        if self
            .last_tick
            .is_some_and(|last| last.elapsed() < SHORTEST_TICK)
        {
            return;
        }
        let watts = self.smc.as_ref().and_then(Smc::system_power);
        let display = self.smc.as_ref().and_then(Smc::display_power).unwrap_or(0.);
        self.battery = self.gauge.read();
        // With no battery to charge, what comes into the Mac is what it uses.
        let desktop = self.smc.as_ref().filter(|_| self.battery.is_none());
        let watts = watts.or_else(|| desktop?.input_power());

        // Processes first, coalitions after: so every process in the list is one of those counted.
        let pids = sys::pids();
        let listed = sys::coalitions();
        self.discover(&pids, &listed, self.last_tick.is_none());
        // A Mac without a battery is always plugged in.
        let plugged = self.battery.is_none_or(|battery| battery.plugged);
        let awake = sys::assertions(plugged).into_iter();
        let awake = awake.filter_map(|assertion| {
            let app = self.app_of(assertion.pid)?.clone();
            let process = other_process(&app, assertion.pid);
            Some((app, process, assertion))
        });
        self.awake = keepers(awake, Timestamp::now().as_second());
        let end = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        let new_minute = self
            .samples
            .back()
            .is_none_or(|last| last.minute() != minute(end));
        let mut used: HashMap<u32, Usage> = HashMap::new();
        // Taken next to the counters, because recognizing all the apps the first time is slow.
        // `Instant` stands still while the Mac sleeps, like them.
        let now = Instant::now();
        let secs = self
            .last_tick
            .replace(now)
            .map(|last| (now - last).as_secs_f64());
        self.coalitions.retain(|id, coalition| {
            // shortcut: what an app spends between the last reading and its closing stays in
            // "Other hardware", if it ever matters read more often.
            let Some(&tasks) = listed.get(id) else {
                return false;
            };
            let before = mem::replace(&mut coalition.tasks, tasks);
            // For a closed one, a reading a minute is enough: it finds the system jobs that started
            // and ended between two ticks, which macOS always counts in the same coalition.
            if (before, tasks) == (0, 0) && !new_minute {
                return true;
            }
            let Some(usage) = sys::coalition_usage(*id) else {
                return false;
            };
            let before = mem::replace(&mut coalition.usage, usage);
            *used.entry(coalition.app).or_default() += usage.since(&before);
            true
        });
        let Some(secs) = secs.filter(|s| *s > 0.) else {
            return;
        };

        self.live.clear();
        for coalition in self.coalitions.values().filter(|c| c.tasks > 0) {
            let live = self.live.entry(coalition.app).or_insert_with(|| Live {
                rate: used[&coalition.app].per_second(secs),
                ..Default::default()
            });
            live.since_open += coalition.usage;
            live.processes += coalition.tasks as usize;
        }
        self.follow(self.followed, Some(secs));

        let apps: Vec<_> = used
            .into_iter()
            .map(|(app, usage)| (app, usage.energy))
            .filter(|(_, energy)| energy.total() != 0.)
            .collect();
        let mut total = Energy::default();
        apps.iter().for_each(|(_, energy)| total += *energy);
        // Without the power sensor there is still what flows out of the battery.
        let battery = self.battery.unwrap_or_default();
        let watts = watts
            .unwrap_or(-battery.watts())
            .max(total.total() / secs + display);
        self.record(Sample {
            end,
            total: Bucket {
                secs,
                system: watts * secs,
                display: display * secs,
                apps: total,
            },
            apps,
            percent: battery.percent,
            plugged,
            charging: battery.charging,
            dark: sys::is_dark_wake(),
            saved: false,
        });
    }

    /// Adds the new apps among those listed, with their number of processes.
    /// `first` if there was no tick before this one.
    fn discover(&mut self, pids: &[i32], listed: &HashMap<u64, u32>, first: bool) {
        let mut leaders: HashMap<u64, i32> = listed
            .iter()
            .filter(|(id, tasks)| **tasks > 0 && !self.coalitions.contains_key(id))
            .map(|(id, _)| (*id, 0))
            .collect();
        let mut missing: u32 = leaders.keys().map(|id| listed[id]).sum();
        // The newest processes come first: the last one of each app is the one that opened it.
        for &pid in pids {
            if missing == 0 {
                break;
            }
            if let Some(leader) = sys::coalition_of(pid).and_then(|id| leaders.get_mut(&id)) {
                *leader = pid;
                missing -= 1;
            }
        }
        let newest = listed.keys().copied().max().unwrap_or_default();
        let known = mem::replace(&mut self.newest, newest);
        for (id, leader) in leaders {
            let (Some(app), Some(usage)) = (identify(id, leader), sys::coalition_usage(id)) else {
                continue;
            };
            // The kernel numbers them in order: one above the last known was born after the last
            // tick, and everything it spent counts. For the others nobody knows when they spent
            // it: they start from now.
            let just_opened = !first && id > known;
            let usage = if just_opened { Usage::default() } else { usage };
            let Some(app) = self.app_id(app.0, app.1) else {
                continue;
            };
            let tasks = listed[&id];
            self.coalitions.insert(id, Coalition { app, usage, tasks });
        }
    }

    /// The app a process belongs to.
    fn app_of(&self, pid: i32) -> Option<&Arc<App>> {
        let coalition = self.coalitions.get(&sys::coalition_of(pid)?)?;
        self.apps.get(&coalition.app)
    }

    /// `None` if the disk does not take a new app: until it does, its energy is only in the total.
    fn app_id(&mut self, key: String, name: String) -> Option<u32> {
        let known = self.ids.get(&key).copied();
        if let Some(id) = known
            && self.apps[&id].name == name
        {
            return known;
        }
        let id = match self.store.add_app(&key, &name) {
            Ok(id) => id,
            Err(error) => {
                self.save_error = Some(error.to_string());
                known?
            }
        };
        self.ids.insert(key.clone(), id);
        self.apps.insert(id, Arc::new(App { id, key, name }));
        Some(id)
    }

    /// Updates the processes of the app open in the details.
    pub fn follow(&mut self, app: Option<u32>, secs: Option<f64>) {
        self.followed = app;
        let before = mem::take(&mut self.process_energy);
        let mut pids = app.map_or_else(Vec::new, |_| sys::pids());
        pids.retain(|pid| self.app_of(*pid).map(|found| found.id) == app);
        let mut processes: Vec<Process> = pids
            .into_iter()
            .map(|pid| {
                let energy = sys::process_energy(pid);
                self.process_energy
                    .extend(energy.map(|energy| (pid, energy)));
                let power = secs
                    .zip(energy)
                    .zip(before.get(&pid))
                    .map(|((s, e), b)| (e - b) / s);
                Process {
                    pid,
                    name: String::new(),
                    energy,
                    power,
                }
            })
            .collect();
        processes.sort_by(|a, b| {
            b.power
                .unwrap_or(0.)
                .total_cmp(&a.power.unwrap_or(0.))
                .then(
                    b.energy
                        .unwrap_or(0.)
                        .total_cmp(&a.energy.unwrap_or(0.))
                        .then(a.pid.cmp(&b.pid)),
                )
        });
        processes.truncate(TOP_PROCESSES);
        for process in &mut processes {
            process.name = process_name(process.pid);
        }
        self.processes = processes;
    }

    fn record(&mut self, sample: Sample) {
        let last = self.samples.back();
        let new_minute = last.is_none_or(|last| last.minute() != sample.minute());
        let switched = last.is_none_or(|last| last.plugged != sample.plugged);
        if new_minute {
            self.save();
        }
        if new_minute || switched {
            let now = (!sample.plugged).then(|| (sample.minute(), sample.percent));
            self.session = self.store.battery_session(now).unwrap_or_default();
            self.review(sample.end as i64);
        }
        // A sample stays while it touches the last five minutes (aligned to 5 s). If the disk does
        // not take it, it waits for an hour. The clock may have been set back in the meantime.
        while self.samples.front().is_some_and(|old| {
            let stay = if old.saved { FIVE_MINUTES + 5 } else { 3_600 };
            (sample.end - old.end).abs() > stay as f64
        }) {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    /// Works out again how the battery is used.
    fn review(&mut self, now: i64) {
        let midnight = || {
            let now = Timestamp::from_second(now)
                .ok()?
                .to_zoned_datetime(TimeZone::system());
            Some(now.start_of_day().ok()?.timestamp().as_second())
        };
        self.habits = self
            .store
            .habits(midnight().unwrap_or(now))
            .unwrap_or_default();
    }

    /// Writes to disk the samples not saved yet.
    pub fn save(&mut self) {
        let mut minutes: Vec<Minute> = Vec::new();
        for sample in self.samples.iter().filter(|s| !s.saved) {
            if minutes.last().is_none_or(|m| m.start != sample.minute()) {
                minutes.push(Minute {
                    start: sample.minute(),
                    total: Bucket::default(),
                    used: 0.,
                    percent: 0.,
                    plugged: false,
                    charging: false,
                    apps: HashMap::new(),
                });
            }
            let minute = minutes.last_mut().unwrap();
            minute.total += sample.total;
            minute.used += if sample.dark { 0. } else { sample.total.secs };
            minute.percent = sample.percent;
            (minute.plugged, minute.charging) = (sample.plugged, sample.charging);
            for (app, energy) in &sample.apps {
                *minute.apps.entry(*app).or_default() += *energy;
            }
        }
        for minute in &mut minutes {
            // Negative when macOS moves to an app what a service had used for it: without it, the
            // apps would add up to more than the total.
            minute
                .apps
                .retain(|_, energy| energy.total().abs() >= NEGLIGIBLE_JOULES);
        }
        let added = self.store.add(&minutes);
        if added.is_ok() {
            self.samples.iter_mut().for_each(|s| s.saved = true);
            if let Some(saved) = &mut self.saved {
                minutes.iter().for_each(|minute| saved.add(minute));
            }
        }
        self.save_error = added.err().map(|error| error.to_string());
    }

    /// Like `report`, for a single question: the app the window is following does not change.
    pub fn peek(&mut self, query: Query) -> Option<Report> {
        let followed = (
            self.followed,
            self.process_energy.clone(),
            self.processes.clone(),
        );
        if query.app.is_some() && query.app != self.followed {
            self.follow(query.app, None);
            let start = Instant::now();
            thread::sleep(GLANCE);
            self.follow(query.app, Some(start.elapsed().as_secs_f64()));
        }
        let report = self.report(query);
        (self.followed, self.process_energy, self.processes) = followed;
        report
    }

    /// `None` until there is a first reading.
    pub fn report(&mut self, query: Query) -> Option<Report> {
        if self.followed != query.app {
            self.follow(query.app, None);
            // The next tick measures from the last one, not from now: it can only start counting.
            self.process_energy.clear();
        }
        let last = self.samples.back()?;
        let (end, now) = (last.end, last.total);
        let offset = Timestamp::from_second(end as i64)
            .map_or(Offset::UTC, |now| TimeZone::system().to_offset(now));
        let window = query
            .period
            .window(end as i64, self.session, offset.seconds().into());

        let count = window.map_or(0, |window| window.count());
        let mut buckets = vec![Bucket::default(); count];
        let mut app_buckets = vec![Energy::default(); count];
        let mut by_app: HashMap<u32, Energy> = HashMap::new();
        if let Some(window) = window {
            let from_disk = query.period != Period::FiveMinutes;
            if from_disk {
                match self.saved(window, query.app) {
                    Ok(saved) => {
                        buckets.clone_from(&saved.buckets);
                        by_app.clone_from(&saved.by_app);
                        if let Some((_, buckets)) = &saved.app {
                            app_buckets.clone_from(buckets);
                        }
                    }
                    Err(error) => self.save_error = Some(error.to_string()),
                }
            }
            for sample in self.samples.iter().filter(|s| !(from_disk && s.saved)) {
                let followed = sample.apps.iter().find(|(app, _)| Some(*app) == query.app);
                let mut inside = 0.;
                for (ix, share) in sample.shares(window) {
                    buckets[ix] += sample.total.scale(share);
                    if let Some((_, energy)) = followed {
                        app_buckets[ix] += energy.scale(share);
                    }
                    inside += share;
                }
                for (app, energy) in sample.apps.iter().filter(|_| inside > 0.) {
                    *by_app.entry(*app).or_default() += energy.scale(inside);
                }
            }
        }

        let mut rows: Vec<Row> = by_app
            .iter()
            .filter_map(|(app, energy)| {
                Some(Row {
                    // A damaged history can name an app that is not there: it stays in the total.
                    app: self.apps.get(app)?.clone(),
                    energy: *energy,
                    live: self.live.get(app).copied(),
                })
            })
            .collect();
        let idle = self
            .live
            .iter()
            .filter(|(app, _)| !by_app.contains_key(app));
        rows.extend(idle.map(|(app, live)| Row {
            app: self.apps[app].clone(),
            energy: Energy::default(),
            live: Some(*live),
        }));

        let detail = query
            .app
            .and_then(|app| self.apps.get(&app))
            .map(|app| Detail {
                row: Row {
                    app: app.clone(),
                    energy: by_app.get(&app.id).copied().unwrap_or_default(),
                    live: self.live.get(&app.id).copied(),
                },
                buckets: app_buckets,
                processes: self.processes.clone(),
            });
        let mut recent = Bucket::default();
        let samples = self.samples.iter();
        samples
            .filter(|sample| sample.end > end - FIVE_MINUTES as f64)
            .for_each(|sample| recent += sample.total);
        Some(Report {
            query,
            at: end as i64,
            battery: self.battery,
            habits: self.habits,
            now: now.scale(1. / now.secs),
            recent_watts: (recent.secs >= 60.).then(|| recent.system / recent.secs),
            awake: self.awake.clone(),
            window,
            offset,
            buckets,
            rows,
            detail,
            problem: self.open_error.clone().or_else(|| self.save_error.clone()),
        })
    }

    fn saved(&mut self, window: Window, app: Option<u32>) -> rusqlite::Result<&Saved> {
        let store = &self.store;
        let mut saved = match self.saved.take() {
            Some(saved) if saved.window == window => saved,
            _ => Saved {
                window,
                buckets: store.buckets(window)?,
                by_app: store.energy_by_app(window)?,
                app: None,
            },
        };
        if saved.app.as_ref().map(|(app, _)| *app) != app {
            saved.app = match app {
                Some(app) => Some((app, store.app_buckets(window, app)?)),
                None => None,
            };
        }
        Ok(self.saved.insert(saved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: i64 = 1_798_113_600; // December 24, 2026, 12:00 UTC

    fn sample(end: f64, secs: f64, app: u32, watts: f64, plugged: bool) -> Sample {
        let energy = Energy {
            cpu: watts * secs,
            ..Default::default()
        };
        Sample {
            end,
            total: Bucket {
                secs,
                system: watts * secs * 3.,
                apps: energy,
                ..Default::default()
            },
            apps: vec![(app, energy)],
            percent: 50.,
            plugged,
            charging: plugged,
            dark: false,
            saved: false,
        }
    }

    fn engine_with_app() -> (Engine, u32) {
        let mut engine = Engine::new(Store::in_memory());
        let app = engine.app_id("/Applications/A.app".into(), "A".into());
        (engine, app.unwrap())
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    #[test]
    fn windows_follow_the_clock() {
        let window = |period: Period, now, session| period.window(now, session, 3_600).unwrap();
        let five = window(Period::FiveMinutes, NOON + 7, None);
        assert_eq!((five.end, five.count()), (NOON + 10, 60));
        // A week of three-hour buckets that start at local midnight.
        let week = window(Period::Week, NOON, None);
        assert_eq!((week.count(), (week.start + 3_600) % 10_800), (56, 0));
        assert!((NOON + 1..=NOON + 10_800).contains(&week.end));

        assert_eq!(Period::OnBattery.window(NOON, None, 0), None);
        for hours in [1, 5, 40, 160] {
            let session = (NOON - hours * 3_600 + 60, NOON + 60);
            let window = window(Period::OnBattery, NOON, Some(session));
            assert_eq!((window.start, window.end), session);
            assert!(window.count() <= 61, "{hours} {window:?}");
        }
    }

    #[test]
    fn a_sample_is_split_between_the_buckets_it_touches() {
        let window = Window {
            start: 100,
            step: 5,
            end: 118,
        };
        let shares =
            |end, secs| -> Vec<_> { sample(end, secs, 1, 1., false).shares(window).collect() };
        assert_eq!(shares(104., 2.), [(0, 1.)]);
        assert_eq!(shares(112., 8.), [(0, 0.125), (1, 0.625), (2, 0.25)]);
        assert_eq!(
            shares(102., 4.),
            [(0, 0.5)],
            "the half before the window does not count"
        );
        assert_eq!(shares(99., 4.), []);
        assert_eq!(
            shares(122., 8.),
            [(2, 0.125), (3, 0.375)],
            "the window ends halfway through a bucket"
        );
    }

    #[test]
    fn no_energy_is_lost_between_memory_and_disk() {
        let (mut engine, app) = engine_with_app();
        let start = NOON as f64;
        let query = |period| Query {
            period,
            app: Some(app),
        };
        for tick in 1..=600 {
            engine.record(sample(start + f64::from(tick) * 2., 2., app, 3., false));
            // The window looks while the engine measures: saved minutes are added to those read.
            engine.report(query(Period::Week));
        }
        let now = NOON + 1_200;
        for (period, secs) in [
            (Period::Week, 1_200.),
            (Period::FiveMinutes, 295.), // the current bucket has just started
            (Period::Hour, 1_200.),
            (Period::OnBattery, 1_200.),
            (Period::Day, 1_200.),
        ] {
            let report = engine.report(query(period)).unwrap();
            let sum = report
                .buckets
                .iter()
                .fold(Bucket::default(), |mut sum, bucket| {
                    sum += *bucket;
                    sum
                });
            close(sum.secs, secs);
            close(sum.system, secs * 9.);
            close(sum.apps.cpu, secs * 3.);
            close(report.rows[0].energy.cpu, secs * 3.);
            close(
                report.detail.unwrap().buckets.iter().map(|e| e.cpu).sum(),
                secs * 3.,
            );
            close(report.recent_watts.unwrap(), 9.);
            assert!(report.window.unwrap().end > now);
        }
        assert!(engine.samples.len() < 200, "memory does not grow");
        assert_eq!(engine.save_error, None);
    }

    #[test]
    fn energy_that_changes_hands_is_not_counted_twice() {
        let (mut engine, app) = engine_with_app();
        let service = engine.app_id("/usr/libexec/b".into(), "b".into()).unwrap();
        let mut moved = sample(NOON as f64 + 30., 2., app, 30., false);
        let given = Energy {
            cpu: -55.,
            ..Default::default()
        };
        moved.total.apps += given;
        moved.apps.push((service, given));
        engine.record(moved);
        engine.save();
        let query = Query {
            period: Period::Hour,
            app: None,
        };
        let report = engine.report(query).unwrap();
        close(report.rows.iter().map(|row| row.energy.total()).sum(), 5.);
        close(report.buckets.iter().map(|b| b.apps.total()).sum(), 5.);
    }

    #[test]
    fn what_the_disk_refuses_is_saved_later() {
        let (mut engine, app) = engine_with_app();
        let mut minutes = |disk_works: bool, minutes: std::ops::Range<i64>| {
            engine.store.write_protect(!disk_works);
            for minute in minutes {
                let end = (NOON + minute * 60 + 2) as f64;
                engine.record(sample(end, 2., app, 3., false));
            }
            let query = Query {
                period: Period::Day,
                app: None,
            };
            let report = engine.report(query).unwrap();
            let waiting = engine.samples.len();
            (report.total().secs, waiting, report.problem.is_some())
        };
        assert_eq!(minutes(false, 0..20), (40., 20, true));
        assert_eq!(minutes(true, 20..30), (60., 6, false));
        // Broken for good: the memory does not grow for ever.
        assert_eq!(minutes(false, 30..200), (180., 61, true));
        // The clock goes back a day: what is now in the future no longer counts as recent.
        assert_eq!(minutes(true, -1_440..-1_439).1, 1);
    }

    #[test]
    fn an_app_the_disk_refuses_is_added_later() {
        let mut engine = Engine::new(Store::in_memory());
        for works in [false, true] {
            engine.store.write_protect(!works);
            let id = engine.app_id("/Applications/A.app".into(), "A".into());
            assert_eq!(id.is_some(), works);
            assert_eq!(engine.store.apps().unwrap().len(), usize::from(works));
        }
    }

    #[test]
    fn an_app_that_changes_name_stays_the_same_app() {
        let (mut engine, app) = engine_with_app();
        let key = engine.apps[&app].key.clone();
        assert_eq!(engine.app_id(key, "B".into()), Some(app));
        assert_eq!(engine.apps[&app].name, "B");
        assert_eq!(engine.store.apps().unwrap()[0].2, "B");
    }

    #[test]
    fn a_program_of_the_simulator_stays_the_same_app_after_a_restart() {
        let path = |letters: &str| {
            format!(
                "/private/var/run/com.apple.security.cryptexd/mnt/\
                 com.apple.iPhoneOS.SimulatorRuntime-v24.3.64.0.{letters}/Library/Developer/\
                 CoreSimulator/Profiles/Runtimes/iOS 27.3.simruntime/Contents/Resources/\
                 RuntimeRoot/sbin/launchd_sim"
            )
        };
        let store = Store::in_memory();
        // As 0.1.0 saved it, random letters included.
        let saved = store.add_app(&path("Pg0DUw"), "launchd_sim").unwrap();
        let mut engine = Engine::new(store);
        for letters in ["Pg0DUw", "mfoinK"] {
            let app = engine.app_id(steady(path(letters)), "launchd_sim".into());
            assert_eq!(app, Some(saved), "{letters}");
        }
        assert!(engine.apps[&saved].is_service());
        let other = "/opt/homebrew/Cellar/node/26.15.0/bin/node";
        assert_eq!(steady(other.into()), other);
    }

    #[test]
    fn an_app_missing_from_the_history_is_only_in_the_total() {
        let (mut engine, app) = engine_with_app();
        let unknown = app + 1;
        for (minute, app) in [(0., app), (1., unknown), (2., app)] {
            let end = NOON as f64 + minute * 60. + 2.;
            engine.record(sample(end, 2., app, 3., false));
        }
        let query = Query {
            period: Period::Day,
            app: Some(unknown),
        };
        let report = engine.report(query).unwrap();
        let listed: Vec<u32> = report.rows.iter().map(|row| row.app.id).collect();
        assert_eq!(listed, [app]);
        close(report.buckets.iter().map(|b| b.apps.cpu).sum(), 18.);
        assert!(report.detail.is_none());
    }

    #[test]
    fn a_peek_leaves_the_window_as_it_was() {
        let (mut engine, app) = engine_with_app();
        engine.record(sample(NOON as f64, 2., app, 3., false));
        let process = Process {
            pid: 1,
            name: "one".into(),
            energy: Some(5.),
            power: Some(2.),
        };
        (engine.followed, engine.processes) = (Some(app), vec![process]);
        engine.process_energy.insert(1, 5.);
        let other = engine
            .app_id("/Applications/B.app".into(), "B".into())
            .unwrap();
        for asked in [None, Some(other), Some(app)] {
            let query = Query {
                period: Period::Hour,
                app: asked,
            };
            assert_eq!(engine.peek(query).unwrap().query, query);
            assert_eq!(
                (engine.followed, engine.processes[0].power),
                (Some(app), Some(2.))
            );
            assert_eq!(engine.process_energy[&1], 5.);
        }
    }

    #[test]
    fn who_keeps_the_mac_awake_is_listed_once() {
        let app = |id, key: &str, name: &str| {
            let (key, name) = (key.into(), name.into());
            Arc::new(App { id, key, name })
        };
        let terminal = app(1, "/Applications/Terminal.app", "Terminal");
        let music = app(2, "/Applications/Music.app", "Music");
        let spotlight = app(3, "/System/Library/mds_stores", "mds_stores");
        let held = |app: &Arc<App>, process: Option<&str>, since, display, audio| {
            let assertion = Assertion {
                pid: 1,
                display,
                audio,
                since,
            };
            (app.clone(), process.map(String::from), assertion)
        };
        let told = |now| -> Vec<(String, i64)> {
            let found = [
                held(&music, Some("com.apple.WebKit.GPU"), 300, false, true),
                held(&terminal, Some("caffeinate"), 200, false, false),
                held(&terminal, Some("caffeinate"), 100, true, false),
                held(&spotlight, None, 400, false, false),
            ];
            let keepers = keepers(found, now);
            keepers.iter().map(|k| (k.to_string(), k.since)).collect()
        };
        let apps = [
            ("Terminal (caffeinate, display too)".into(), 100),
            ("Music (audio)".into(), 300),
        ];
        assert_eq!(told(459), apps, "Spotlight for less than a minute");
        assert_eq!(told(460)[..2], apps);
        assert_eq!(told(460)[2], ("mds_stores (Spotlight index)".into(), 400));
    }

    #[test]
    fn battery_period_ends_when_plugged_in() {
        let (mut engine, app) = engine_with_app();
        let start = NOON as f64;
        let query = Query {
            period: Period::OnBattery,
            app: None,
        };
        engine.record(sample(start + 2., 2., app, 1., true));
        assert_eq!(engine.report(query).unwrap().window, None);
        // More than an hour: the buckets are two minutes long and the last one is half as long.
        let mut minute = |ix: i64, plugged| {
            engine.record(sample(start + ix as f64 * 60. + 2., 2., app, 1., plugged));
            let report = engine.report(query).unwrap();
            let secs = report.buckets.iter().map(|bucket| bucket.secs).sum::<f64>();
            let window = report.window.unwrap();
            ((window.start - NOON) / 60, (window.end - NOON) / 60, secs)
        };
        for ix in 1..=61 {
            assert_eq!(minute(ix, false), (1, ix + 1, ix as f64 * 2.));
        }
        for ix in 62..=70 {
            assert_eq!(minute(ix, true), (1, 62, 122.), "plugged in: not counted");
        }
        let late = engine
            .app_id("/Applications/B.app".into(), "B".into())
            .unwrap();
        engine.record(sample(start + 71. * 60. + 2., 2., late, 1., true));
        let rows = engine.report(query).unwrap().rows;
        let listed: Vec<u32> = rows.iter().map(|row| row.app.id).collect();
        assert_eq!(listed, [app], "B used energy only afterwards");
    }

    #[test]
    fn only_an_app_opened_after_the_last_tick_counts_from_zero() {
        for new in [true, false] {
            let mut engine = Engine::new(Store::in_memory());
            engine.tick();
            engine.coalitions.clear();
            if new {
                engine.newest = 0;
            }
            engine.last_tick = Some(Instant::now() - Duration::from_secs(1));
            engine.tick();
            let own = engine.app_of(std::process::id() as i32).unwrap().id;
            let since_open = engine.live[&own].since_open.energy.total();
            let mut used = engine.samples[0].apps.iter().filter(|(app, _)| *app == own);
            let all = used.any(|(_, energy)| energy.total() > since_open / 2.);
            assert_eq!(all, new && !sys::is_virtual());
        }
    }

    #[test]
    fn a_job_that_ran_between_two_ticks_is_counted() {
        let (mut engine, app) = engine_with_app();
        // macOS keeps the coalitions of its jobs even when they are not running.
        let spent = |id| sys::coalition_usage(id).map_or(0., |usage| usage.energy.total());
        let idle = sys::coalitions()
            .into_iter()
            .find(|(id, tasks)| *tasks == 0 && spent(*id) > 0.);
        let Some((id, tasks)) = idle else {
            assert!(sys::is_virtual(), "no idle job");
            return;
        };
        let usage = Usage::default();
        engine
            .coalitions
            .insert(id, Coalition { app, usage, tasks });
        engine.last_tick = Some(Instant::now() - Duration::from_secs(1));
        engine.tick();
        let used = &engine.samples[0].apps;
        assert!(
            used.iter()
                .any(|(found, energy)| *found == app && energy.total() > 0.)
        );
    }

    #[test]
    fn a_dark_wake_is_not_time_in_use() {
        let (mut engine, app) = engine_with_app();
        for (minute, dark) in [(10., false), (11., true)] {
            let sample = sample(minute * 60. + 2., 2., app, 3., true);
            engine.record(Sample { dark, ..sample });
        }
        engine.save();
        let habits = engine.store.habits(0).unwrap();
        close(habits.today.states[1], 2.);
        assert_eq!(habits.last_charge, Some((660, 50.)));
        let all = Window {
            start: 600,
            step: 120,
            end: 720,
        };
        close(engine.store.buckets(all).unwrap()[0].secs, 4.);
    }
}
