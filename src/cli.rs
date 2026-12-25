//! `ubattery` in the terminal: the answers of the MCP server, for people who have not connected it.

use std::{
    borrow::Cow,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

use rust_i18n::t;
use serde_json::{Value, json};

use crate::mcp::{PERIODS, ask};

fn usage() -> Cow<'static, str> {
    t!("\
How much battery every app on this Mac uses.
It only answers: it cannot quit an app or change a setting.

  ubattery [period] [app]

period   5min, 1h, 24h (the default), 7d or battery (since the power adapter was unplugged)
app      its name, or just part of it: shows its processes and its power use over time

  ubattery             battery, power use now, what keeps the Mac awake, apps of the last 24 hours
  ubattery 1h          the same for the last hour
  ubattery 7d safari   only Safari, over the last 7 days
  ubattery mcp         the MCP server for AIs, on stdin and stdout")
}

pub fn run(history: &Path, words: &[String]) -> ExitCode {
    let option = words.iter().find(|word| word.starts_with('-'));
    let answer = match option.map(String::as_str) {
        None => ask(history, &question(words)),
        Some("-h" | "--help") => Ok(usage().into()),
        Some(other) => {
            let problem = t!("unknown option %{name}", name = other);
            Err(format!("{problem}\n\n{}", usage()))
        }
    };
    match answer {
        Ok(text) => {
            // With `| head` the reader leaves before the end: that is not an error.
            writeln!(io::stdout(), "{text}").ok();
            ExitCode::SUCCESS
        }
        Err(error) => {
            // `eprintln!` would crash if nobody is reading.
            writeln!(io::stderr(), "{error}").ok();
            ExitCode::FAILURE
        }
    }
}

/// The words in any order: the one that is a period, and all the others as the name of the app.
fn question(words: &[String]) -> Value {
    let words = words.iter().map(String::as_str);
    let (period, app): (Vec<&str>, Vec<&str>) =
        words.partition(|word| PERIODS.iter().any(|(name, _)| name == word));
    let joined = |words: Vec<&str>| (!words.is_empty()).then(|| words.join(" "));
    json!({"period": joined(period), "app": joined(app)})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_a_question() {
        let question = |line: &str| {
            let words: Vec<String> = line.split_whitespace().map(String::from).collect();
            question(&words)
        };
        assert_eq!(question(""), json!({"period": null, "app": null}));
        assert_eq!(question("1h"), json!({"period": "1h", "app": null}));
        assert_eq!(
            question("google chrome 7d"),
            json!({"period": "7d", "app": "google chrome"})
        );
    }
}
