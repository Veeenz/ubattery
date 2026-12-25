use std::{env, os::unix::process::parent_id, process::ExitCode};

fn main() -> ExitCode {
    ubattery::speak_like_the_mac();
    // `args()` would crash on a word that is not UTF-8.
    let words = env::args_os().skip(1);
    let words: Vec<String> = words
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    if words.first().is_some_and(|word| word == "mcp") {
        ubattery::mcp::run(&ubattery::history());
    } else if words.is_empty() && parent_id() == 1 {
        // The Finder, the Dock and `open` start apps from launchd, which is process 1.
        ubattery::run();
    } else {
        return ubattery::cli::run(&ubattery::history(), &words);
    }
    ExitCode::SUCCESS
}
