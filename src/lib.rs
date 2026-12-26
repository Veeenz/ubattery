//! µBattery: how much battery every app uses.

pub mod alerts;
pub mod chart;
pub mod cli;
pub mod dashboard;
pub mod describe;
pub mod engine;
pub mod format;
pub mod login;
pub mod mcp;
pub mod menubar;
pub mod monitor;
pub mod past;
pub mod store;
pub mod style;
pub mod sys;
pub mod table;

use std::{env, fs, path::PathBuf, rc::Rc};

use gpui_kit::{
    ActivationPolicy, App, AppContext as _, Entity, Global, KeyBinding, Menu, MenuItem, OsAction,
    SystemMenuType, Task, TitlebarOptions, WindowBounds, WindowOptions, actions,
    assets::Assets,
    component::{
        TitleBar,
        input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo},
    },
    point, px, size,
};
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSLocale, NSString};
use rust_i18n::t;

use crate::{
    alerts::Alerts,
    dashboard::Dashboard,
    engine::{Query, Report},
    menubar::MenuBar,
    monitor::Monitor,
};

// A text that is missing from a translation stays in English, as it is in the source.
rust_i18n::i18n!("locales", fallback = "en");

actions!(
    ubattery,
    [Quit, Hide, HideOthers, ShowAll, Minimize, Zoom, CloseWindow]
);

struct Shared {
    monitor: Entity<Monitor>,
    /// The window that is opening: GPUI creates it a moment after it is asked for.
    opening: Task<()>,
}

impl Global for Shared {}

pub fn run() {
    let app = gpui_kit::application().with_assets(Assets);
    app.on_reopen(|cx| show_window(None, cx));
    app.run(|cx| {
        gpui_kit::init(cx);
        dashboard::bind_keys(cx);
        let history = history();
        // If this fails, the window shows the error when it cannot open the file.
        fs::create_dir_all(history.parent().unwrap()).ok();
        let monitor = Monitor::new(history);
        monitor.serve();
        let monitor = cx.new(|_| monitor);
        let (icon, mut alerts) = (MenuBar::new(cx), Alerts::default());
        cx.subscribe(&monitor, move |_, report: &Rc<Report>, cx| {
            let asleep = sys::display_is_asleep();
            icon.show(report, asleep);
            if alerts::are_on() {
                for alert in alerts.check(report, asleep) {
                    cx.show_system_notification(alert);
                }
            } else {
                alerts = Alerts::default();
            }
        })
        .detach();
        cx.on_system_notification_response(|response, cx| {
            show_window(alerts::app_of(&response.tag), cx);
        });
        cx.set_global(Shared {
            monitor,
            opening: Task::ready(()),
        });
        set_up_menus(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                stay_in_the_menu_bar(cx);
            }
        })
        .detach();
        cx.on_app_quit(|cx| {
            cx.global::<Shared>().monitor.read(cx).save();
            async {}
        })
        .detach();
        if login::opened_this_app() {
            stay_in_the_menu_bar(cx);
        } else {
            show_window(None, cx);
        }
    });
}

/// Speaks the first language of System Settings that has a translation.
pub fn speak_like_the_mac() {
    let wanted = NSLocale::preferredLanguages();
    rust_i18n::set_locale(&language(wanted.iter().map(|tag| tag.to_string())));
}

/// "it-CH" asks for `it`; a language that has no translation yet gets English.
fn language(mut wanted: impl Iterator<Item = String>) -> String {
    let translated = rust_i18n::available_locales!();
    let known = || translated.iter().map(|known| &**known).chain(["en"]);
    let speaks = |tag: &str, known: &str| {
        let rest = tag.strip_prefix(known);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    };
    wanted
        .find_map(|tag| known().find(|known| speaks(&tag, known)))
        .unwrap_or("en")
        .to_owned()
}

/// Where the history is. Only the app creates it: a question must not leave anything behind.
pub fn history() -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    home.join("Library/Application Support/uBattery/history.sqlite")
}

/// Without a window it keeps measuring, only less often, and the Dock has nothing to open.
fn stay_in_the_menu_bar(cx: &mut App) {
    cx.set_activation_policy(ActivationPolicy::Accessory);
    let monitor = cx.global::<Shared>().monitor.clone();
    monitor.update(cx, |monitor, cx| monitor.measure(false, cx));
}

/// Brings the window to the front, on the details of `app` if there is one.
fn show_window(app: Option<u32>, cx: &mut App) {
    cx.set_activation_policy(ActivationPolicy::Regular);
    cx.activate(true);
    let monitor = cx.global::<Shared>().monitor.clone();
    if app.is_some() {
        monitor.update(cx, |monitor, cx| {
            let period = monitor.query().period;
            monitor.ask(Query { period, app }, cx);
        });
    }
    if let Some(window) = cx.windows().first() {
        window
            .update(cx, |_, window, _| window.activate_window())
            .ok();
        return;
    }
    // A click on an alert can arrive together with a reopen: there is still only one window.
    if !cx.global::<Shared>().opening.is_ready() {
        return;
    }
    monitor.update(cx, |monitor, cx| monitor.measure(true, cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1240.), px(848.)), cx)),
        window_min_size: Some(size(px(dashboard::MIN_WIDTH), px(dashboard::MIN_HEIGHT))),
        titlebar: Some(TitlebarOptions {
            title: Some("µBattery".into()),
            traffic_light_position: Some(point(px(18.), px(19.))),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    };
    let window = gpui_kit::open_window(options, cx, |window, cx| {
        monitor.update(cx, |_, cx| {
            // Covered, minimized or on a display that sleeps, it is as good as closed.
            cx.observe_window_visibility(window, |monitor, visibility, _, cx| {
                monitor.measure(visibility.is_visible(), cx);
            })
            .detach();
        });
        cx.new(|cx| Dashboard::new(monitor, window, cx))
    });
    cx.global_mut::<Shared>().opening = cx.spawn(async move |_| {
        if let Err(error) = window.await {
            eprintln!("{error:#}");
        }
    });
}

fn set_up_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
    cx.set_menus([
        Menu::new("µBattery").items([
            MenuItem::os_submenu(t!("Services"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(t!("Hide µBattery"), Hide),
            MenuItem::action(t!("Hide Others"), HideOthers),
            MenuItem::action(t!("Show All"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(t!("Quit µBattery"), Quit),
        ]),
        Menu::new(t!("Edit")).items([
            MenuItem::os_action(t!("Undo"), Undo, OsAction::Undo),
            MenuItem::os_action(t!("Redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(t!("Cut"), Cut, OsAction::Cut),
            MenuItem::os_action(t!("Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(t!("Paste"), Paste, OsAction::Paste),
            MenuItem::os_action(t!("Select All"), SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(t!("Find an App"), Search),
        ]),
        Menu::new(t!("Window")).items([
            MenuItem::action(t!("Minimize"), Minimize),
            MenuItem::action(t!("Zoom"), Zoom),
            MenuItem::action(t!("Close"), CloseWindow),
        ]),
    ]);
    // macOS then adds its own commands to tile windows. GPUI does this by itself only for a menu
    // called "Window".
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let title = NSString::from_str(&t!("Window"));
    let menu = app
        .mainMenu()
        .and_then(|bar| bar.itemWithTitle(&title)?.submenu());
    app.setWindowsMenu(menu.as_deref());
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn speaks_the_first_language_it_knows() {
        let language = |wanted: &[&str]| language(wanted.iter().map(|tag| tag.to_string()));
        assert_eq!(language(&["it-IT", "en-IT"]), "it");
        assert_eq!(language(&["xx-IT", "en-IT", "it-IT"]), "en");
        assert_eq!(language(&["it"]), "it");
        assert_eq!(language(&["ita", "xx"]), "en");
        assert_eq!(language(&[]), "en");
    }

    /// The literals inside `t!("…")`, with their escapes solved.
    fn texts(source: &str) -> BTreeSet<String> {
        let calls = source.match_indices("t!(").filter(|(ix, _)| {
            // Not the end of `format!(` or `assert!(`.
            !source[..*ix].ends_with(|c: char| c.is_alphanumeric() || c == '_')
        });
        calls
            .filter_map(|(ix, call)| {
                let literal = source[ix + call.len()..].trim_start().strip_prefix('"')?;
                let (mut text, mut chars) = (String::new(), literal.chars().peekable());
                loop {
                    match chars.next()? {
                        '"' => return Some(text),
                        '\\' => match chars.next()? {
                            '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                            'n' => text.push('\n'),
                            other => text.push(other),
                        },
                        other => text.push(other),
                    }
                }
            })
            .collect()
    }

    /// The names inside `%{…}`.
    fn blanks(text: &str) -> BTreeSet<&str> {
        let names = text.split("%{").skip(1);
        names
            .filter_map(|rest| Some(rest.split_once('}')?.0))
            .collect()
    }

    #[test]
    fn every_text_has_its_translation() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let used: BTreeSet<String> = fs::read_dir(folder)
            .unwrap()
            .flat_map(|file| {
                let source = fs::read_to_string(file.unwrap().path()).unwrap();
                // The tests at the end of a file may quote any text.
                texts(source.split("#[cfg(test)]").next().unwrap())
            })
            .collect();
        for language in rust_i18n::available_locales!() {
            let mut messages = _rust_i18n_backend().messages_for_locale(&language).unwrap();
            messages.retain(|(text, _)| text != "_version");
            let known: BTreeSet<_> = messages.iter().map(|(text, _)| text.to_string()).collect();
            let missing: Vec<_> = used.difference(&known).collect();
            assert!(
                missing.is_empty(),
                "not in locales/{language}.yml: {missing:#?}"
            );
            let stale: Vec<_> = known.difference(&used).collect();
            assert!(
                stale.is_empty(),
                "only in locales/{language}.yml: {stale:#?}"
            );
            for (text, translation) in &messages {
                assert_eq!(blanks(text), blanks(translation), "{language}: {text}");
            }
        }
    }
}
