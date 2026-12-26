//! Uses the real window with made-up data and draws it in `target/snapshots`, to look at it.

use std::{
    collections::HashSet,
    fs,
    path::Path,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, HeadlessAppContext, InputEvent as _,
    Modifiers, Role, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, WindowAppearance,
    WindowBounds, WindowOptions,
    assets::Assets,
    component::{TitleBar, WindowExt as _},
    point, px, size,
    test::{TestQueryExt as _, TestWindowExt as _},
};
use jiff::{Timestamp, civil::date, tz::Offset};
use ubattery::{
    dashboard::{Dashboard, bind_keys, keepers},
    engine::{App, Detail, Keeper, Live, Period, Process, Query, Report, Row},
    menubar::{summary, top_apps},
    monitor::Monitor,
    store::{AwakeTime, Bucket, Habits, Window},
    style,
    sys::{Battery, Energy, Usage},
};

/// Wednesday, October 7, 2026, 18:30 in Rome.
const END: i64 = 1_791_390_600;
const DISCHARGING: Battery = Battery {
    percent: 38.,
    plugged: false,
    charging: false,
    minutes_to_full: None,
    minutes_to_empty: Some(201.),
    remaining_wh: 28.1,
    full_wh: 74.5,
    remaining_mah: 2_431.,
    full_mah: 6_434.,
    design_mah: 6_845.,
    health: 94.,
    cycles: 212.,
    design_cycles: Some(1_000.),
    made: Some(date(2025, 6, 11)),
    celsius: Some(30.6),
    volts: 11.42,
    amps: -0.736,
    read_at: Some(END - 24),
};
const CHARGING: Battery = Battery {
    plugged: true,
    charging: true,
    minutes_to_full: Some(72.),
    ..DISCHARGING
};

/// Key, name, joules of CPU, GPU and Neural Engine in the period, processes, whether it is open.
const APPS: [(&str, &str, f64, f64, f64, usize, bool); 14] = [
    (
        "/System/Cryptexes/App/System/Applications/Safari.app",
        "Safari",
        21_400.,
        9_800.,
        0.,
        23,
        true,
    ),
    (
        "/System/Applications/Utilities/Terminal.app",
        "Terminal",
        12_900.,
        320.,
        0.,
        14,
        true,
    ),
    (
        "/opt/homebrew/bin/node dev-server.ts",
        "node · dev-server.ts",
        11_050.,
        0.,
        0.,
        3,
        true,
    ),
    (
        "/System/Library/PrivateFrameworks/SkyLight.framework/Resources/WindowServer",
        "WindowServer",
        5_200.,
        6_300.,
        0.,
        1,
        true,
    ),
    (
        "/System/Applications/Photos.app",
        "Photos",
        3_100.,
        1_900.,
        2_600.,
        4,
        false,
    ),
    (
        "/System/Applications/Music.app",
        "Music",
        2_700.,
        410.,
        0.,
        2,
        true,
    ),
    ("kernel_task", "kernel_task", 2_050., 0., 0., 1, true),
    (
        "/System/Applications/Mail.app",
        "Mail",
        940.,
        130.,
        0.,
        3,
        true,
    ),
    (
        "/System/Applications/Calendar.app",
        "Calendar",
        310.,
        22.,
        0.,
        2,
        true,
    ),
    (
        "/usr/libexec/photoanalysisd",
        "photoanalysisd",
        120.,
        60.,
        480.,
        1,
        true,
    ),
    ("/usr/sbin/bluetoothd", "bluetoothd", 96., 0., 0., 1, true),
    ("/usr/libexec/trustd", "trustd", 41., 0., 0., 1, true),
    (
        "/System/Applications/Notes.app",
        "Notes",
        12.,
        1.4,
        0.,
        1,
        true,
    ),
    ("/usr/libexec/rapportd", "rapportd", 0.4, 0., 0., 1, true),
];

/// macOS translates the names of its apps.
fn here(name: &str) -> &str {
    let names = [
        ("Terminal", "Terminale"),
        ("Photos", "Foto"),
        ("Music", "Musica"),
        ("Calendar", "Calendario"),
        ("Notes", "Note"),
    ];
    let italian = *rust_i18n::locale() == *"it";
    let found = names.iter().find(|pair| italian && pair.0 == name);
    found.map_or(name, |pair| pair.1)
}

/// A believable report: a day of work that charges the Mac during the lunch break, two hours in
/// the evening and the night off.
fn report(query: Query) -> Report {
    let (step, count) = match query.period {
        Period::FiveMinutes => (5, 60),
        Period::Hour => (60, 60),
        Period::OnBattery => (300, 57),
        Period::Day => (1_800, 48),
        Period::Week => (10_800, 56),
    };
    let window = Window {
        start: END - step * count as i64,
        step,
        end: END,
    };
    let offset = Offset::constant(2);
    let wave = |ix: usize, k: f64| 0.55 + 0.45 * (ix as f64 * k).sin().powi(2);
    let hour = |ix: usize| {
        let start = Timestamp::from_second(window.start + ix as i64 * step).unwrap();
        offset.to_datetime(start).hour()
    };
    let awake = |ix: usize| matches!(hour(ix), 8..=12 | 14..=18 | 21..=22);
    let buckets: Vec<Bucket> = (0..count)
        .map(|ix| {
            if !awake(ix) {
                return Bucket::default();
            }
            let secs = step as f64;
            let apps = Energy {
                cpu: 2.9 * wave(ix, 0.7) * secs,
                gpu: 0.9 * wave(ix, 1.3) * secs,
                ane: 0.12 * wave(ix, 0.31) * secs,
            };
            let display = 1.7 * wave(ix, 0.45) * secs;
            let system = apps.total() + display + (1.9 + 0.5 * wave(ix, 0.2)) * secs;
            Bucket {
                secs,
                system,
                display,
                apps,
            }
        })
        .collect();
    // The energies in the list add up to what the chart shows.
    let of_apps: f64 = buckets.iter().map(|bucket| bucket.apps.total()).sum();
    let share = of_apps / APPS.iter().map(|app| app.2 + app.3 + app.4).sum::<f64>();
    let rows: Vec<Row> = APPS
        .iter()
        .enumerate()
        .map(|(ix, &(key, name, cpu, gpu, ane, processes, open))| {
            let today = Energy { cpu, gpu, ane };
            let energy = today.scale(share);
            let watts = today.scale(1. / 17_300.);
            let live = Live {
                rate: Usage {
                    energy: watts,
                    cpu_secs: watts.cpu * 0.6,
                    gpu_secs: watts.gpu * 0.2,
                    wakeups: cpu / 40.,
                    disk_bytes: cpu * 210.,
                    memory: cpu * 90_000. + 9e6,
                    ..Default::default()
                },
                since_open: Usage {
                    energy: today.scale(2.4),
                    open_secs: 93_000. / (ix + 1) as f64,
                    ..Default::default()
                },
                processes,
            };
            let app = App {
                id: ix as u32 + 1,
                key: key.into(),
                name: here(name).into(),
            };
            Row {
                app: Arc::new(app),
                energy,
                live: open.then_some(live),
            }
        })
        .collect();
    let detail = query
        .app
        .and_then(|id| rows.iter().find(|row| row.app.id == id))
        .map(|row| {
            let hidden = row.app.key.starts_with("/usr/") || row.app.name == "WindowServer";
            let count = row.live.map_or(0, |live| live.processes);
            let now = row.live.map_or(0., |live| live.rate.energy.cpu);
            let total = row.live.map_or(0., |live| live.since_open.energy.cpu);
            let secs: f64 = buckets.iter().map(|bucket| bucket.secs).sum();
            Detail {
                row: row.clone(),
                buckets: buckets
                    .iter()
                    .enumerate()
                    .map(|(ix, bucket)| row.energy.scale(bucket.secs / secs * 1.4 * wave(ix, 0.9)))
                    .collect(),
                processes: (0..count.min(12))
                    .map(|ix| Process {
                        pid: 612 + 37 * ix as i32,
                        name: match ix {
                            0 => row.app.name.to_string(),
                            2 => "com.apple.WebKit.GPU".into(),
                            3 => "com.apple.WebKit.Networking".into(),
                            _ => "com.apple.WebKit.WebContent".into(),
                        },
                        energy: (!hidden).then(|| total / f64::from(2 << ix)),
                        power: (!hidden).then(|| now / (2 * ix * ix + 2) as f64),
                    })
                    .collect(),
            }
        });
    let keeper = |row: usize, process: Option<&str>, secs| Keeper {
        app: rows[row].app.clone(),
        processes: process.map(String::from).into_iter().collect(),
        audio: process.is_none(),
        display: false,
        since: END - secs,
    };
    let awake = vec![keeper(1, Some("caffeinate"), 8_200), keeper(5, None, 2_460)];
    let hours = |hours: [f64; 3]| hours.map(|hours| hours * 3_600.);
    let habits = Habits {
        today: AwakeTime {
            levels: hours([0.8, 8.7, 0.]),
            states: hours([9.1, 0.4, 0.]),
        },
        month: AwakeTime {
            levels: hours([14., 121., 42.]),
            states: hours([96., 23., 58.]),
        },
        days: 21.,
        last_charge: Some((END - 17_200, 79.)),
        drain: Some(100. / 30. / 900.),
    };
    Report {
        query,
        at: END,
        battery: Some(DISCHARGING),
        habits,
        now: Bucket {
            secs: 1.,
            system: 8.43,
            display: 1.6,
            apps: Energy {
                cpu: 3.28,
                gpu: 0.99,
                ane: 0.03,
            },
        },
        recent_watts: Some(7.61),
        awake,
        window: Some(window),
        offset,
        buckets,
        rows,
        detail,
        problem: None,
    }
}

struct Screen {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    monitor: Entity<Monitor>,
}

fn ready<T: 'static>(task: gpui_kit::Task<T>) -> T {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(task).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the task is not finished"),
    }
}

impl Screen {
    fn open(width: f32, height: f32) -> Self {
        let mut cx = HeadlessAppContext::with_platform(
            gpui_kit::platform::current_platform(true).text_system(),
            Arc::new(Assets),
            gpui_kit::platform::current_headless_renderer,
        );
        cx.update(gpui_kit::init);
        cx.update(bind_keys);
        // The engine does not start: the reports come from this test.
        let monitor = cx.update(|cx| cx.new(|_| Monitor::new("/dev/null".into())));
        let opening = cx.update(|cx| {
            let bounds = Bounds {
                origin: Default::default(),
                size: size(px(width), px(height)),
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: false,
                show: false,
                ..TitleBar::window_options()
            };
            let monitor = monitor.clone();
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Dashboard::new(monitor, window, cx))
            })
        });
        cx.run_until_parked();
        let (window, _) = ready(opening).unwrap();
        Self {
            cx,
            window,
            monitor,
        }
    }

    fn act(&mut self, act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App)) {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                act(window, cx);
            })
            .unwrap();
        self.cx.run_until_parked();
    }

    fn click(&mut self, label: &str) {
        let label = label.to_owned();
        self.act(move |window, cx| {
            let at = window.find_by_label(&label).bounds().center();
            window.drag(at, at, cx);
        });
        self.act(|_, _| ());
    }

    fn click_at(&mut self, x: f32, y: f32) {
        let at = point(px(x), px(y));
        self.act(move |window, cx| window.drag(at, at, cx));
        self.act(|_, _| ());
    }

    fn shows(&mut self, label: &str) -> bool {
        let mut found = false;
        self.act(|window, _| found = window.try_find_by_label(label).is_some());
        found
    }

    /// The apps in the table, from top to bottom.
    fn names(&mut self) -> Vec<String> {
        let mut names = Vec::new();
        self.act(|window, _| {
            let known = |name: &str| APPS.iter().any(|app| here(app.1) == name);
            let cells = window.find_all_by_role(Role::Cell);
            names = cells
                .iter()
                .filter_map(|cell| cell.label()?.split(", ").next())
                .filter(|name| known(name))
                .map(String::from)
                .collect();
        });
        names
    }

    /// The app of the highlighted row.
    fn selected(&mut self) -> Option<String> {
        let mut name = None;
        self.act(|window, _| {
            let rows = window.find_all_by_role(Role::Row);
            let row = rows.iter().find(|row| row.selected() == Some(true));
            name = row.and_then(|row| Some(row.label()?.split(", ").next()?.to_owned()));
        });
        name
    }

    /// Makes the fake engine answer what the window asked.
    fn answer(&mut self, change: impl FnOnce(&mut Report)) {
        self.cx.update(|cx| {
            self.monitor.update(cx, |monitor, cx| {
                let mut report = report(monitor.query());
                change(&mut report);
                monitor.show(Some(report), cx);
            })
        });
        self.cx.run_until_parked();
    }

    fn query(&mut self) -> Query {
        self.cx.update(|cx| self.monitor.read(cx).query())
    }

    fn ask(&mut self, period: Period, app: Option<u32>) {
        self.cx.update(|cx| {
            self.monitor
                .update(cx, |monitor, cx| monitor.ask(Query { period, app }, cx));
        });
        self.answer(|_| ());
    }

    fn appearance(&mut self, appearance: WindowAppearance) {
        self.cx.update(|cx| style::apply_theme(appearance, cx));
    }

    fn snapshot(&mut self, name: &str) {
        // Icons arrive in the background and the chart grows with an animation.
        for _ in 0..3 {
            self.act(|_, _| ());
            self.cx.advance_clock(Duration::from_secs(1));
            self.cx.run_until_parked();
        }
        self.act(|_, _| ());
        let image = self.cx.capture_screenshot(self.window).unwrap();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/snapshots");
        fs::create_dir_all(&folder).unwrap();
        let name = name.to_owned();
        SAVING.lock().unwrap().push(thread::spawn(move || {
            let colors: HashSet<_> = image.pixels().map(|pixel| pixel.0).collect();
            assert!(colors.len() > 50, "{name}: the window is empty");
            image.save(folder.join(format!("{name}.png"))).unwrap();
        }));
    }
}

/// The pictures of the README: `docs/pictures.swift` frames them.
fn pictures(language: &str) {
    for (theme, appearance) in [
        ("light", WindowAppearance::Light),
        ("dark", WindowAppearance::Dark),
    ] {
        let mut app = Screen::open(1240., 848.);
        app.appearance(appearance);
        app.ask(Period::Day, None);
        app.snapshot(&format!("{language}-window-{theme}"));
        app.ask(Period::Day, Some(1));
        app.snapshot(&format!("{language}-app-{theme}"));
        // A click on the battery tiles.
        app.click_at(560., 110.);
        app.answer(|_| ());
        app.snapshot(&format!("{language}-battery-{theme}"));
    }
}

/// Checking and saving the snapshots is the slow part: it runs in parallel.
static SAVING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

fn main() {
    pictures("en");
    english();
    closing();
    voice_over();
    rust_i18n::set_locale("it");
    pictures("it");
    italian();
    for saving in SAVING.lock().unwrap().drain(..) {
        saving.join().unwrap();
    }
    println!("window: ok");
}

fn english() {
    let mut app = Screen::open(1240., 848.);
    app.snapshot("first-run");
    app.ask(Period::Day, None);
    app.answer(|report| {
        let told =
            "Keeping the Mac awake: Terminal (caffeinate) for 2 h 16 min, Music (audio) for 41 min";
        assert_eq!(keepers(report), told);
    });

    // The first minute after the launch: there is no average yet.
    app.answer(|report| {
        report.recent_watts = None;
        let left = "Battery 38%, 3 h 21 min left according to macOS";
        assert_eq!(summary(report), [left, "Power use now: 8.43 W"]);
    });
    app.snapshot("first-minute");
    app.answer(|_| ());

    // A click on a row opens the details, Esc closes them.
    app.click("WindowServer, windows and display");
    assert_eq!(app.query().app, Some(4));
    app.answer(|_| ());
    app.snapshot("service-details");
    app.act(|window, cx| window.press("escape", cx));
    assert_eq!(app.query().app, None);
    app.answer(|_| ());

    // The battery tiles open the details of the battery, which make room for those of an app.
    app.click_at(560., 110.);
    app.click("21 days");
    app.snapshot("battery-month");
    app.act(|window, cx| {
        let position = point(px(1_060.), px(600.));
        let delta = ScrollDelta::Pixels(point(px(0.), px(-900.)));
        let wheel = ScrollEvent {
            position,
            delta,
            ..Default::default()
        };
        window.dispatch_event(wheel.to_platform_input(), cx);
    });
    app.snapshot("battery-end");
    app.click("Terminal");
    app.answer(|_| ());
    assert!(app.shows("Close details") && !app.shows("21 days"));
    app.click_at(560., 110.);
    assert_eq!(app.query().app, None);
    app.answer(|_| ());
    assert!(app.shows("21 days"));
    app.act(|window, cx| window.press("enter", cx));
    assert!(!app.shows("21 days"), "Return on the tiles closes them");
    app.act(|window, cx| window.press("enter", cx));
    assert!(app.shows("21 days"), "Return on the tiles opens them");
    app.click("Today");
    app.act(|window, cx| window.press("escape", cx));
    assert!(!app.shows("Close details"));

    // Cmd-F answers even now that what had the focus is gone. The search reads descriptions too.
    app.act(|window, cx| window.press("cmd-f", cx));
    app.act(|window, cx| window.input("certificates", cx));
    app.act(|_, _| ());
    assert_eq!(app.names(), ["trustd"]);
    app.act(|window, cx| window.press("cmd-a", cx));
    app.act(|window, cx| window.input("nothing like this", cx));
    app.snapshot("empty-search");
    assert!(app.names().is_empty());
    app.click("Clear search");
    assert!(!app.shows("Clear search"));

    app.click("On battery");
    assert_eq!(app.query().period, Period::OnBattery);
    app.answer(|_| ());
    assert_eq!(app.names()[..3], ["Safari", "Terminal", "WindowServer"]);
    app.click("App");
    assert_eq!(app.names()[..3], ["bluetoothd", "Calendar", "kernel_task"]);
    app.act(|window, cx| window.press("enter", cx));
    assert_eq!(app.names()[..3], ["WindowServer", "trustd", "Terminal"]);
    app.click("Energy (mWh)");

    // The other states: charging, almost empty, no history, never on battery, no battery.
    app.ask(Period::Week, Some(5));
    assert_eq!(app.selected().as_deref(), Some("Photos"));
    app.snapshot("week-closed-app");
    app.act(|window, cx| window.press("escape", cx));
    assert_eq!(app.selected(), None);
    app.ask(Period::FiveMinutes, None);
    app.answer(|report| {
        // The same report, in the menu of the icon.
        let power = "7.61 W on average in the last 5 minutes";
        assert_eq!(summary(report), ["Battery 38%, 3 h 41 min left", power]);
        let apps = top_apps(report);
        assert_eq!(apps.len(), 5);
        assert!(apps.is_sorted_by(|a, b| a.1 >= b.1));
        report.battery = Some(CHARGING);
        assert_eq!(summary(report)[0], "Battery 38%, full in 1 h 12 min");
        report.problem = Some("disk full".into());
    });
    app.snapshot("charging");
    app.ask(Period::OnBattery, None);
    app.answer(|report| {
        report.battery = Some(Battery {
            percent: 9.,
            remaining_wh: 6.7,
            ..DISCHARGING
        });
        (report.window, report.buckets) = (None, Vec::new());
    });
    app.snapshot("never-on-battery");
    app.answer(|report| {
        report.battery = None;
        report.awake.clear();
        assert_eq!(keepers(report), "No app is keeping the Mac awake");
    });
    app.snapshot("no-battery");

    let mut app = Screen::open(800., 680.);
    app.appearance(WindowAppearance::Dark);
    app.ask(Period::Hour, None);
    app.click_at(400., 410.);
    app.snapshot("narrow-chart");
    app.click_at(400., 110.);
    app.snapshot("narrow-battery");
    app.ask(Period::Hour, Some(1));
    app.snapshot("narrow-details");
    // Esc also closes the details opened from the icon in the menu bar.
    app.act(|window, cx| window.press("escape", cx));
    assert_eq!(app.query().app, None);

    // What a 13-inch MacBook Air set to the largest text leaves below the menu bar, with the Dock
    // hidden and in view.
    for height in [628., 546.] {
        let mut app = Screen::open(1024., height);
        app.ask(Period::Day, None);
        app.snapshot("low-display");
        let names = app.names();
        assert!(names.len() >= 3, "no room for the apps: {names:?}");
    }
}

/// What VoiceOver reads. GPUI stops this test if two elements have the same id: people would hear
/// only one of them.
fn voice_over() {
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let monitor = cx.update(|cx| cx.new(|_| Monitor::new("/dev/null".into())));
    let (_, cx) = cx.add_window_view(|window, cx| Dashboard::new(monitor.clone(), window, cx));
    cx.simulate_resize(size(px(1240.), px(848.)));
    cx.simulate_accessibility_activation();
    let hears = |cx: &mut VisualTestContext, app: Option<u32>, words: &[&str]| {
        let query = Query {
            period: Period::Day,
            app,
        };
        let mut report = report(query);
        report.battery = Some(CHARGING);
        if app == Some(14) {
            // macOS took back CPU energy that this service had spent for an app.
            let energy = &mut report.detail.as_mut().unwrap().row.energy;
            (energy.cpu, energy.gpu, energy.ane) = (-0.4, 0., 0.2);
        }
        cx.update(|window, cx| {
            monitor.update(cx, |monitor, cx| {
                monitor.ask(query, cx);
                monitor.show(Some(report), cx);
            });
            window.refresh();
        });
        cx.run_until_parked();
        let tree = cx.update(|window, _| window.debug_a11y_tree_json());
        let tree: serde_json::Value = serde_json::from_str(&tree.unwrap()).unwrap();
        let nodes = tree["nodes"].as_object().unwrap().values();
        let heard: Vec<&str> = nodes
            .flat_map(|node| [&node["aria"]["label"], &node["aria"]["value"]])
            .filter_map(|text| text.as_str())
            .collect();
        for words in words {
            assert!(heard.contains(words), "{words:?} is not in {heard:#?}");
        }
    };
    let tiles = [
        "Power use now: 8.43 W. 5-minute average: 7.61 W",
        "Battery details. Battery 38%, full in 1 h 12 min. Battery health 94%. Charge cycles: 212",
    ];
    hears(cx, None, &tiles);
    hears(cx, None, &["Photos, closed", "Now (mW): –"]);
    cx.simulate_click(point(px(560.), px(110.)), Modifiers::default());
    hears(cx, None, &["Charging", "Charging: 24 min · 4.2%"]);
    hears(cx, Some(7), &["kernel_task"]);
    hears(cx, Some(14), &["Neural Engine: 0.1 mWh, 100%"]);
}

/// Every text has a translation: here we see that it reaches the window, and that it fits.
fn italian() {
    let mut app = Screen::open(800., 680.);
    app.ask(Period::Day, None);
    app.answer(|report| {
        let told =
            "Tengono sveglio il Mac: Terminale (caffeinate) da 2 h 16 min, Musica (audio) da 41 min";
        assert_eq!(keepers(report), told);
        let power = "In media 7,61 W negli ultimi 5 minuti";
        assert_eq!(summary(report), ["Batteria 38%, ancora 3 h 41 min", power]);
    });
    app.snapshot("italian-day");
    app.click("A batteria");
    assert_eq!(app.query().period, Period::OnBattery);
    app.answer(|_| ());
    app.click_at(400., 110.);
    assert!(app.shows("21 giorni") && app.shows("Chiudi i dettagli"));
    app.snapshot("italian-battery");
    app.ask(Period::Week, Some(1));
    app.snapshot("italian-details");
}

/// Somebody opens and closes the window for months without quitting µBattery: nothing of it stays.
fn closing() {
    let mut app = Screen::open(1240., 848.);
    app.ask(Period::Day, None);
    app.act(|window, cx| window.press("cmd-f", cx));
    app.act(|window, cx| window.input("mail", cx));
    let mut search = None;
    app.act(|window, cx| search = window.focused_input(cx));
    let search = search.unwrap().as_input().unwrap().downgrade();
    let report = app.cx.update(|cx| app.monitor.read(cx).report()).unwrap();
    let shown = Arc::downgrade(&report.rows[0].app);
    drop(report);
    app.act(|window, _| window.remove_window());
    // The next reading takes the place of the report that was in the window.
    app.answer(|_| ());
    assert!(shown.upgrade().is_none(), "the rows stay in memory");
    assert!(
        search.upgrade().is_none(),
        "the search field stays in memory"
    );
}
