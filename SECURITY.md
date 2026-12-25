# Security

Only the latest release gets fixes.

## Report a problem

[Report it privately](https://github.com/Veeenz/ubattery/security/advisories/new), not in an issue. Say what somebody
could do with it, the steps to see it, and the versions of µBattery and macOS.

You will find the answer in the same place. Once the fix is out the report becomes public, with your name if you want it
there.

## What µBattery can reach

- **The network: nothing.** It makes no connections and accepts none. While it is open, `lsof -a -i -c ubattery` in the
  terminal lists its connections: it prints nothing. `Cargo.lock` does name network libraries, such as `reqwest`,
  because GPUI Kit uses them in apps that run in a browser: `cargo tree -i reqwest` shows that µBattery is built without
  it, and every change to the code is checked for this. The app also links CloudKit, which comes with the Rust bindings
  for macOS, and never calls it.
- **Your Mac:** it runs as you and never asks for an administrator password. It is a normal app, not a sandboxed one,
  and it installs nothing else.
- **Other programs:** it reads their names, their paths and what they use. Launch options can hold passwords, so it
  drops them: it only keeps which script a program is running, or which package or script `npm` runs.
- **Its answers:** the app listens on a local socket, `mcp.sock`, next to its history in your Library, which macOS
  closes to the other users of the Mac. Programs that run as you can ask it questions, and a question changes nothing.
  The names in an answer were chosen by whoever wrote those programs: an AI has to read them as data, never as
  instructions.

[PRIVACY.md](PRIVACY.md) says what it keeps on disk.

## What to report

For example:

- a way to make µBattery change something on the Mac through the MCP server, the terminal, the socket, or the name of
  an app;
- a password that shows up in the window, in an answer or in the history;
- a way for another user of the same Mac to read the history;
- a release that does not come from the code in this repository.

What a program can already do by itself, because it runs as you or as an administrator, is not a vulnerability in
µBattery.
Neither is the warning at the first launch: the app is not notarized by Apple, and the [README](README.md#install) says
how to check where it comes from.
