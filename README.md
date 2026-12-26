<p align="center">
  <b>English</b> ·
  <a href="docs/README.it.md">Italiano</a>
</p>

<div align="center">

<img src="docs/images/icon.png" width="128" height="128" alt="">

# µBattery

**See which apps drain your Mac's battery, and by how much.**

A menu bar app for Apple silicon Macs, written in Rust. It reads the energy counters macOS already keeps, runs without
administrator rights and never goes online. Claude Code, Codex and other AI tools can [ask it too](#ask-your-ai-mcp),
through a read-only MCP server.

[![CI](https://img.shields.io/github/actions/workflow/status/Veeenz/ubattery/ci.yml?branch=main&label=CI&labelColor=232326)](https://github.com/Veeenz/ubattery/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Veeenz/ubattery?label=release&labelColor=232326&color=15803d)](https://github.com/Veeenz/ubattery/releases/latest)
[![macOS 15 or later on Apple silicon](https://img.shields.io/badge/macOS_15+-Apple_silicon-3d3d44?labelColor=232326)](#install)
[![MIT license](https://img.shields.io/badge/license-MIT-3d3d44?labelColor=232326)](LICENSE)

[![Download for macOS](https://img.shields.io/badge/Download_for_macOS-15803d?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/Veeenz/ubattery/releases/latest/download/uBattery.dmg)

Free and open source, [written with AI](#written-with-ai).<br>
Apple has not checked it, so macOS blocks it the first time: [here is how to open it](#install).

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/window-dark.png">
  <img src="docs/images/window-light.png" width="100%" alt="The µBattery window: the Mac uses 8.43 W now, the battery is at 38% with 3 h 41 min left. A chart splits the last 24 hours into apps, display and other hardware, and a table lists every app with its watts, energy and share of a charge.">
</picture>

<p align="center"><sub>Drawn by the app's own code with sample data, like every picture on this page.</sub></p>

<table align="center">
  <tr>
    <td align="center" width="50%"><b>0.01% of your battery a day</b><br>is what µBattery uses with its window closed</td>
    <td align="center" width="50%"><b>1% apart</b><br>from the battery's own count of what the Mac used</td>
  </tr>
  <tr>
    <td align="center"><b>7 days of history</b><br>for every app, in watts and watt-hours</td>
    <td align="center"><b>9 MB to download</b><br>and nothing else to install</td>
  </tr>
</table>

## What it shows

- **How much battery each app used.** In the picture above, Safari used 18% of a full charge in 24 hours: 13,639 mWh, or
  13.6 Wh. You can switch to the last 5 minutes, hour or 7 days, or to the time since you unplugged. An app's helper
  processes are counted with it.
- **Where the rest goes.** The display is measured on its own, if your Mac has a sensor for it: not every model does.
  What is left (memory, storage, Wi-Fi, ports) is shown as other hardware.
- **What an app is doing.** Click it to see its use over time and, while it's open, its processes, CPU wakeups, disk and
  memory.
- **How the battery is doing.** Time left at the current rate, real capacity, health, cycles and temperature, plus how
  long it stayed below 40%, above 80% or plugged in while the Mac was awake.
- **What keeps the Mac awake.** Which app, through which process, and for how long.
- **Names you can understand.** `mds_stores` is labeled "Spotlight index", and `node` shows the script it's running.

Watts say how fast the battery drains: at 8 W, the 74.5 Wh battery in the picture goes from full to empty in about 9
hours. If an app you don't need is near the top, quit it and see if the watts drop. µBattery never quits anything
itself, and in a browser it can't tell you which tab is to blame.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/app-dark.png">
    <img src="docs/images/app-light.png" width="400" alt="The details of one app: watts now, energy in the period and since launch, a chart of the last 24 hours, and its activity.">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/battery-dark.png">
    <img src="docs/images/battery-light.png" width="400" alt="The details of the battery: raw charge, capacity in mAh, power, current, voltage and temperature, then how long it stayed at each charge level today.">
  </picture>
</p>

<p align="center"><sub>Click an app, or the battery, to see its details.</sub></p>

### Doesn't my Mac already show this?

Only in part. **System Settings › Battery** charts the whole Mac, without naming apps. The battery menu lists the apps
using significant energy, but not how much they use. Activity Monitor has "Energy Impact", a score with no unit that
goes back 12 hours at most: it ranks apps, but doesn't say how much battery each one used. µBattery gives watts and
watt-hours for every app, keeps them for a week and shows them as a share of a full charge.

### In the menu bar

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/menu-dark.png">
    <img src="docs/images/menu-light.png" width="420" alt="The menu of the icon, which shows 8.4 W: battery at 38% with 3 h 41 min left, the five apps using the most energy with their watts, and the two that keep the Mac awake.">
  </picture>
</p>

The icon shows how many watts the Mac is using right now. Its menu lists the apps that used the most in the last 5
minutes, with their average watts: click one to open its details. When you close the window, µBattery leaves the Dock
and keeps measuring until you choose **Quit µBattery**.

The same menu has two options, both off until you turn them on:

- **Open at Login** opens µBattery when you log in, without its window.
- **Usage Alerts** tell you, only on battery, when an app uses a lot (2 W or more on average over 5 minutes, and at
  least a fifth of what the Mac uses) or keeps the Mac awake for 15 minutes with the display off without playing sound.
  macOS asks for your permission the first time. You can change your mind in **System Settings › Notifications**. A Mac
  without a battery does not have this one.

## Install

You need a Mac with an Apple chip, not Intel, and macOS 15 or later: **Apple menu › About This Mac** shows both. So far
µBattery has been tested on one real Mac only, a MacBook Pro with M6 and macOS 27. On macOS 15 and 26 it has run only on
the virtual Macs of GitHub, which have no battery and no energy counters. If a number is missing or looks wrong on yours,
please [send its readings](https://github.com/Veeenz/ubattery/issues/new?template=mac_report.yml).

1. [Download uBattery.dmg](https://github.com/Veeenz/ubattery/releases/latest/download/uBattery.dmg), open it and drag
   µBattery into Applications. Download it only from this repository: copies elsewhere don't come from this project.
2. Open µBattery. macOS blocks it and says that Apple could not verify it is free of malware, as it does with every
   downloaded app that Apple has not checked. Click **Done**, not Move to Trash.
3. Open **System Settings › Privacy & Security**, scroll down to **Security** and click **Open Anyway** next to
   µBattery. The button is there for about an hour after step 2.
4. Click **Open Anyway** again in the window that appears, then enter your password or use Touch ID. The password goes
   to macOS: µBattery never sees it.
5. Look for the icon in the menu bar. The chart starts empty and fills up as µBattery runs.

macOS asks this once for every version, because µBattery is not notarized by Apple.

<details>
<summary><b>Why isn't it notarized, and how can I trust it?</b></summary>

<br>

Apple scans notarized apps for malware. Notarizing one takes a paid Apple Developer membership, $99 a year, and this
project does not have one.

What you can check instead is where the file comes from. GitHub builds every release from the code you see here and
signs a record of it. With [GitHub's command line tool](https://cli.github.com), after `gh auth login`:

```bash
gh attestation verify ~/Downloads/uBattery.dmg --repo Veeenz/ubattery
```

It tells you which workflow built the file, and from which version of this repository. If you would rather not trust a
download at all, build it yourself with the steps below: you need Rust and Xcode.

</details>

<details>
<summary><b>No Open Anyway button, or macOS says the app is damaged</b></summary>

<br>

First check that the download is intact. This has to print the same SHA-256 that GitHub shows next to `uBattery.dmg` in
the [release](https://github.com/Veeenz/ubattery/releases/latest). If it does not, download it again:

```bash
shasum -a 256 ~/Downloads/uBattery.dmg
```

If they are the same, remove the mark that macOS puts on downloaded files, from this app only:

```bash
xattr -dr com.apple.quarantine "/Applications/µBattery.app"
```

</details>

<details>
<summary><b>Build it from source</b></summary>

<br>

You need [Rust](https://rustup.rs) 1.100 or later and Xcode 26 or later, the whole app and not just the command line
tools.

```bash
git clone https://github.com/Veeenz/ubattery.git
cd ubattery
./bundle.sh
open dist/µBattery.app
```

What you build on your own Mac opens without any warning.

</details>

<details>
<summary><b>Update or remove it</b></summary>

<br>

To update, quit µBattery and replace it with the new one: the history stays. µBattery never goes online, so it can't
tell you about new versions. To hear about them, choose **Watch › Custom › Releases** at the top of this page.

To remove it, turn off **Open at Login**, quit it, and delete the app together with
`~/Library/Application Support/uBattery`. If you made the link for the terminal, delete that too.

</details>

## Ask your AI (MCP)

If you use Claude, Codex or another AI tool that supports [MCP](https://modelcontextprotocol.io), it can read the same
numbers. Ask in your own words:

> What is draining my battery?<br>
> How much did Safari use since I unplugged?<br>
> What is keeping my Mac awake?

First [install µBattery](#install) and open it once. Then, for Claude Code:

```bash
claude mcp add --scope user ubattery -- "/Applications/µBattery.app/Contents/MacOS/ubattery" mcp
```

For Codex:

```bash
codex mcp add ubattery -- "/Applications/µBattery.app/Contents/MacOS/ubattery" mcp
```

Type `/mcp` in either one to see that it's connected. For Grok Build (formerly Cursor), add this to
`~/.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "ubattery": {
      "command": "/Applications/µBattery.app/Contents/MacOS/ubattery",
      "args": ["mcp"]
    }
  }
}
```

<details>
<summary><b>Claude Desktop and other MCP clients</b></summary>

<br>

In Claude Desktop the same lines go in `~/Library/Application Support/Claude/claude_desktop_config.json`: quit Claude,
add them, then open it again. Most other clients take them in a file of their own. If the file already has an
`mcpServers`, add only the `ubattery` part to it.

</details>

There is one tool, `battery_usage`, and it's read-only: your AI can't quit an app or change a setting with it. It takes
a `period` (`5min`, `1h`, `24h`, `7d`, or `battery` for the time since you unplugged) and the name of an `app`.

## In the terminal

The app is also a command. Link it once into a folder on your `PATH`, such as Homebrew's:

```bash
ln -s "/Applications/µBattery.app/Contents/MacOS/ubattery" /opt/homebrew/bin/
```

| Command | What it answers |
|---|---|
| `ubattery` | Battery, watts now, what keeps the Mac awake, top apps of the last 24 hours |
| `ubattery 1h` | The same for the last hour. Also `5min`, `7d` and `battery` (since you unplugged) |
| `ubattery 7d safari` | Only Safari, over the last 7 days, with its processes and its trend |

<details>
<summary><b>What an answer looks like</b></summary>

<br>

This is also what your AI gets. The dots stand for what is left out here.

```text
µBattery, 2026-10-07 18:30 local time.
NOW the Mac uses 8.43 W: apps 4.300 (CPU 3.280, GPU 0.990, Neural Engine 0.030), display 1.600, other hardware 2.530. 5-minute average: 7.61 W.
BATTERY 38% as shown by macOS (raw charge 37.8%, 2431 of 6434 mAh), in use, unplugged. Time remaining: 3 h 41 min at the 5-minute average, 3 h 21 min estimated by macOS. …
Keeping the Mac awake: Terminal (caffeinate) for 2 h 16 min, Music (audio) for 41 min.
…
APPS USING THE MOST POWER NOW, out of 412 open, macOS services included:
- Safari: 1.80 W, CPU 74%, GPU 11%, 535 wakeups/s, disk 4.5 MB/s, memory 1935 MB, processes 23
- Terminal: 0.76 W, CPU 45%, GPU 0%, 322 wakeups/s, disk 2.7 MB/s, memory 1170 MB, processes 14
…
APPS THAT USED THE MOST ENERGY IN THIS PERIOD, with the Wh of each part:
- Safari: 13.639 Wh = 18.31% of a full charge (CPU 9.355, GPU 4.284)
- Terminal: 5.779 Wh = 7.76% of a full charge (CPU 5.639, GPU 0.140)
…
```

</details>

It also works when µBattery isn't running: it takes its own reading in under a second, but the app history stops where
you last quit.

## How it measures

macOS already counts the energy of every app. µBattery reads those counters instead of guessing from CPU percentages.

| What | Where it comes from |
|---|---|
| CPU, GPU and Neural Engine energy of each app | The kernel's counters, which put every app together with its helpers |
| Power of the whole Mac | Its power sensor (`PSTR`, in the SMC). On a Mac without a battery where it reads 0, what its power supply delivers (`PD0R`) |
| Power of the display | Its backlight sensor (`PBLR`, in the SMC). Where it is missing or reads 0, the display is counted with the other hardware |
| Other hardware | What is left: memory, storage, Wi-Fi, ports, conversion losses |
| Charge, health, cycles, temperature | The battery controller (`AppleSmartBattery` and `AppleSmartBatteryPack`), which updates once a minute. macOS keeps its own figure for the health, so System Settings can differ by a few points |
| What keeps the Mac awake | The requests that apps make to macOS, the same as `pmset -g assertions` |
| How the battery was used while µBattery wasn't running | The power logs of macOS, the same as `pmset -g log`, and its battery diary |

When a macOS service uses the CPU for an app, the kernel keeps track of who asked, and µBattery counts that energy as
the app's. The call is `coalition_info_resource_usage`. It does not go through the energy counters of IOReport: on
macOS 27 they [no longer update](https://github.com/vladkens/macmon#power-sources-and-macos-27) for programs without a
private permission from Apple.

**How close is it?** The battery controller keeps its own total of what the Mac uses (`AccumulatedSystemLoad`). Over
2 h 45 min of ordinary use, on battery and while charging, it counted 33.4 Wh and µBattery 33.7 Wh: 1% apart. For a
single app there is no second meter to check against: its number is what the macOS kernel counted.

<details>
<summary><b>Why not use <code>powermetrics</code>?</b></summary>

<br>

It does show watts, but only for the chip. It needs `sudo`, runs in the terminal and keeps no history, and its figure
for each process is an energy impact too.

</details>

### How much battery µBattery uses

This is what macOS counts for µBattery itself. You can check it on your own Mac: µBattery is in its own table.

| | Power | CPU | Memory |
|---|--:|--:|--:|
| In the menu bar, window closed | 0.1 to 0.4 mW | 0.1% | 20 to 30 MB |
| Window in view | 2.4 mW | 0.9% | 110 MB |

<sub>MacBook Pro with M6, macOS 27.0, on battery, December 2026. CPU is a share of one core. It measures every 2 seconds
with the window in view, every 10 without.</sub>

## Privacy

- **µBattery never goes online.** No account, no telemetry, no update check. [SECURITY.md](SECURITY.md) says how to
  check.
- **The history is in one folder,** `~/Library/Application Support/uBattery`. The energy of each app is kept for 8 days,
  one more than the window shows, and the battery level for 31. The names and paths of the apps and scripts it has seen
  stay until you delete the folder.
- **Your AI sees it only if you connect it,** or let it run commands on your Mac. The answers contain the names and
  paths of your apps and scripts, what they used and how you charge the battery. They go to that AI, under its own
  terms, like anything else you show it.

[PRIVACY.md](PRIVACY.md) has the details.

## Limits

- Apple does not document some of these counters, so a macOS update can change them. In a virtual machine they don't
  exist, and apps stay at zero.
- What the Mac uses while it sleeps is not counted.
- The app history starts when you first open µBattery and has gaps for the times it wasn't running. To avoid them, turn
  on **Open at Login**.
- For a single process, macOS reports only CPU energy, and only if the process is yours. The others are counted in the
  total of their app or service.
- It speaks English and Italian, and follows the language of your Mac. [Adding another](CONTRIBUTING.md#add-a-language)
  takes one file.

## Written with AI

Claude Code wrote the code, the tests and this page. [One person](https://github.com/Veeenz) decides what µBattery does,
uses it on their own Mac and publishes each release, but has not read a line of the code. So don't take it on trust. You
can check:

- **The tests.** More than 40 run on every change to the code, and one clicks through the real window. GitHub's Macs
  have no battery and no energy counters, so the readings themselves are only tried on a real Mac.
- **The numbers.** This page says [how they were measured](#how-it-measures), so you can repeat it.
- **The downloads.** GitHub builds them from this code. [Install](#install) shows how to verify that, under "Why isn't
  it notarized".
- **The rules.** What the AI has to follow is in [AGENTS.md](AGENTS.md).

## Contributing

Bug reports, readings from other Macs and translations are the most useful things you can send.
[CONTRIBUTING.md](CONTRIBUTING.md) has the few commands you need.

## Thanks

To [Zed](https://zed.dev) for GPUI and to [Longbridge](https://github.com/longbridge/gpui-kit) for GPUI Kit, which draw
the window, and to [Lucide](https://lucide.dev) for the icons in it. The shape of this page and of the rules for AI
tools comes from [rustyfiles](https://github.com/gelenmedya/rustyfiles).

## License

[MIT](LICENSE). The licenses of the libraries it uses are inside the app, in `Contents/Resources/Licenses.txt`.
