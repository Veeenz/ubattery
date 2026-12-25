//! What the services of macOS do: in the table they only have a code name.

use std::borrow::Cow;

use rust_i18n::t;

use crate::engine::App;

/// As a search compares it: in lowercase, and with a u for the µ of µBattery, which nobody types.
pub fn plain(text: &str) -> String {
    text.to_lowercase().replace('µ', "u")
}

/// Whether the name or the description contains `search`, which must come from `plain`.
pub fn matches(app: &App, search: &str) -> bool {
    let texts = [Some(app.name.as_str().into()), describe(app)];
    let mut texts = texts.into_iter().flatten();
    search.is_empty() || texts.any(|text| plain(&text).contains(search))
}

/// "WindowServer (windows and display)"
pub fn title(app: &App) -> String {
    match describe(app) {
        Some(what) => format!("{} ({what})", app.name),
        None => app.name.clone(),
    }
}

pub fn describe(app: &App) -> Option<Cow<'static, str>> {
    if !app.is_service() {
        return None;
    }
    Some(match app.name.as_str() {
        "kernel_task" => t!("macOS kernel and drivers"),
        "WindowServer" => t!("windows and display"),
        "mds" | "mds_stores" | "corespotlightd" | "spotlightknowledged" => t!("Spotlight index"),
        "mdworker" | "mdworker_shared" | "mdbulkimport" => t!("reads files for Spotlight"),
        "trustd" => t!("checks certificates"),
        "syspolicyd" => t!("checks that apps are safe"),
        "amfid" => t!("checks app signatures"),
        "endpointsecurityd" => t!("security events"),
        "XprotectService" | "XProtectBehaviorService" => t!("macOS malware protection"),
        "tccd" => t!("privacy permissions"),
        "securityd" | "secd" => t!("keychain"),
        "coreaudiod" => t!("audio"),
        "bluetoothd" => t!("Bluetooth"),
        "airportd" => t!("Wi-Fi"),
        "wifip2pd" | "rapportd" | "nearbyd" => t!("nearby devices"),
        "sharingd" => t!("AirDrop and Handoff"),
        "searchpartyd" => t!("Find My network"),
        "mDNSResponder" => t!("DNS"),
        "configd" => t!("network configuration"),
        "symptomsd" => t!("network diagnostics"),
        "apsd" => t!("push notifications"),
        "nsurlsessiond" => t!("background downloads"),
        "cloudd" => t!("iCloud"),
        "bird" => t!("iCloud documents"),
        "backupd" => t!("Time Machine"),
        "softwareupdated" => t!("macOS updates"),
        "dasd" => t!("schedules background work"),
        "runningboardd" => t!("manages the processes of apps"),
        "powerd" => t!("power management"),
        "thermalmonitord" => t!("watches the temperature"),
        "fseventsd" => t!("tracks file changes"),
        "diskarbitrationd" => t!("connected disks"),
        "diskimagesiod" => t!("open disk images"),
        "launchd_sim" => t!("Xcode Simulator devices"),
        "logd" => t!("system log"),
        "sysmond" => t!("data for Activity Monitor"),
        "opendirectoryd" => t!("users and groups"),
        "cfprefsd" => t!("app preferences"),
        "distnoted" | "notifyd" => t!("messages between processes"),
        "hidd" => t!("keyboard, mouse and trackpad"),
        "locationd" => t!("location"),
        "assistantd" => t!("Siri"),
        "siriactionsd" => t!("Shortcuts"),
        "duetexpertd" => t!("Siri suggestions"),
        "suggestd" => t!("finds contacts and events in your content"),
        "photolibraryd" => t!("Photos library"),
        "photoanalysisd" | "mediaanalysisd" => t!("analyzes photos and videos"),
        "intelligenceplatformd" => t!("analyzes what is on the Mac"),
        "modelmanagerd" | "modelcatalogd" | "generativeexperiencesd" => t!("AI models"),
        "aned" | "ANECompilerService" => t!("Neural Engine"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_ubattery_without_its_first_letter() {
        let app = App {
            id: 1,
            key: "/Applications/µBattery.app".into(),
            name: "µBattery".into(),
        };
        for typed in ["ubattery", "UBatt", "µBattery"] {
            assert!(matches(&app, &plain(typed)), "{typed}");
        }
        assert!(!matches(&app, &plain("mbattery")));
    }
}
