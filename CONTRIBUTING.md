# Contributing

Bug reports, readings from other Macs and translations help as much as code.

## Tell us something

- **Something is broken:** [open an issue](https://github.com/Veeenz/ubattery/issues/new/choose).
- **A number looks wrong, or you have a Mac other than an M6 with macOS 27,** the only one µBattery has been tested on:
  [send its readings](https://github.com/Veeenz/ubattery/issues/new?template=mac_report.yml). It takes one command.
- **You have an idea:** open an issue before you write the code, so you don't put work into something that can't be
  merged.
- **You found a security problem:** do not open an issue, follow [SECURITY.md](SECURITY.md).

## Build it

You need a Mac with Apple silicon, [Rust](https://rustup.rs) 1.100 or later, and Xcode 26 or later for the icon.

```bash
git clone https://github.com/Veeenz/ubattery.git
cd ubattery
./bundle.sh
open dist/µBattery.app
```

Quit the µBattery you already have before you open this one: they use the same history, and only one can use it at a
time.

## Send a change

1. One change per pull request.
2. Run the checks that GitHub runs on the code:

   ```bash
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```

3. Try it in the real app. In the pull request, say how you tried it and what you did not try.

Code written with AI is welcome: µBattery is made that way. Have it read [AGENTS.md](AGENTS.md) first, and make sure you
can explain the change yourself. That page also has the map of the code, useful to people too.

## Add a language

English is in the code. Every other language is one file:

1. Copy `locales/it.yml` to `locales/<code>.yml`, with the code macOS uses: `fr`, `pt-BR`, `zh-Hans`.
2. Translate the right side of every line. Leave the left side alone, it is the English text. What looks like `%{name}`
   stays as it is: µBattery puts a name or a number there. The help of the command takes more lines: translate the block
   after `: |-`, and keep `7d` and `battery` in English, because the command does not know their translations.
3. Run `cargo test`: it lists the texts that are missing.
4. Build the app and look at it. If your Mac speaks another language, choose this one for µBattery in
   **System Settings › General › Language & Region › Applications**.

You do not need to know Rust. If you cannot build it, send the file anyway and say so.

## Release a version

For maintainers:

1. Change `version` in `Cargo.toml` and run `cargo check`, which updates `Cargo.lock`.
2. Write what is new under `## <version>` at the top of [CHANGELOG.md](CHANGELOG.md). It becomes the text of the
   release, where GitHub keeps every line break: write each point on one line.
3. Commit and push. When CI is green, push the tag: `git tag v0.2.0 && git push origin v0.2.0`.
4. GitHub builds the app and leaves a draft in [Releases](https://github.com/Veeenz/ubattery/releases). Download the DMG
   from there, try it, then publish the draft.

Never add an app built on your own Mac to a release: nobody could check where it comes from.

## License

What you send is released under the [MIT license](LICENSE), like the rest.
