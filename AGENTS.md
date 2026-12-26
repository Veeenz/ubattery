# Changing µBattery with an AI tool

For the AI, and for the person using it. How to build µBattery and send a change is in
[CONTRIBUTING.md](CONTRIBUTING.md).

## Before you write

- Start from the latest `main`. Check that the issue is still open and that no pull request already solves it.
- Find the cause first. A wrong number is fixed where it is read or added up, not where it is shown.
- Look for what already exists: here first, then in GPUI Kit, then in macOS.

## What goes into a pull request

- One change, and only the lines it needs. Do not reformat, rename or tidy up the code around it.
- No new library without asking in the issue first.
- No new setting unless people asked for it. Whatever interrupts them or starts by itself is off until they turn it on.
- A test for logic that can break. Check that it fails without your change.

## What has to stay true

People trust µBattery with a list of what they run. These rules have no exceptions:

- **AIs can ask, never act.** The MCP server has one tool, `battery_usage`, and it only answers. So does the command in
  the terminal. Nothing there may quit an app, change a setting or write in the history.
- **Nothing goes online.** No requests, no telemetry, no update check.
- **No administrator password.** What only root can read stays unread.
- **Passwords stay out.** They can be in the options, in the title and in the environment of the programs that are
  running. Only the name of a program, the path of the script it runs and the package or script that `npm` runs may
  leave `src/sys.rs`.
- **Nobody loses their history.** A change to the tables in `src/store.rs` comes with the code that converts the files
  people already have. Try it on made-up data, never on a real history.
- **It uses almost no battery.** With the window closed it reads the counters every 10 seconds, updates the number in
  the menu bar, saves once a minute, checks the alerts if they are on and answers questions: nothing else. If you add
  work to a reading, say what µBattery used before and after: its own table has it.

## The code

| File | What it does |
|---|---|
| `src/main.rs` | Chooses between the app, the MCP server and the command in the terminal |
| `src/lib.rs` | Starts the app: window, menus, language |
| `src/sys.rs` | Reads macOS: energy counters, power sensor, battery, processes |
| `src/engine.rs` | At every reading, gives the energy to the apps and prepares what to show |
| `src/monitor.rs` | Takes the readings in the background: every 2 seconds with the window in view, otherwise every 10 |
| `src/store.rs` | The history on disk, in SQLite |
| `src/past.rs` | How the battery was used while µBattery was closed, from the logs of macOS |
| `src/dashboard.rs`, `src/table.rs`, `src/chart.rs`, `src/style.rs` | The window, its table and chart, the shared colors and shapes |
| `src/menubar.rs`, `src/alerts.rs`, `src/login.rs` | The icon in the menu bar, the alerts, opening at login |
| `src/mcp.rs`, `src/cli.rs` | The answers for AIs and for the terminal |
| `src/describe.rs`, `src/format.rs` | What the services of macOS do; numbers, units and times |
| `locales/` | One file for each translation. English is in the code |
| `build.rs` | Makes Cargo notice when a translation changes |
| `tests/window.rs` | Uses the real window with sample data and saves its pictures |
| `docs/pictures.swift` | Turns those pictures into the ones of the README, except those of the menu |
| `docs/README.it.md` | The Italian translation of `README.md`: change them together |
| `bundle.sh`, `bundle/` | Make the app: its icon, its details and the licenses of the libraries |

- The window never waits. Readings, the history and anything slow stay in the background, and the window draws the
  latest report.
- Texts for people are in English inside `t!("…")`, and the same sentence is the key in every file of `locales/`. Change
  them together: a test finds the ones that are missing and the ones left behind.
- Comments are in English and say why, not what. A limit you accept is written
  `// shortcut: <the limit>, <when to change it>`.

## Try it

These run on every pull request:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The Macs of GitHub have macOS 26 and 15, the oldest where µBattery opens. They are virtual, with no battery and no energy
counters: some tests check less there, so run them on your Mac too. The tests also save a picture of every screen in
`target/snapshots`: look at them if you touched the window.

Then use the real app, and the command, with another home folder, so that they do not open your own history:

```bash
./bundle.sh
mkdir -p -m 700 /tmp/ubattery  # the names of your apps end up here
open -n --env HOME=/tmp/ubattery dist/µBattery.app
HOME=/tmp/ubattery target/release/ubattery 1h
```

`cargo run` does open your history, and never the window. Open at Login and Usage Alerts do not follow the home folder:
they are the same as in your own µBattery.

## In the pull request

- Write for somebody who has not read the code: what was wrong, what changes, how you tried it.
- Say on which Mac and macOS you tried it, on battery or plugged in. Add a picture of anything people will see.
- Say what you did not try. Not having a certain Mac is fine, keeping quiet about it is not.
- Keep the title short and about what people will notice.

The person who sends the change has tried it, and can explain it.
