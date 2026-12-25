//! The icon in the menu bar: how much power the Mac uses and, in its menu, what uses it.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{App, AsyncApp};
use objc2::{
    AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, available, define_class,
    msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSCellImagePosition, NSFont, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSMenuItemBadge,
    NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSWorkspace,
    NSWorkspaceScreensDidWakeNotification,
};
use objc2_foundation::{NSNotification, NSSize, NSString};
use rust_i18n::t;

use crate::{
    alerts,
    dashboard::held_for,
    describe::title,
    engine::{self, Report},
    format, login, show_window,
};

/// How many apps to list in the menu.
const TOP_APPS: usize = 5;
/// Below these watts an app does not deserve a line.
pub const NEGLIGIBLE_WATTS: f64 = 0.005;

pub struct MenuBar(Retained<Menu>);

impl MenuBar {
    pub fn new(cx: &App) -> Self {
        let mtm = MainThreadMarker::new().unwrap();
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let ivars = Ivars {
            cx: cx.to_async(),
            item: item.clone(),
            report: RefCell::new(None),
        };
        let this = Menu::alloc(mtm).set_ivars(ivars);
        let target: Retained<Menu> = unsafe { msg_send![super(this), init] };
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        unsafe {
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .addObserver_selector_name_object(
                    &target,
                    sel!(screensDidWake:),
                    Some(NSWorkspaceScreensDidWakeNotification),
                    None,
                );
        }

        item.setMenu(Some(&menu));
        if let Some(button) = item.button(mtm) {
            let size = NSFont::menuBarFontOfSize(0.).pointSize();
            // All digits are equally wide: the icon does not move at every reading.
            let font = NSFont::monospacedDigitSystemFontOfSize_weight(size, 0.);
            button.setFont(Some(&font));
            button.setImage(symbol("powermeter").as_deref());
            button.setImagePosition(NSCellImagePosition::ImageLeading);
            let help = t!("Power used by the Mac, measured by µBattery");
            button.setToolTip(Some(&NSString::from_str(&help)));
        }
        Self(target)
    }

    /// Shows a new reading, from the report of the last five minutes.
    pub fn show(&self, report: &Rc<Report>, asleep: bool) {
        *self.0.ivars().report.borrow_mut() = Some(report.clone());
        // Without a window, redrawing this number is most of what µBattery uses:
        // while the display sleeps, it waits.
        if !asleep {
            self.0.show_watts();
        }
    }
}

struct Ivars {
    cx: AsyncApp,
    item: Retained<NSStatusItem>,
    report: RefCell<Option<Rc<Report>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Menu;

    unsafe impl NSObjectProtocol for Menu {}

    unsafe impl NSMenuDelegate for Menu {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            self.fill(menu);
        }
    }

    impl Menu {
        #[unsafe(method(screensDidWake:))]
        fn screens_did_wake(&self, _: &NSNotification) {
            self.show_watts();
        }

        #[unsafe(method(showWindow:))]
        fn show_window(&self, _: &NSMenuItem) {
            self.ivars().cx.update(|cx| show_window(None, cx));
        }

        #[unsafe(method(showApp:))]
        fn show_app(&self, item: &NSMenuItem) {
            let app = item.tag() as u32;
            self.ivars().cx.update(|cx| show_window(Some(app), cx));
        }

        #[unsafe(method(toggleLogin:))]
        fn toggle_login(&self, _: &NSMenuItem) {
            login::toggle();
        }

        #[unsafe(method(toggleAlerts:))]
        fn toggle_alerts(&self, _: &NSMenuItem) {
            self.ivars().cx.update(alerts::toggle);
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _: &NSMenuItem) {
            self.ivars().cx.update(|cx| cx.quit());
        }
    }
);

impl Menu {
    /// Writes the watts of the last reading next to the icon.
    fn show_watts(&self) {
        let Ivars { item, report, .. } = self.ivars();
        let Some(report) = report.borrow().clone() else {
            return;
        };
        let title = format!(" {} W", format::number(report.now.system, 1));
        let title = NSString::from_str(&title);
        if let Some(button) = item.button(self.mtm())
            && button.title() != title
        {
            button.setTitle(&title);
        }
    }

    /// Rewrites the menu just before it opens.
    fn fill(&self, menu: &NSMenu) {
        let mtm = self.mtm();
        menu.removeAllItems();
        let separate = || menu.addItem(&NSMenuItem::separatorItem(mtm));
        let head = |title: &str| {
            let title = NSString::from_str(title);
            menu.addItem(&NSMenuItem::sectionHeaderWithTitle(&title, mtm));
        };
        let report = self.ivars().report.borrow().clone();
        if let Some(report) = &report {
            for line in summary(report) {
                menu.addItem(&self.item(&line, sel!(showWindow:)));
            }
            separate();
            head(&t!("Using the Most Energy"));
            for (app, watts) in top_apps(report) {
                menu.addItem(&self.app_item(app, &title(app), &format::watts(watts)));
            }
            if !report.awake.is_empty() {
                separate();
                head(&t!("Keeping the Mac Awake"));
            }
            for keeper in &report.awake {
                let since = held_for(keeper, report);
                menu.addItem(&self.app_item(&keeper.app, &keeper.to_string(), &since));
            }
            separate();
        }
        menu.addItem(&self.item(&t!("Open µBattery"), sel!(showWindow:)));
        let choice = |title: &str, action, on: bool| {
            let item = self.item(title, action);
            item.setState(on.into());
            menu.addItem(&item);
        };
        choice(&t!("Open at Login"), sel!(toggleLogin:), login::is_on());
        // Without a battery there is nothing to be alerted about.
        if report
            .as_ref()
            .is_none_or(|report| report.battery.is_some())
        {
            choice(&t!("Usage Alerts"), sel!(toggleAlerts:), alerts::are_on());
        }
        separate();
        menu.addItem(&self.item(&t!("Quit µBattery"), sel!(quit:)));
    }

    fn item(&self, title: &str, action: Sel) -> Retained<NSMenuItem> {
        let item = NSMenuItem::new(self.mtm());
        item.setTitle(&NSString::from_str(title));
        unsafe {
            item.setTarget(Some(self));
            item.setAction(Some(action));
        }
        item
    }

    /// A line that opens the details of an app.
    fn app_item(&self, app: &engine::App, title: &str, value: &str) -> Retained<NSMenuItem> {
        let item = self.item(title, sel!(showApp:));
        item.setTag(app.id as isize);
        let value = NSString::from_str(value);
        let badge = NSMenuItemBadge::initWithString(NSMenuItemBadge::alloc(), &value);
        item.setBadge(Some(&badge));
        let icon = if app.is_bundle() {
            let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&app.key));
            icon.setSize(NSSize::new(16., 16.));
            Some(icon)
        } else if app.is_service() {
            symbol("gearshape")
        } else {
            symbol("apple.terminal")
        };
        item.setImage(icon.as_deref());
        // Since macOS 27 the icons in menus only show if asked to.
        if available!(macos = 27.0) {
            const VISIBLE: isize = 1;
            let () = unsafe { msg_send![&item, setPreferredImageVisibility: VISIBLE] };
        }
        item
    }
}

fn symbol(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
}

/// The lines at the top of the menu: the battery and the power used.
pub fn summary(report: &Report) -> Vec<String> {
    let battery = report.battery.map(|battery| {
        let charge = format::number(battery.percent, 0);
        match (battery.charging, battery.plugged) {
            (true, _) => match battery.minutes_to_full {
                Some(minutes) => {
                    let time = format::duration(minutes * 60.);
                    t!(
                        "Battery %{charge}%, full in %{time}",
                        charge = charge,
                        time = time
                    )
                }
                None => t!("Battery %{charge}%, charging", charge = charge),
            },
            (_, true) => t!("Battery %{charge}%, plugged in", charge = charge),
            _ => match (report.left_secs(), battery.minutes_to_empty) {
                (Some(secs), _) => t!(
                    "Battery %{charge}%, %{time} left",
                    charge = charge,
                    time = format::duration(secs)
                ),
                (None, Some(minutes)) => t!(
                    "Battery %{charge}%, %{time} left according to macOS",
                    charge = charge,
                    time = format::duration(minutes * 60.)
                ),
                (None, None) => t!("Battery %{charge}%, in use", charge = charge),
            },
        }
    });
    let power = match report.recent_watts.map(format::watts) {
        Some(watts) => t!("%{watts} on average in the last 5 minutes", watts = watts),
        None => {
            let watts = format::watts(report.now.system);
            format!("{}: {watts}", t!("Power use now")).into()
        }
    };
    let lines = battery.into_iter().chain([power]);
    lines.map(|line| line.into_owned()).collect()
}

/// The apps that used the most in the period, with their average watts.
pub fn top_apps(report: &Report) -> Vec<(&engine::App, f64)> {
    let secs = report.total().secs;
    let mut apps: Vec<(&engine::App, f64)> = report
        .rows
        .iter()
        .map(|row| (&*row.app, row.energy.total() / secs))
        .filter(|(_, watts)| *watts >= NEGLIGIBLE_WATTS)
        .collect();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1));
    apps.truncate(TOP_APPS);
    apps
}
