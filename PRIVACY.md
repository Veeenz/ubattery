# Privacy

What µBattery measures stays on your Mac, unless you show it to an AI. It never goes online: there is no account, no
telemetry, no crash report and no update check.

## What it reads

- Which apps and processes are running, and how much energy, CPU, memory and disk they use.
- For programs like `node` or `python`, which script they are running, and for `npm`, which package or script. It keeps
  nothing else of how a program was launched, because there can be passwords in there.
- The battery and the power sensors.
- Which apps keep the Mac awake.
- The power logs and the battery diary of macOS, for how the battery was used while µBattery was not running.

It does not read your documents, your screen or what you type.

## What it keeps

Everything is in one folder, `~/Library/Application Support/uBattery`:

| What | For how long |
|---|---|
| The energy of each app and of the whole Mac, minute by minute | 8 days |
| The level of the battery, and whether it was charging | 31 days |
| The names and paths of the apps and scripts it has seen | Until you delete the folder |

Old data is deleted while µBattery is running. If you stop using it, what is there stays until you delete the folder. If
you start again, the old data is deleted a little at a time, from the second day you use it.

The history is a normal SQLite file, `history.sqlite`: quit µBattery and you can open it. Close it before you open
µBattery again: while another program has it open nothing is saved, and the window says so.

macOS keeps your two choices, Open at Login and Usage Alerts, where it keeps those of every other app.

## What an AI gets

Nothing, until you connect one yourself or let one run commands on your Mac. From then on it can ask µBattery for what
you see in the window: power and energy, the names and paths of apps and scripts, what keeps the Mac awake, the battery
and how you charge it.

The answers go to that AI and, if it does not run on your Mac, to the company behind it, under its own terms. An AI can
only ask: nothing it sends to µBattery changes your Mac or its history.

## Remove everything

1. In the menu of the icon turn off **Open at Login**, then quit µBattery.
2. Delete the app and the folder `~/Library/Application Support/uBattery`.
3. If you had made the link for the terminal, run `rm /opt/homebrew/bin/ubattery`.
4. If you had connected an AI, take `ubattery` out of its MCP servers.
5. To forget the choice about the alerts too, run `defaults delete app.ubattery`.

To delete only the history, quit µBattery, delete the folder and open µBattery again. The apps start from zero. The
level of the battery in the last days comes back, because it is in the logs of macOS.
