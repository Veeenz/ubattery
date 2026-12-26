//! Read-only MCP server: an AI asks, µBattery answers with what it is measuring.
//!
//! `ubattery mcp` speaks the protocol on stdin and stdout and passes every question to the open
//! app, which has it all ready. If the app is closed it measures by itself, just long enough to
//! answer.

use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    net::Shutdown,
    ops::RangeInclusive,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::Duration,
};

use jiff::Timestamp;
use rust_i18n::t;
use serde_json::{Value, json};

use crate::{
    dashboard::{keepers, period_name},
    describe::{matches, plain, title},
    engine::{Engine, Live, Period, Query, Report, Row, SHORTEST_TICK},
    format,
    menubar::NEGLIGIBLE_WATTS,
    store::Bucket,
    sys::{Battery, Energy},
};

// What describes the server is for the model and stays in English; the answers speak the
// language of the Mac.
const TOOL: &str = "battery_usage";
/// The revision of the protocol where every request says its own version.
const MODERN: &str = "2026-07-28";
/// The revisions that start with `initialize`, newest first. 2025-03-26 is missing: it is the only
/// one that wants several requests in one line.
const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2024-11-05"];
const INSTRUCTIONS: &str = "µBattery measures how much battery every app on this Mac uses. \
    Use `battery_usage` for any question about the battery, time remaining, energy, power in \
    watts, or what heats up, slows down or drains the Mac: one call is enough, no other \
    commands needed.";
pub(crate) const PERIODS: [(&str, Period); 5] = [
    ("5min", Period::FiveMinutes),
    ("1h", Period::Hour),
    ("24h", Period::Day),
    ("7d", Period::Week),
    ("battery", Period::OnBattery),
];
/// Line breaks that are not control characters, and marks that change the direction of the text.
const INVISIBLE: RangeInclusive<char> = '\u{2028}'..='\u{202e}';
/// How many apps to list.
const TOP: usize = 15;
/// Anything smaller is written 0.000.
const SMALLEST: f64 = 0.0005;
/// After this long, no answer is coming.
const PATIENCE: Duration = Duration::from_secs(10);
/// How often to check whether another copy, or another program, has let go of the history.
const WAITING: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

/// The server that the AI starts. It ends when the AI closes stdin.
pub fn run(history: &Path) {
    let input = io::stdin().lock();
    converse(input, io::stdout(), |arguments| ask(history, arguments));
}

fn converse(
    input: impl BufRead,
    mut output: impl Write,
    ask: impl Fn(&Value) -> Result<String, String>,
) {
    // `lines()` would stop for good at the first byte that is not UTF-8.
    for line in input.split(b'\n').map_while(Result::ok) {
        if let Some(reply) = reply(&line, &ask)
            && writeln!(output, "{reply}").is_err()
        {
            return;
        }
    }
}

/// The reply to a JSON-RPC message; `None` for a notification.
fn reply(line: &[u8], ask: impl Fn(&Value) -> Result<String, String>) -> Option<Value> {
    let error = |code: i32, message: &str| json!({"code": code, "message": message});
    let refuse = |error: Value| Some(json!({"jsonrpc": "2.0", "id": null, "error": error}));
    let Ok(request) = serde_json::from_slice::<Value>(line) else {
        return refuse(error(-32700, "Parse error"));
    };
    // Several requests in one line, for example: whoever sent them is waiting for a reply.
    if !request.is_object() {
        return refuse(error(-32600, "Invalid Request"));
    }
    let id = request.get("id")?;
    let params = &request["params"];
    let version = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
    let server =
        json!({"name": "ubattery", "title": "µBattery", "version": env!("CARGO_PKG_VERSION")});
    let complete = |mut result: Value| {
        result["resultType"] = "complete".into();
        result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": server});
        Ok(result)
    };
    let result = match request["method"].as_str() {
        _ if version.is_some_and(|version| version != MODERN) => {
            let mut error = error(-32022, "Unsupported protocol version");
            error["data"] = json!({"supported": [MODERN], "requested": version});
            Err(error)
        }
        Some("server/discover") => complete(json!({
            "supportedVersions": [MODERN],
            "capabilities": {"tools": {}},
            "instructions": INSTRUCTIONS,
            "ttlMs": 3_600_000,
            "cacheScope": "public",
        })),
        Some("initialize") => {
            // The newest that whoever asks can know: somebody who stopped at 2025-03-26 would refuse
            // a later one.
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let known = LEGACY.iter().find(|known| **known <= asked);
            Ok(json!({
                "protocolVersion": known.unwrap_or(&LEGACY[0]),
                "capabilities": {"tools": {}},
                "serverInfo": server,
                "instructions": INSTRUCTIONS,
            }))
        }
        Some("ping") => Ok(json!({})),
        Some("tools/list") => complete(json!({
            "tools": [tool()],
            "ttlMs": 3_600_000,
            "cacheScope": "public",
        })),
        Some("tools/call") if params["name"] == TOOL => {
            let answer = ask(&params["arguments"]);
            let failed = answer.is_err();
            let text = answer.unwrap_or_else(|problem| problem);
            complete(json!({"content": [{"type": "text", "text": text}], "isError": failed}))
        }
        Some("tools/call") => Err(error(-32602, "Unknown tool")),
        _ => Err(error(-32601, "Method not found")),
    };
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
    })
}

fn tool() -> Value {
    json!({
        "name": TOOL,
        "title": "Battery usage",
        "description": "What is using the battery of this Mac, now and over the chosen period: \
            total power, the apps that use the most (CPU, GPU, Neural Engine), the display, what \
            keeps the Mac awake, battery charge, time remaining and health, charging habits. \
            With `app`, the details of one app and its processes. Read-only, answers right away.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "period": {
                    "type": "string",
                    "enum": PERIODS.map(|(name, _)| name),
                    "default": "24h",
                    "description": "How far back to add up the energy. `battery` is the last \
                        stretch without the power adapter.",
                },
                "app": {
                    "type": "string",
                    "description": "Name of the app to look at in detail, or part of it. A macOS \
                        service is also found by what it does, such as `Spotlight`.",
                },
            },
            "additionalProperties": false,
        },
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
        // Otherwise Claude Code looks it up before using it: one more round trip per question.
        "_meta": {"anthropic/alwaysLoad": true},
    })
}

// shortcut: macOS takes paths of up to 103 bytes, move it if a home folder has more than 57.
fn socket(history: &Path) -> PathBuf {
    history.with_file_name("mcp.sock")
}

/// In the app: answers whoever started `ubattery mcp`, as long as it is open.
pub fn serve(engine: Arc<OnceLock<Mutex<Engine>>>, history: &Path) {
    let (socket, history) = (socket(history), history.to_owned());
    thread::spawn(move || {
        let engine = engine.wait();
        let taken = || UnixStream::connect(&socket).is_ok();
        // Another copy answers, the one that has the history: when it quits, both pass to this one.
        while taken() {
            while taken() {
                thread::sleep(WAITING);
            }
            // shortcut: the history knows the apps by other numbers, so details left open can move
            // to another app. Look the app up again by its key if anybody notices.
            let with_history = Engine::open(&history);
            *engine.lock().unwrap() = with_history;
        }
        thread::scope(|scope| {
            // Somebody can be looking at the history with another program: nothing is saved until
            // that program lets go of it.
            scope.spawn(|| {
                while !engine.lock().unwrap().has_history() {
                    thread::sleep(WAITING);
                    if let Some(with_history) = Engine::open_again(&history) {
                        *engine.lock().unwrap() = with_history;
                    }
                }
            });
            fs::remove_file(&socket).ok();
            let Ok(listener) = UnixListener::bind(&socket) else {
                return;
            };
            loop {
                match listener.accept() {
                    // If whoever asked has left, there is nothing to do.
                    Ok((stream, _)) => drop(respond(stream, engine)),
                    // An error that repeats must not keep the CPU busy.
                    Err(_) => thread::sleep(Duration::from_secs(1)),
                }
            }
        });
    });
}

fn respond(mut stream: UnixStream, engine: &Mutex<Engine>) -> io::Result<()> {
    // The question is written right after connecting: somebody who connects and says nothing must
    // not keep the others waiting.
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let arguments = serde_json::from_reader(BufReader::new(&stream))?;
    stream.write_all(&serde_json::to_vec(&answer(engine, &arguments))?)
}

/// Asks the open app or, if it is closed, measures from here.
pub(crate) fn ask(history: &Path, arguments: &Value) -> Result<String, String> {
    let silent = |error| Err(t!("µBattery is not answering: %{error}", error = error).into());
    let refused = match UnixStream::connect(socket(history)) {
        Ok(stream) => return relay(stream, arguments).unwrap_or_else(silent),
        Err(error) => error,
    };
    // Without a history the app knows that it is opened for the first time: do not create one.
    let history = if history.exists() {
        history
    } else {
        Path::new(":memory:")
    };
    let engine = Engine::open_to_answer(history);
    // Some AIs run commands where they cannot reach other apps. An open µBattery has the history.
    if refused.kind() == io::ErrorKind::PermissionDenied && !engine.has_history() {
        return silent(refused);
    }
    let engine = Mutex::new(engine);
    let closed = t!(
        "Note: µBattery is not running. The power comes from a half-second reading, and the app \
         history stops at the last time it was open."
    );
    answer(&engine, arguments).map(|text| format!("{text}\n{closed}"))
}

fn relay(mut stream: UnixStream, arguments: &Value) -> io::Result<Result<String, String>> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(arguments.to_string().as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    Ok(serde_json::from_reader(BufReader::new(stream))?)
}

fn answer(engine: &Mutex<Engine>, arguments: &Value) -> Result<String, String> {
    let period = match &arguments["period"] {
        Value::Null => Period::Day,
        asked => PERIODS
            .iter()
            .find(|(name, _)| asked == name)
            .map(|(_, period)| *period)
            .ok_or_else(|| {
                t!(
                    "unknown period %{asked}: use %{periods}",
                    asked = asked,
                    periods = PERIODS.map(|(name, _)| name).join(", ")
                )
            })?,
    };
    let search = match &arguments["app"] {
        Value::Null => None,
        Value::String(name) if !name.trim().is_empty() => Some(plain(name.trim())),
        _ => return Err(t!("app must be the name of an app, or part of it").into()),
    };

    let report = measure(engine, Query { period, app: None });
    let Some(search) = search else {
        return Ok(text(overview(&report)));
    };
    let mut found: Vec<&Row> = report
        .rows
        .iter()
        .filter(|row| matches(&row.app, &search))
        .collect();
    // The exact name wins, then whoever used the most.
    found.sort_by(|a, b| {
        let partial = |row: &Row| plain(&row.app.name) != search;
        partial(a)
            .cmp(&partial(b))
            .then(b.energy.total().total_cmp(&a.energy.total()))
    });
    let [first, others @ ..] = &found[..] else {
        return Err(t!(
            "no app matching \"%{search}\" is open or used energy in this period",
            search = search
        )
        .into());
    };
    let mut lines = one_app(&measure(
        engine,
        Query {
            period,
            app: Some(first.app.id),
        },
    ));
    if !others.is_empty() {
        let names: Vec<&str> = others
            .iter()
            .take(TOP)
            .map(|row| row.app.name.as_str())
            .collect();
        lines.push(
            t!(
                "Other apps matching \"%{search}\": %{names}.",
                search = search,
                names = names.join(", ")
            )
            .into(),
        );
    }
    Ok(text(lines))
}

/// A fresh reading. Right after opening the history it takes two: the second always gives a report,
/// even on a Mac without sensors.
fn measure(engine: &Mutex<Engine>, query: Query) -> Report {
    loop {
        let mut engine = engine.lock().unwrap();
        engine.tick();
        if let Some(report) = engine.peek(query) {
            return report;
        }
        drop(engine);
        thread::sleep(SHORTEST_TICK);
    }
}

/// Names come from outside: a line break in one of them must not look like one more line.
fn text(lines: Vec<String>) -> String {
    let lines: Vec<String> = lines
        .iter()
        .map(|line| line.replace(|c: char| c.is_control() || INVISIBLE.contains(&c), " "))
        .collect();
    lines.join("\n")
}

// shortcut: one offset for all the times of an answer, ask the time zone for each one if those
// before a clock change must be right.
fn local(report: &Report, secs: i64) -> String {
    let time = report
        .offset
        .to_datetime(Timestamp::from_second(secs).unwrap_or_default());
    time.strftime("%Y-%m-%d %H:%M").to_string()
}

/// "CPU 1.020, GPU 0.193", without the parts that used nothing.
fn chips(energy: Energy) -> String {
    let parts = [
        ("CPU", energy.cpu),
        ("GPU", energy.gpu),
        ("Neural Engine", energy.ane),
    ];
    let used = parts
        .iter()
        .filter(|(name, part)| *name == "CPU" || *part >= SMALLEST);
    used.map(|(name, part)| format!("{name} {:.3}", part.max(0.)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Who used it: the apps, the display and what no sensor attributes.
fn split(of: Bucket) -> String {
    let (apps, parts) = (of.apps.total().max(0.), chips(of.apps));
    let rest = (of.system - of.display - of.apps.total()).max(0.);
    if of.display > 0. {
        t!(
            "apps %{apps} (%{parts}), display %{display}, other hardware %{rest}",
            apps = apps : {:.3},
            parts = parts,
            display = of.display : {:.3},
            rest = rest : {:.3}
        )
    } else {
        t!(
            "apps %{apps} (%{parts}), display and other hardware %{rest}",
            apps = apps : {:.3},
            parts = parts,
            rest = rest : {:.3}
        )
    }
    .into()
}

fn live(live: &Live) -> String {
    let rate = live.rate;
    t!(
        "%{watts} W, CPU %{cpu}%, GPU %{gpu}%, %{wakeups} wakeups/s, disk %{disk} MB/s, \
         memory %{memory} MB, processes %{processes}",
        watts = rate.energy.total().max(0.) : {:.2},
        cpu = rate.cpu_secs.max(0.) * 100. : {:.0},
        gpu = rate.gpu_secs.max(0.) * 100. : {:.0},
        wakeups = rate.wakeups.max(0.) : {:.0},
        disk = rate.disk_bytes.max(0.) / 1e6 : {:.1},
        memory = rate.memory / 1e6 : {:.0},
        processes = live.processes
    )
    .into()
}

/// Watt-hours and, if there is a battery, how much of a full charge they are.
fn spent(report: &Report, joules: f64) -> String {
    let wh = joules.max(0.) / 3_600.;
    match report.battery {
        Some(battery) => t!(
            "%{wh} Wh = %{share}% of a full charge",
            wh = wh : {:.3},
            share = wh / battery.full_wh * 100. : {:.2}
        )
        .into(),
        None => format!("{wh:.3} Wh"),
    }
}

fn now(report: &Report) -> Vec<String> {
    let clock = t!(
        "µBattery, %{time} local time.",
        time = local(report, report.at)
    );
    let mut power = t!(
        "NOW the Mac uses %{watts} W: %{split}.",
        watts = report.now.system : {:.2},
        split = split(report.now)
    )
    .into_owned();
    if let Some(average) = report.recent_watts {
        let average = t!("5-minute average: %{average} W.", average = average : {:.2});
        power = format!("{power} {average}");
    }
    let mut lines = vec![clock.into(), power];
    if let Some(battery) = report.battery {
        let state = match (battery.charging, battery.plugged) {
            (true, _) => t!("charging"),
            (_, true) => t!("plugged in, not charging"),
            _ => t!("in use, unplugged"),
        };
        let charge = t!(
            "BATTERY %{percent}% as shown by macOS (raw charge %{raw}%, %{remaining} of %{full} \
             mAh), %{state}.",
            percent = battery.percent : {:.0},
            raw = battery.remaining_mah / battery.full_mah * 100. : {:.1},
            remaining = battery.remaining_mah : {:.0},
            full = battery.full_mah : {:.0},
            state = state
        );
        let left = time_left(battery, report.left_secs());
        let read = battery.read_at.map_or(t!("Last reading"), |at| {
            let time = format::clock(at, report.offset, true);
            t!("Reading at %{time}, one a minute", time = time)
        });
        let warmth = battery
            .celsius
            .map(|celsius| format!(", {celsius:.1} °C"))
            .unwrap_or_default();
        lines.push(format!(
            "{charge}{left} {read}: {:.2} W, {:.0} mA, {:.2} V{warmth}.",
            battery.watts(),
            battery.amps * 1e3,
            battery.volts,
        ));
    }
    lines.push(format!("{}.", keepers(report)));
    if let Some(problem) = &report.problem {
        lines.push(
            t!(
                "WARNING, the history is not being saved: %{problem}.",
                problem = problem
            )
            .into(),
        );
    }
    lines
}

/// How long is left, as the window says it. An estimate that macOS does not give is left out.
fn time_left(battery: Battery, left: Option<f64>) -> String {
    let macos = |minutes: f64| {
        let time = format::duration(minutes * 60.);
        t!("%{time} estimated by macOS", time = time)
    };
    if let (true, Some(full)) = (battery.charging, battery.minutes_to_full) {
        return format!(" {}", t!("Full charge in %{time}.", time = macos(full)));
    }
    let ours = left.map(|secs| {
        let time = format::duration(secs);
        t!("%{time} at the 5-minute average", time = time)
    });
    let times: Vec<_> = ours
        .into_iter()
        .chain(battery.minutes_to_empty.map(macos))
        .collect();
    if times.is_empty() {
        return String::new();
    }
    let times = times.join(", ");
    let left = if battery.plugged {
        t!(
            "Time remaining if you unplug it now: %{times}.",
            times = times
        )
    } else {
        t!("Time remaining: %{times}.", times = times)
    };
    format!(" {left}")
}

/// How the battery is used and how much it has aged.
fn battery_lines(report: &Report, battery: Battery) -> Vec<String> {
    let mut lines = Vec::new();
    let habits = report.habits;
    let mut used = vec![(t!("TODAY"), habits.today)];
    if habits.days > 1. {
        used.push((t!("LAST %{n} DAYS", n = habits.days), habits.month));
    }
    for (when, awake) in used {
        let [unplugged, charging, plugged] = awake.states.map(|secs| secs / 3_600.);
        let [low, middle, high] = awake.levels.map(|secs| secs / 3_600.);
        lines.push(
            t!(
                "%{when} with the Mac awake: %{unplugged} h on battery, %{charging} h \
                 charging, %{plugged} h plugged in but not charging; by charge level: \
                 %{low} h below 40%, %{middle} h between 40 and 80%, %{high} h above 80%.",
                when = when,
                unplugged = unplugged : {:.1},
                charging = charging : {:.1},
                plugged = plugged : {:.1},
                low = low : {:.1},
                middle = middle : {:.1},
                high = high : {:.1}
            )
            .into(),
        );
    }
    if let Some((at, percent)) = habits.last_charge.filter(|_| !battery.plugged) {
        lines.push(
            t!(
                "Last charge: %{percent}%, %{time}.",
                percent = percent : {:.0},
                time = local(report, at)
            )
            .into(),
        );
    }
    if let Some(advised) = report.advised_secs() {
        lines.push(
            t!(
                "Recommended time on battery: at least %{time} a day.",
                time = format::duration(advised)
            )
            .into(),
        );
    }
    let mut health = vec![
        t!(
            "%{health}% (System Settings can differ by a few points)",
            health = battery.health : {:.0}
        ),
        t!(
            "raw capacity %{share}% of the %{design} mAh design capacity",
            share = battery.full_mah / battery.design_mah * 100. : {:.1},
            design = battery.design_mah : {:.0}
        ),
        match battery.design_cycles {
            Some(design) => t!(
                "charge cycles %{cycles} of %{design}",
                cycles = battery.cycles : {:.0},
                design = design : {:.0}
            ),
            None => t!("charge cycles %{cycles}", cycles = battery.cycles : {:.0}),
        },
    ];
    health.extend(battery.made.map(|made| t!("made on %{date}", date = made)));
    lines.push(t!("HEALTH: %{facts}.", facts = health.join(", ")).into());
    lines
}

fn overview(report: &Report) -> Vec<String> {
    let mut lines = now(report);
    if let Some(battery) = report.battery {
        lines.extend(battery_lines(report, battery));
    }

    let mut open: Vec<(&Row, Live)> = report
        .rows
        .iter()
        .filter_map(|row| Some((row, row.live?)))
        .collect();
    let watts = |live: &Live| live.rate.energy.total();
    open.sort_by(|(_, a), (_, b)| watts(b).total_cmp(&watts(a)));
    lines.push(
        t!(
            "APPS USING THE MOST POWER NOW, out of %{n} open, macOS services included:",
            n = open.len()
        )
        .into(),
    );
    let busy = open
        .iter()
        .filter(|(_, live)| watts(live) >= NEGLIGIBLE_WATTS)
        .take(TOP);
    lines.extend(busy.map(|(row, open)| format!("- {}: {}", title(&row.app), live(open))));

    let Some(window) = report.window else {
        lines.push(nothing_measured(report));
        return lines;
    };
    let total = report.total();
    lines.push(
        t!(
            "%{period}, from %{start}, measured for %{time}: %{spent}, %{watts} W on average. \
             In Wh: %{split}.",
            period = period_name(report).to_uppercase(),
            start = local(report, window.start),
            time = format::usage(total.secs),
            spent = spent(report, total.system),
            watts = total.system / total.secs.max(f64::MIN_POSITIVE) : {:.2},
            split = split(total.scale(1. / 3_600.))
        )
        .into(),
    );
    let mut rows: Vec<&Row> = report
        .rows
        .iter()
        .filter(|row| row.energy.total() / 3_600. >= SMALLEST)
        .collect();
    rows.sort_by(|a, b| b.energy.total().total_cmp(&a.energy.total()));
    let (top, others) = rows.split_at(rows.len().min(TOP));
    lines.push(
        t!("APPS THAT USED THE MOST ENERGY IN THIS PERIOD, with the Wh of each part:").into(),
    );
    lines.extend(top.iter().map(|row| {
        let closed = if row.live.is_none() {
            t!(", now closed")
        } else {
            "".into()
        };
        let energy = row.energy.scale(1. / 3_600.);
        format!(
            "- {}: {} ({}){closed}",
            title(&row.app),
            spent(report, row.energy.total()),
            chips(energy)
        )
    }));
    if !others.is_empty() {
        let joules = others.iter().map(|row| row.energy.total()).sum();
        lines.push(
            t!(
                "- %{n} more: %{spent}",
                n = others.len(),
                spent = spent(report, joules)
            )
            .into(),
        );
    }
    lines.extend(timeline(report, |ix| report.buckets[ix].system));
    lines
}

/// The only period that can be empty is the one on battery.
fn nothing_measured(report: &Report) -> String {
    t!(
        "%{period}: µBattery has not measured the Mac on battery in the last 7 days.",
        period = period_name(report)
    )
    .into()
}

/// How much of what all apps used is of one of them. macOS can take back the energy of a service:
/// what is below zero counts as nothing.
fn share(app: &Row, all: &[Row]) -> f64 {
    let used = |row: &Row| row.energy.total().max(0.);
    let all: f64 = all.iter().map(used).sum();
    used(app) / all.max(f64::MIN_POSITIVE) * 100.
}

fn one_app(report: &Report) -> Vec<String> {
    let mut lines = now(report);
    let Some(detail) = &report.detail else {
        return lines;
    };
    let row = &detail.row;
    lines.push(format!("APP {}: {}", title(&row.app), row.app.key));
    match &row.live {
        Some(open) => {
            let since = open.since_open;
            // In the answers a dot is only for decimals.
            let time = format::usage(since.open_secs).replace(&*t!(","), "");
            lines.push(t!("Now: %{live}.", live = live(open)).into());
            lines.push(
                t!(
                    "Since launch, %{time} with the Mac awake: %{spent}, %{watts} W on average.",
                    time = time,
                    spent = spent(report, since.energy.total()),
                    watts = since.energy.total().max(0.) / since.open_secs.max(1.) : {:.2}
                )
                .into(),
            );
        }
        None => lines.push(t!("It is closed now.").into()),
    }
    lines.push(if report.window.is_none() {
        nothing_measured(report)
    } else {
        t!(
            "%{period}, measured for %{time}: %{spent}, %{share}% of what all apps used. \
             In Wh: %{parts}.",
            period = period_name(report),
            time = format::usage(report.total().secs),
            spent = spent(report, row.energy.total()),
            share = share(row, &report.rows) : {:.1},
            parts = chips(row.energy.scale(1. / 3_600.))
        )
        .into()
    });
    if !detail.processes.is_empty() {
        lines.push(t!("PROCESSES USING THE MOST POWER, CPU only:").into());
    }
    lines.extend(detail.processes.iter().map(|process| {
        let watts = process
            .power
            .map(|watts| format!("{:.2} W", watts.max(0.)).into());
        let total = process
            .energy
            .map(|joules| t!("%{wh} Wh since launch", wh = joules / 3_600. : {:.3}));
        let known: Vec<_> = watts.into_iter().chain(total).collect();
        let known = if known.is_empty() {
            t!("cannot be measured")
        } else {
            known.join(", ").into()
        };
        format!("- pid {} {}: {known}", process.pid, process.name)
    }));
    lines.extend(timeline(report, |ix| detail.buckets[ix].total()));
    lines
}

/// Average power over a dozen stretches, without those where nothing was measured.
fn timeline(report: &Report, joules: impl Fn(usize) -> f64) -> Option<String> {
    let window = report.window?;
    let measured = report
        .buckets
        .iter()
        .filter(|bucket| bucket.secs > 0.)
        .count();
    let size = measured.div_ceil(12).max(1);
    let time = |ix: usize| {
        let start = window.start + ix as i64 * window.step;
        let clock = format::clock(start, report.offset, window.step < 60);
        if window.end - window.start > 86_400 {
            format!("{} {clock}", format::day(start, report.offset))
        } else {
            clock
        }
    };
    let points = (0..window.count()).step_by(size).filter_map(|first| {
        let group = first..(first + size).min(window.count());
        let secs: f64 = group.clone().map(|ix| report.buckets[ix].secs).sum();
        let watts = group.map(&joules).sum::<f64>().max(0.) / secs;
        (secs > 0.).then(|| format!("{} {watts:.2}", time(first)))
    });
    let every = format::duration((window.step * size as i64) as f64);
    let points = points.collect::<Vec<_>>().join("; ");
    Some(
        t!(
            "TREND in W, average over the %{time} after each time shown: %{points}.",
            time = every,
            points = points
        )
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use std::{env, os::unix::fs::PermissionsExt as _, process, time::Instant};

    use super::*;
    use crate::{engine::App, store::Store};

    #[test]
    fn speaks_both_generations_of_the_protocol() {
        let ask = |arguments: &Value| match arguments["app"].as_str() {
            Some(name) => Err(format!("{name} is not here")),
            None => Ok("all good".to_owned()),
        };
        let send = |method: &str, params: Value| {
            let request = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
            let reply = reply(request.to_string().as_bytes(), ask).unwrap();
            assert_eq!(
                (&reply["jsonrpc"], &reply["id"]),
                (&json!("2.0"), &json!(7))
            );
            assert!(!reply.to_string().contains('\n'), "one line per message");
            reply
        };
        let version =
            |version: &str| json!({"_meta": {"io.modelcontextprotocol/protocolVersion": version}});

        for (asked, answered) in [
            ("2025-06-18", "2025-06-18"),
            ("2025-03-26", "2024-11-05"),
            ("2099-01-01", LEGACY[0]),
            ("2024-10-07", LEGACY[0]),
        ] {
            let reply = send("initialize", json!({"protocolVersion": asked}));
            assert_eq!(reply["result"]["protocolVersion"], answered);
        }
        assert_eq!(send("ping", json!({}))["result"], json!({}));
        let discover = send("server/discover", version(MODERN));
        assert_eq!(discover["result"]["supportedVersions"], json!([MODERN]));
        let refused = send("tools/list", version("1900-01-01"));
        assert_eq!(refused["error"]["code"], -32022);
        assert_eq!(refused["error"]["data"]["requested"], "1900-01-01");

        let list = &send("tools/list", version(MODERN))["result"];
        assert_eq!(
            (&list["resultType"], &list["ttlMs"]),
            (&json!("complete"), &json!(3_600_000))
        );
        assert_eq!(list["tools"].as_array().unwrap().len(), 1);
        assert_eq!(list["tools"][0]["annotations"]["readOnlyHint"], true);

        let good = &send("tools/call", json!({"name": TOOL}))["result"];
        assert_eq!(
            (&good["content"][0]["text"], &good["isError"]),
            (&json!("all good"), &json!(false))
        );
        let bad = &send(
            "tools/call",
            json!({"name": TOOL, "arguments": {"app": "X"}}),
        )["result"];
        assert_eq!(
            (&bad["content"][0]["text"], &bad["isError"]),
            (&json!("X is not here"), &json!(true))
        );
        assert_eq!(
            send("tools/call", json!({"name": "shut_down"}))["error"]["code"],
            -32602
        );
        assert_eq!(send("resources/list", json!({}))["error"]["code"], -32601);

        assert_eq!(reply(b"{", ask).unwrap()["error"]["code"], -32700);
        assert_eq!(reply(b"[]", ask).unwrap()["error"]["code"], -32600);
        let notification = br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert_eq!(reply(notification, ask), None);

        // A line that is not even text gets its error, and the next one its answer.
        let lines = b"\xff\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n";
        let mut replies = Vec::new();
        converse(&lines[..], &mut replies, ask);
        let replies = String::from_utf8(replies).unwrap();
        let replies: Vec<&str> = replies.lines().collect();
        assert_eq!(replies.len(), 2, "{replies:?}");
        assert!(replies[0].contains("-32700") && replies[1].contains("\"result\":{}"));
    }

    #[test]
    fn only_known_times_are_told() {
        let told = |charging, plugged, full, empty, left| {
            let battery = Battery {
                charging,
                plugged,
                minutes_to_full: full,
                minutes_to_empty: empty,
                ..Default::default()
            };
            time_left(battery, left)
        };
        let ours = "10 h at the 5-minute average";
        for (answer, expected) in [
            (
                told(true, true, Some(118.), None, Some(36e3)),
                " Full charge in 1 h 58 min estimated by macOS.".to_owned(),
            ),
            (
                told(true, true, None, None, Some(36e3)),
                format!(" Time remaining if you unplug it now: {ours}."),
            ),
            (
                told(false, false, None, Some(201.), Some(36e3)),
                format!(" Time remaining: {ours}, 3 h 21 min estimated by macOS."),
            ),
            (
                told(false, false, None, Some(201.), None),
                " Time remaining: 3 h 21 min estimated by macOS.".to_owned(),
            ),
            (told(false, false, None, None, None), String::new()),
        ] {
            assert_eq!(answer, expected);
        }
    }

    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(30), "never: {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Opens the app without its window.
    fn open(history: &Path) -> Arc<OnceLock<Mutex<Engine>>> {
        let engine = Arc::new(OnceLock::from(Mutex::new(Engine::open(history))));
        serve(engine.clone(), history);
        engine
    }

    /// Really measures this Mac, first with the app closed and then with the app open.
    #[test]
    fn answers_with_the_app_open_or_closed() {
        let folder = env::temp_dir().join(format!("ubattery-mcp-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let history = folder.join("history.sqlite");
        let listens = || UnixStream::connect(socket(&history)).is_ok();

        let alone = ask(&history, &json!({})).unwrap();
        let closed = "\nNote: µBattery is not running.";
        assert!(
            alone.contains("NOW the Mac uses") && alone.contains(closed),
            "{alone}"
        );
        assert!(alone.contains("the Mac awake"), "{alone}");
        // With a single reading, the average is that reading.
        let now = alone.split("NOW the Mac uses ").nth(1).unwrap();
        let now = now.split(" W").next().unwrap();
        assert!(alone.contains(&format!(", {now} W on average")), "{alone}");
        if let Some(battery) = crate::sys::battery() {
            let health = format!("HEALTH: {:.0}% (System Settings", battery.health);
            assert!(alone.contains(&health), "{alone}");
        }
        assert!(!alone.contains("5-minute average"), "too early: {alone}");
        assert!(!history.exists(), "asking creates nothing");

        open(&history);
        wait_for("the app listens", listens);
        let _silent = UnixStream::connect(socket(&history)).unwrap();
        let started = Instant::now();
        for (name, _) in PERIODS {
            let answer = ask(&history, &json!({"period": name})).unwrap();
            assert!(answer.contains("APPS USING THE MOST POWER NOW"), "{answer}");
            assert!(!answer.contains(closed), "the app answered: {answer}");
        }
        assert!(
            started.elapsed() < PATIENCE,
            "a silent connection blocks the others"
        );
        let kernel = ask(&history, &json!({"app": "Kernel_task", "period": "5min"})).unwrap();
        assert!(
            kernel.contains("APP kernel_task") && kernel.contains("- pid 0 "),
            "{kernel}"
        );
        // Plugged in, there may be nothing to count: zero would look like a measure.
        let kernel = ask(
            &history,
            &json!({"app": "kernel_task", "period": "battery"}),
        )
        .unwrap();
        assert!(
            kernel.contains(", measured for ") || kernel.contains("has not measured the Mac"),
            "{kernel}"
        );
        for wrong in [
            json!({"period": "1 month"}),
            json!({"app": 3}),
            json!({"app": "does not exist"}),
        ] {
            assert!(ask(&history, &wrong).is_err(), "{wrong}");
        }
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_refused_socket_does_not_mean_closed() {
        let folder = env::temp_dir().join(format!("ubattery-refused-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let history = folder.join("history.sqlite");
        let app = Engine::open(&history);
        // The socket stays there after the app quits.
        let _socket = UnixListener::bind(socket(&history)).unwrap();
        fs::set_permissions(socket(&history), fs::Permissions::from_mode(0o400)).unwrap();
        let open = ask(&history, &json!({}));
        drop(app);
        let closed = ask(&history, &json!({}));
        fs::remove_dir_all(&folder).unwrap();
        assert!(open.unwrap_err().contains("is not answering"));
        assert!(closed.unwrap().contains("µBattery is not running"));
    }

    #[test]
    fn a_question_leaves_the_history_as_it_is() {
        let folder = env::temp_dir().join(format!("ubattery-asked-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let history = folder.join("history.sqlite");
        drop(Store::open(&history).unwrap());
        let before = fs::read(&history).unwrap();
        // It knows neither the apps that are open now nor the battery of the last days.
        let answer = ask(&history, &json!({})).unwrap();
        assert!(answer.contains("is not running"), "{answer}");
        assert!(fs::read(&history).unwrap() == before);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_history_is_saved_as_soon_as_a_viewer_lets_go_of_it() {
        let folder = env::temp_dir().join(format!("ubattery-viewer-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let history = folder.join("history.sqlite");
        drop(Store::open(&history).unwrap());
        let viewer = rusqlite::Connection::open(&history).unwrap();
        let read = |row: &rusqlite::Row| row.get::<_, i64>(0);
        viewer
            .query_row("SELECT count(*) FROM app", [], read)
            .unwrap();
        let engine = open(&history);
        let has_history = || engine.wait().lock().unwrap().has_history();
        assert!(!has_history(), "the viewer has it");
        drop(viewer);
        wait_for("the history is on disk again", has_history);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_share_goes_from_nothing_to_everything() {
        let shares = |app, others| {
            let rows = [app, others].map(|cpu| Row {
                app: Arc::new(App {
                    id: 0,
                    key: String::new(),
                    name: String::new(),
                }),
                energy: Energy {
                    cpu,
                    ..Default::default()
                },
                live: None,
            });
            share(&rows[0], &rows)
        };
        assert_eq!(shares(1., 3.), 25.);
        assert_eq!(shares(30., -25.), 100.);
        assert_eq!(shares(5., -5.), 100.);
        assert_eq!(shares(-6., 10.), 0.);
        assert_eq!(shares(0., 0.), 0.);
    }

    #[test]
    fn a_name_cannot_look_like_another_line() {
        let lines = ["a\nb", "c\u{2028}d", "e\u{202e}f"].map(str::to_owned);
        assert_eq!(text(lines.into()), "a b\nc d\ne f");
    }

    #[test]
    fn a_second_copy_takes_over_when_the_first_quits() {
        const HISTORY: &str = "UBATTERY_HISTORY";
        if let Some(history) = env::var_os(HISTORY) {
            // The first copy, started below, waits to be closed.
            let _engine = open(Path::new(&history));
            io::stdin().read_line(&mut String::new()).unwrap();
            return;
        }
        let folder = env::temp_dir().join(format!("ubattery-copies-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let history = folder.join("history.sqlite");
        let mut first = process::Command::new(env::current_exe().unwrap())
            .arg("a_second_copy_takes_over_when_the_first_quits")
            .env(HISTORY, &history)
            .stdin(process::Stdio::piped())
            .stdout(process::Stdio::null())
            .spawn()
            .unwrap();
        wait_for("the first copy answers", || {
            UnixStream::connect(socket(&history)).is_ok()
        });

        let second = open(&history);
        let problem = || {
            let query = Query {
                period: Period::FiveMinutes,
                app: None,
            };
            measure(second.wait(), query).problem
        };
        assert!(problem().is_some(), "the first copy has the history");
        // Closing its stdin is enough.
        first.wait().unwrap();
        wait_for("the history passes to the second", || problem().is_none());
        wait_for("the second copy answers", || {
            ask(&history, &json!({})).is_ok_and(|answer| !answer.contains("is not running"))
        });
        fs::remove_dir_all(&folder).unwrap();
    }
}
