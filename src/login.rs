//! Opens µBattery at login.

use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_foundation::NSError;

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

/// Two of the states of `SMAppService`.
const ENABLED: isize = 1;
const REQUIRES_APPROVAL: isize = 2;

fn services() -> &'static AnyClass {
    class!(SMAppService)
}

/// µBattery itself, as seen by the part of macOS that opens apps at login.
fn this_app() -> Retained<AnyObject> {
    unsafe { msg_send![services(), mainAppService] }
}

fn status() -> isize {
    unsafe { msg_send![&this_app(), status] }
}

pub fn is_on() -> bool {
    status() == ENABLED
}

pub fn toggle() {
    let app = this_app();
    let done: Result<(), Retained<NSError>> = unsafe {
        if is_on() {
            msg_send![&app, unregisterAndReturnError: _]
        } else {
            msg_send![&app, registerAndReturnError: _]
        }
    };
    // Once turned off in System Settings, it can only be turned on again from there.
    if done.is_err() || status() == REQUIRES_APPROVAL {
        unsafe { msg_send![services(), openSystemSettingsLoginItems] }
    }
}

/// Whether the login opened the app and not a person. Only valid while it is starting.
pub fn opened_this_app() -> bool {
    let code = |code: &[u8; 4]| u32::from_be_bytes(*code);
    unsafe {
        let events: Retained<AnyObject> =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let event: Option<Retained<AnyObject>> = msg_send![&events, currentAppleEvent];
        let Some(event) = event else { return false };
        let kind: u32 = msg_send![&event, eventID];
        let reason: Option<Retained<AnyObject>> =
            msg_send![&event, paramDescriptorForKeyword: code(b"prdt")];
        let reason: Option<u32> = reason.map(|reason| msg_send![&reason, enumCodeValue]);
        kind == code(b"oapp") && reason == Some(code(b"lgit"))
    }
}
