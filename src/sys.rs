//! Energy counters, power sensor and battery, read from macOS.
//! None of these calls needs root.

use std::{
    borrow::Cow,
    collections::HashMap,
    ffi::{CStr, c_char, c_int, c_void},
    ptr,
    sync::OnceLock,
};

use jiff::civil::Date;
use objc2::{
    AnyThread,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
use objc2_foundation::{
    NSArray, NSDate, NSDictionary, NSFileManager, NSNumber, NSPoint, NSRect, NSSize, NSString,
};

unsafe extern "C" {
    static mach_task_self_: u32;
    fn mach_timebase_info(info: *mut [u32; 2]) -> c_int;
    fn proc_listallpids(buf: *mut c_int, bytes: c_int) -> c_int;
    fn proc_pidinfo(pid: c_int, flavor: c_int, arg: u64, buf: *mut c_void, bytes: c_int) -> c_int;
    fn proc_pidpath(pid: c_int, buf: *mut c_void, bytes: u32) -> c_int;
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buf: *mut c_void) -> c_int;
    fn sysctl(
        name: *mut c_int,
        len: u32,
        old: *mut c_void,
        old_len: *mut usize,
        new: *mut c_void,
        new_len: usize,
    ) -> c_int;
    // Undocumented: macOS itself gets the energy use of apps from them.
    fn proc_listcoalitions(flavor: c_int, kind: c_int, buf: *mut c_void, bytes: c_int) -> c_int;
    fn coalition_info_resource_usage(id: u64, buf: *mut u64, bytes: usize) -> c_int;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(class: *const c_char) -> *mut c_void;
    fn IOServiceNameMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, task: u32, kind: u32, connection: *mut u32) -> c_int;
    fn IOServiceClose(connection: u32) -> c_int;
    fn IOObjectRelease(object: u32) -> c_int;
    fn IOConnectCallStructMethod(
        connection: u32,
        selector: u32,
        input: *const c_void,
        input_len: usize,
        output: *mut c_void,
        output_len: *mut usize,
    ) -> c_int;
    fn IORegistryEntryCreateCFProperties(
        entry: u32,
        properties: *mut *mut NSDictionary,
        allocator: *const c_void,
        options: u32,
    ) -> c_int;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const NSString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut AnyObject;
    fn IOPMCopyAssertionsByProcess(by_process: *mut *mut NSDictionary) -> c_int;
    // Undocumented: what macOS is doing now, and whether that is a dark wake.
    fn IOPMConnectionGetSystemCapabilities() -> u32;
    fn IOPMIsADarkWake(capabilities: u32) -> bool;
    fn IOPSCopyPowerSourcesInfo() -> *mut AnyObject;
    fn IOPSCopyPowerSourcesList(info: *const AnyObject) -> *mut NSArray<AnyObject>;
    fn IOPSGetPowerSourceDescription(
        info: *const AnyObject,
        source: *const AnyObject,
    ) -> *mut NSDictionary;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayIsAsleep(display: u32) -> u32;
}

const NANO: f64 = 1e9;

fn ticks_to_secs(ticks: f64) -> f64 {
    static SCALE: OnceLock<f64> = OnceLock::new();
    ticks
        * SCALE.get_or_init(|| {
            let mut info = [1, 1];
            unsafe { mach_timebase_info(&mut info) };
            f64::from(info[0]) / f64::from(info[1]) / NANO
        })
}

/// Energy in joules, split by the component that spent it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Energy {
    pub cpu: f64,
    pub gpu: f64,
    pub ane: f64,
}

impl Energy {
    pub fn total(&self) -> f64 {
        self.cpu + self.gpu + self.ane
    }

    pub fn scale(self, k: f64) -> Self {
        Self {
            cpu: self.cpu * k,
            gpu: self.gpu * k,
            ane: self.ane * k,
        }
    }
}

impl std::ops::AddAssign for Energy {
    fn add_assign(&mut self, other: Self) {
        self.cpu += other.cpu;
        self.gpu += other.gpu;
        self.ane += other.ane;
    }
}

/// Counters of an app. They grow from when it was opened, except `memory`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub energy: Energy,
    pub cpu_secs: f64,
    pub gpu_secs: f64,
    pub wakeups: f64,
    pub disk_bytes: f64,
    /// Seconds, with the Mac awake, in which the app had at least one process.
    pub open_secs: f64,
    pub memory: f64,
}

impl Usage {
    /// How much every counter grew since `before`. `memory` stays the current value.
    pub fn since(&self, before: &Self) -> Self {
        Self {
            energy: Energy {
                cpu: self.energy.cpu - before.energy.cpu,
                gpu: self.energy.gpu - before.energy.gpu,
                ane: self.energy.ane - before.energy.ane,
            },
            cpu_secs: self.cpu_secs - before.cpu_secs,
            gpu_secs: self.gpu_secs - before.gpu_secs,
            wakeups: self.wakeups - before.wakeups,
            disk_bytes: self.disk_bytes - before.disk_bytes,
            open_secs: self.open_secs - before.open_secs,
            memory: self.memory,
        }
    }

    /// From amounts measured in `secs` seconds to amounts per second. The memory stays as it is.
    pub fn per_second(self, secs: f64) -> Self {
        Self {
            energy: self.energy.scale(1. / secs),
            cpu_secs: self.cpu_secs / secs,
            gpu_secs: self.gpu_secs / secs,
            wakeups: self.wakeups / secs,
            disk_bytes: self.disk_bytes / secs,
            open_secs: self.open_secs / secs,
            memory: self.memory,
        }
    }
}

impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, other: Self) {
        self.energy += other.energy;
        self.cpu_secs += other.cpu_secs;
        self.gpu_secs += other.gpu_secs;
        self.wakeups += other.wakeups;
        self.disk_bytes += other.disk_bytes;
        self.open_secs = self.open_secs.max(other.open_secs);
        self.memory += other.memory;
    }
}

/// All the processes, from the newest to the oldest.
pub fn pids() -> Vec<i32> {
    let room = unsafe { proc_listallpids(ptr::null_mut(), 0) }.max(0) as usize + 256;
    let mut pids = vec![0; room];
    let found = unsafe { proc_listallpids(pids.as_mut_ptr(), (room * 4) as c_int) };
    pids.truncate(found.max(0) as usize);
    pids
}

/// The "coalition" of a process: macOS creates one per app and puts in it
/// helpers, XPC services and child processes too.
pub fn coalition_of(pid: i32) -> Option<u64> {
    const PROC_PIDCOALITIONINFO: c_int = 20;
    let mut info = [0u64; 5];
    let bytes = size_of_val(&info) as c_int;
    let read = unsafe {
        proc_pidinfo(
            pid,
            PROC_PIDCOALITIONINFO,
            0,
            info.as_mut_ptr().cast(),
            bytes,
        )
    };
    (read > 0).then_some(info[0])
}

/// All the coalitions with their number of processes: zero for closed apps, which stay for long.
pub fn coalitions() -> HashMap<u64, u32> {
    const LISTCOALITIONS_SINGLE_TYPE: c_int = 2;
    const COALITION_TYPE_RESOURCE: c_int = 0;
    // `struct procinfo_coalinfo`: the id, then type and number of processes in 32 bits each.
    const ENTRY: usize = size_of::<[u64; 2]>();
    let list = |buf, bytes| unsafe {
        let (flavor, kind) = (LISTCOALITIONS_SINGLE_TYPE, COALITION_TYPE_RESOURCE);
        proc_listcoalitions(flavor, kind, buf, bytes).max(0) as usize
    };
    let mut raw = vec![[0u64; 2]; list(ptr::null_mut(), 0) / ENTRY + 64];
    let found = list(raw.as_mut_ptr().cast(), (raw.len() * ENTRY) as c_int) / ENTRY;
    raw.truncate(found);
    let entries = raw.into_iter();
    entries
        .map(|[id, rest]| (id, (rest >> 32) as u32))
        .collect()
}

pub fn coalition_usage(id: u64) -> Option<Usage> {
    let mut raw = [0u64; 64];
    if unsafe { coalition_info_resource_usage(id, raw.as_mut_ptr(), size_of_val(&raw)) } != 0 {
        return None;
    }
    Some(parse_coalition(&raw))
}

/// The indexes are the fields of `struct coalition_resource_usage` (osfmk/mach/coalition.h).
fn parse_coalition(raw: &[u64; 64]) -> Usage {
    // When a daemon works on behalf of an app, the kernel charges both of them:
    // here it is taken off the daemon and given to the app that asked for it.
    let billed = |own: usize, to_me: usize, to_others: usize| {
        raw[own] as f64 - raw[to_others] as f64 + raw[to_me] as f64
    };
    Usage {
        energy: Energy {
            cpu: billed(11, 20, 21) / NANO,
            gpu: billed(41, 42, 43) / NANO,
            ane: raw[39] as f64 / NANO,
        },
        cpu_secs: ticks_to_secs(billed(3, 9, 10)),
        gpu_secs: raw[8] as f64 / NANO,
        // Field 5 counts again those, among these, that woke up the whole chip.
        wakeups: raw[4] as f64,
        // What was written can be below zero for an instant: here it is a number close to 2^64.
        disk_bytes: raw[6].wrapping_add(raw[7]) as i64 as f64,
        open_secs: raw[2] as f64 / NANO,
        memory: raw[40] as f64,
    }
}

/// CPU energy used by a process since it started, in joules.
/// `None` for the processes of other users: for those macOS wants root.
pub fn process_energy(pid: i32) -> Option<f64> {
    const RUSAGE_INFO_V6: c_int = 6;
    // `struct rusage_info_v6` (sys/resource.h) is 58 numbers of 64 bits: 42 is `ri_energy_nj`.
    let mut raw = [0u64; 58];
    let ok = unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V6, raw.as_mut_ptr().cast()) } == 0;
    ok.then(|| raw[42] as f64 / NANO)
}

pub fn path_of(pid: i32) -> Option<String> {
    let mut buf = [0u8; 4096];
    let len = unsafe { proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if len > 0 {
        return Some(String::from_utf8_lossy(&buf[..len as usize]).into_owned());
    }
    // Updated while running, the program has lost its file: where it started from is still known.
    let raw = launch_args(pid)?;
    let path = raw.get(4..)?.split(|&b| b == 0).next()?;
    Some(String::from_utf8_lossy(path).into_owned())
}

/// How a process presents itself.
#[derive(Debug, PartialEq)]
pub struct Title {
    /// `argv[0]`: it says "claude" or "npm exec foo" where the file would say "2.1.357" or "node".
    pub name: String,
    /// The script it is running, if the process is an interpreter.
    pub script: Option<String>,
}

impl Title {
    pub fn label(&self) -> String {
        let Some(script) = &self.script else {
            return self.name.clone();
        };
        let short = match script.rsplit_once("node_modules/") {
            Some((_, package)) => package.trim_start_matches(".bin/"),
            None => script.rsplit('/').next().unwrap_or(script),
        };
        format!("{} · {short}", self.name)
    }
}

/// `None` for the processes of other users.
pub fn title_of(pid: i32) -> Option<Title> {
    parse_title(&launch_args(pid)?)
}

/// `argc` (4 bytes), path of the executable, zeros as padding, `argv`, environment variables.
fn launch_args(pid: i32) -> Option<Vec<u8>> {
    let mut name = [1 /* CTL_KERN */, 49 /* KERN_PROCARGS2 */, pid];
    let mut read = |buf: *mut c_void, len: &mut usize| unsafe {
        sysctl(name.as_mut_ptr(), 3, buf, len, ptr::null_mut(), 0) == 0
    };
    let mut len = 0;
    if !read(ptr::null_mut(), &mut len) {
        return None;
    }
    let mut buf = vec![0u8; len];
    if !read(buf.as_mut_ptr().cast(), &mut len) {
        return None;
    }
    buf.truncate(len);
    Some(buf)
}

/// Options, variables and code can hold passwords, and some programs write their options in their
/// title too: only the name of a program and the path of its script get out of here.
fn parse_title(raw: &[u8]) -> Option<Title> {
    let argc = i32::from_ne_bytes(raw.get(..4)?.try_into().ok()?).max(0) as usize;
    let after_path = raw[4..].iter().position(|&b| b == 0)? + 4;
    let path = String::from_utf8_lossy(&raw[4..after_path]);
    let file = path.rsplit('/').next()?.to_owned();
    // The arguments start at the next multiple of 8 bytes. If there is nothing there, the name is
    // empty and the first text after it is already an option or a variable.
    let start = 4 + (after_path - 3).next_multiple_of(8);
    if raw.get(start).is_none_or(|&b| b == 0) {
        return Some(Title {
            name: file,
            script: None,
        });
    }
    let args: Vec<_> = raw[start..]
        .split(|&b| b == 0)
        .take(argc)
        .map(String::from_utf8_lossy)
        .collect();

    let (title, args) = args.split_first()?;
    let title = title.trim().trim_start_matches('-');
    let mut words = title.split_whitespace();
    let name = match words.next()? {
        // Some programs show an address, with its password, or a variable.
        word if !harmless(word) => file,
        word if word == title => word.rsplit('/').next()?.to_owned(),
        // The package or the script it runs says more than "npm". After other commands, like "npm
        // start", come the arguments of a script.
        "npm" => match (words.next(), words.next()) {
            (Some(run @ ("run" | "run-script" | "exec" | "x")), Some(what)) if harmless(what) => {
                format!("npm {run} {what}")
            }
            (Some(command), _) if harmless(command) => format!("npm {command}"),
            _ => "npm".into(),
        },
        // Only the path of the executable says where a name with spaces ends.
        word if word.contains('/') || path.ends_with(title) => file,
        word => word.trim_end_matches(':').to_owned(),
    };
    if name.is_empty() {
        return None;
    }
    let script = script_of(&name, args);
    Some(Title { name, script })
}

/// Neither an option, nor a variable, nor an address, nor code.
fn harmless(word: &str) -> bool {
    !word.starts_with('-')
        && !word.contains("//")
        && !word.contains(['=', '"', '\'', '`', '(', ' ', '\n'])
}

/// The script an interpreter runs, unless its options leave a doubt.
fn script_of(name: &str, args: &[Cow<str>]) -> Option<String> {
    let interpreter = name
        .trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')
        .to_lowercase();
    // The letters of the options that stand alone, then of those followed by code, by a value and
    // by the script.
    let [alone, code, value, file] = match &*interpreter {
        "node" | "bun" => ["chiv", "ep", "rCdl", ""],
        "python" => ["bBdEhiIOPqRsSuvVx", "c", "WX", "m"],
        "ruby" => ["acdhlnpsSUvwy", "e", "CEIrX", ""],
        "perl" => ["acfhnpsStTuUvwWX", "eE", "ImM", ""],
        "php" => ["aCehHilmnqsvw", "rRBE", "cdStz", "fF"],
        "osascript" => ["EiP", "e", "lsT", ""],
        // With "-s" the code comes from stdin, as in "curl … | sh -s -- --token …".
        "sh" | "bash" => ["abefhiklmnprtuvxBCDEHPT", "cs", "oO", ""],
        "zsh" => ["adefghiklmnprtuvwxy", "cs", "o", ""],
        _ => return None,
    };
    let mut args = args.iter();
    let mut sure = true;
    let script = loop {
        let arg = args.next()?;
        let Some(option) = arg.strip_prefix('-') else {
            break &**arg;
        };
        if let Some(option) = option.strip_prefix('-') {
            sure = option.contains('=');
            match option.split('=').next()? {
                // What follows them is code, or for the code.
                "" | "eval" | "print" | "run" => return None,
                "require"
                | "import"
                | "loader"
                | "experimental-loader"
                | "env-file"
                | "env-file-if-exists"
                | "preload"
                | "define"
                | "init-file"
                | "rcfile"
                    if !sure =>
                {
                    args.next();
                    sure = true;
                }
                _ => {}
            }
            continue;
        }
        // With "-" alone the code comes from stdin.
        if option.is_empty() {
            return None;
        }
        // Letters can be together, and so can the last one and its value: "-um pytest", "-Werror".
        let mut letters = option.trim_start_matches(|c| alone.contains(c)).chars();
        let letter = letters.next();
        let attached = letters.as_str();
        let is_in = |list: &str| letter.is_some_and(|letter| list.contains(letter));
        sure = letter.is_none() || is_in(value) || is_in(file);
        if is_in(code) || (!sure && attached.contains(|c| code.contains(c))) {
            return None;
        }
        if is_in(file) && !attached.is_empty() {
            break attached;
        }
        if is_in(value) && attached.is_empty() {
            args.next();
        }
    };
    // An option that is not listed here can have a value too: after it, only a path will do.
    let clear = sure || script.contains(['/', '.']);
    (clear && !script.is_empty() && harmless(script)).then(|| script.to_owned())
}

/// The name the Finder shows for an app.
pub fn display_name(path: &str) -> String {
    let name = NSFileManager::defaultManager().displayNameAtPath(&NSString::from_str(path));
    // On disk an accent can be a letter of its own; nobody types it like that.
    let name = name.precomposedStringWithCanonicalMapping().to_string();
    name.strip_suffix(".app").unwrap_or(&name).to_owned()
}

/// The icon of an app as a PNG, to be drawn at 40 points or less.
pub fn icon_png(path: &str) -> Option<Vec<u8>> {
    let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
    let mut rect = NSRect::new(NSPoint::ZERO, NSSize::new(40., 40.));
    let bitmap = unsafe { image.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &bitmap);
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}

pub fn display_is_asleep() -> bool {
    unsafe { CGDisplayIsAsleep(CGMainDisplayID()) != 0 }
}

/// The Mac woke up by itself, with the display off, and goes back to sleep.
pub fn is_dark_wake() -> bool {
    unsafe { IOPMIsADarkWake(IOPMConnectionGetSystemCapabilities()) }
}

/// A process that keeps the Mac from going to sleep by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Assertion {
    pub pid: i32,
    /// It keeps the display on too.
    pub display: bool,
    /// It does so because it is using audio.
    pub audio: bool,
    /// Since when, in Unix seconds.
    pub since: i64,
}

/// `plugged` if the Mac is not on battery: some requests count only then.
pub fn assertions(plugged: bool) -> Vec<Assertion> {
    let mut by_process = ptr::null_mut();
    // SAFETY: a function with "Copy" or "Create" in its name gives away what it returns.
    let by_process = unsafe {
        IOPMCopyAssertionsByProcess(&mut by_process);
        Retained::<NSDictionary>::from_raw(by_process)
    };
    let Some(by_process) = by_process else {
        return Vec::new();
    };
    // The thread that answers AIs does not free temporary objects by itself: 8 kB a reading.
    autoreleasepool(|_| {
        let lists = by_process.allValues().to_vec().into_iter();
        lists
            .filter_map(|list| list.downcast::<NSArray>().ok())
            .flat_map(|list| list.to_vec())
            .filter_map(|assertion| {
                parse_assertion(&*assertion.downcast::<NSDictionary>().ok()?, plugged)
            })
            .collect()
    })
}

fn parse_assertion(assertion: &NSDictionary, plugged: bool) -> Option<Assertion> {
    let get = |key: &str| assertion.objectForKey(&NSString::from_str(key));
    let text = |key: &str| Some(get(key)?.downcast::<NSString>().ok()?.to_string());
    // `AssertionTrueType` turns old names, like NoIdleSleepAssertion, into the current ones.
    let display = match &*text("AssertionTrueType")? {
        "PreventUserIdleSystemSleep" => false,
        // On battery macOS ignores it, unless it asks for that too.
        "PreventSystemSleep"
            if plugged || number(assertion, "AppliesToLimitedPower") == Some(1.) =>
        {
            false
        }
        "PreventUserIdleDisplaySleep" => true,
        _ => return None,
    };
    let owner = text("Process Name");
    // powerd keeps the Mac awake while the display is on: that is the rule, not an app.
    if number(assertion, "AssertLevel") == Some(0.) || owner.as_deref() == Some("powerd") {
        return None;
    }
    // A daemon, like the one for audio, does it on behalf of the app that asked.
    let pid = |key: &str| number(assertion, key).map(|pid| pid as i32);
    let asker = pid("AssertionOnBehalfOfPID").filter(|pid| path_of(*pid).is_some());
    let since = get("AssertStartWhen")?.downcast::<NSDate>().ok()?;
    Some(Assertion {
        pid: asker.or_else(|| pid("AssertPID"))?,
        display,
        audio: owner.as_deref() == Some("coreaudiod"),
        since: since.timeIntervalSince1970() as i64,
    })
}

/// Connection to the SMC, the controller that measures the power of the whole Mac.
pub struct Smc {
    connection: u32,
    /// Which readings this Mac has: asking costs as much as reading.
    system: bool,
    display: bool,
}

/// Total power drawn by the Mac, in watts.
const SYSTEM_POWER: &[u8; 4] = b"PSTR";
/// Power that comes into the Mac, in watts. The Mac Studio with M5 Ultra has only this one: there
/// `PSTR` always reads 0. In a laptop it would count what charges the battery too.
const INPUT_POWER: &[u8; 4] = b"PD0R";
/// Power of the light of the display, in watts. Undocumented: checked by watching it change
/// between a white window and a black one, and stay still with CPU and GPU at full load.
const DISPLAY_POWER: &[u8; 4] = b"PBLR";

impl Smc {
    pub fn open() -> Option<Self> {
        let mut connection = 0;
        // SAFETY: IOServiceGetMatchingService releases `matching`, the service is up to us.
        unsafe {
            let matching = IOServiceNameMatching(c"AppleSMCKeysEndpoint".as_ptr());
            let service = IOServiceGetMatchingService(0, matching);
            if service == 0 {
                return None;
            }
            let result = IOServiceOpen(service, mach_task_self_, 0, &mut connection);
            IOObjectRelease(service);
            if result != 0 {
                return None;
            }
        }
        let mut smc = Self {
            connection,
            system: false,
            display: false,
        };
        (smc.system, smc.display) = (smc.has(SYSTEM_POWER), smc.has(DISPLAY_POWER));
        Some(smc)
    }

    pub fn system_power(&self) -> Option<f64> {
        let watts = self.system.then(|| self.read(SYSTEM_POWER))??;
        Some(watts).filter(|w| w.is_finite() && *w > 0.)
    }

    pub fn input_power(&self) -> Option<f64> {
        let watts = self.has(INPUT_POWER).then(|| self.read(INPUT_POWER))??;
        Some(watts).filter(|w| w.is_finite() && *w > 0.)
    }

    pub fn display_power(&self) -> Option<f64> {
        let watts = self.display.then(|| self.read(DISPLAY_POWER))??;
        Some(watts).filter(|w| w.is_finite() && *w >= 0.)
    }

    /// Whether the key exists and is an `f32`.
    fn has(&self, key: &[u8; 4]) -> bool {
        const KEY_INFO: u8 = 9;
        self.call(key, KEY_INFO, 0).is_some_and(|info| {
            let kind = u32::from_ne_bytes(field(&info, 32)).to_be_bytes();
            u32::from_ne_bytes(field(&info, 28)) == 4 && kind == *b"flt "
        })
    }

    fn read(&self, key: &[u8; 4]) -> Option<f64> {
        const READ: u8 = 5;
        Some(f32::from_le_bytes(field(&self.call(key, READ, 4)?, 48)).into())
    }

    /// `SMCKeyData_t`: key at 0, size at 28, type at 32, result at 40,
    /// command at 42, value at 48.
    fn call(&self, key: &[u8; 4], command: u8, size: u32) -> Option<[u8; 80]> {
        const HANDLE_YPC_EVENT: u32 = 2;
        let mut input = [0u8; 80];
        input[0..4].copy_from_slice(&u32::from_be_bytes(*key).to_ne_bytes());
        input[28..32].copy_from_slice(&size.to_ne_bytes());
        input[42] = command;
        let (mut output, mut len) = ([0u8; 80], 80);
        let result = unsafe {
            IOConnectCallStructMethod(
                self.connection,
                HANDLE_YPC_EVENT,
                input.as_ptr().cast(),
                input.len(),
                output.as_mut_ptr().cast(),
                &mut len,
            )
        };
        (result == 0 && output[40] == 0).then_some(output)
    }
}

impl Drop for Smc {
    /// With the app closed the MCP opens one per question, and after a few hundred macOS refuses.
    fn drop(&mut self) {
        unsafe { IOServiceClose(self.connection) };
    }
}

fn field(output: &[u8; 80], at: usize) -> [u8; 4] {
    output[at..at + 4].try_into().unwrap()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Battery {
    pub percent: f64,
    pub plugged: bool,
    pub charging: bool,
    /// The estimates of macOS.
    pub minutes_to_full: Option<f64>,
    pub minutes_to_empty: Option<f64>,
    pub remaining_wh: f64,
    pub full_wh: f64,
    pub remaining_mah: f64,
    pub full_mah: f64,
    pub design_mah: f64,
    /// Nominal capacity compared to the design one, rounded up as macOS does. The figure of System
    /// Settings starts from 100% and goes down slowly, so it can differ.
    pub health: f64,
    pub cycles: f64,
    /// How many cycles it is made to last.
    pub design_cycles: Option<f64>,
    pub made: Option<Date>,
    pub celsius: Option<f64>,
    pub volts: f64,
    /// Current that goes into (positive) or out of (negative) the battery.
    pub amps: f64,
    /// When the battery gave these numbers, in Unix seconds: it happens once a minute.
    pub read_at: Option<i64>,
}

impl Battery {
    pub fn watts(&self) -> f64 {
        self.volts * self.amps
    }
}

/// The battery, read again only when it has new numbers: reading it all costs thirty times more.
#[derive(Default)]
pub struct Gauge {
    signs: Option<[f64; 3]>,
    battery: Option<Battery>,
}

impl Gauge {
    pub fn read(&mut self) -> Option<Battery> {
        let signs = battery_signs();
        if signs != self.signs {
            (self.signs, self.battery) = (signs, battery());
        }
        self.battery
    }
}

/// What changes together with all the rest: the time of the numbers, once a minute, and the
/// power adapter. A missing one is NaN, different even from itself, so all is read every time.
fn battery_signs() -> Option<[f64; 3]> {
    let service = service(c"AppleSmartBattery")?;
    let signs = ["UpdateTime", "ExternalConnected", "IsCharging"].map(|key| {
        let key = NSString::from_str(key);
        // SAFETY: "Create" gives away what it returns.
        let value = unsafe {
            Retained::from_raw(IORegistryEntryCreateCFProperty(
                service,
                &*key,
                ptr::null(),
                0,
            ))
        };
        let number = value.and_then(|value| value.downcast::<NSNumber>().ok());
        number.map_or(f64::NAN, |number| number.as_f64())
    });
    unsafe { IOObjectRelease(service) };
    Some(signs)
}

pub fn battery() -> Option<Battery> {
    let nested = |props: &NSDictionary| {
        let data = props.objectForKey(&NSString::from_str("BatteryData"))?;
        data.downcast::<NSDictionary>().ok()
    };
    let battery = properties(c"AppleSmartBattery")?;
    let data = nested(&battery);
    // Since macOS 27, temperature and manufacture date are in a separate service.
    let pack = properties(c"AppleSmartBatteryPack")
        .as_deref()
        .and_then(nested);
    let sources = [Some(battery), data, pack];
    let get = |key: &str| {
        sources
            .iter()
            .flatten()
            .find_map(|source| number(source, key))
    };

    let volts = get("Voltage")? / 1000.;
    // Before macOS 27 the capacities had other names.
    let full = get("FullChargeCapacity").or_else(|| get("AppleRawMaxCapacity"))?;
    let remaining = get("RemainingCapacity").or_else(|| get("AppleRawCurrentCapacity"))?;
    let design = get("DesignCapacity")?;
    let nominal = get("NominalChargeCapacity").unwrap_or(full);
    let macos = power_source();
    // -1 is how macOS says that it is still working it out, 0 that it does not apply.
    let minutes = |key: &str| number(macos.as_ref()?, key).filter(|minutes| *minutes > 0.);
    let pack_volts = nominal_volts(volts);
    Some(Battery {
        percent: get("CurrentCapacity")?,
        plugged: get("ExternalConnected")? != 0.,
        charging: get("IsCharging")? != 0.,
        minutes_to_full: minutes("Time to Full Charge"),
        minutes_to_empty: minutes("Time to Empty"),
        remaining_wh: remaining / 1000. * pack_volts,
        full_wh: full / 1000. * pack_volts,
        remaining_mah: remaining,
        full_mah: full,
        design_mah: design,
        health: (nominal / design * 100.).ceil().min(100.),
        cycles: get("CycleCount").unwrap_or(0.),
        design_cycles: get("DesignCycleCount9C"),
        made: get("ManufactureDate").and_then(|raw| manufacture_date(raw as u64)),
        celsius: get("Temperature").map(|hundredths| hundredths / 100.),
        volts,
        amps: get("InstantAmperage").unwrap_or(0.) / 1000.,
        read_at: get("UpdateTime").map(|secs| secs as i64),
    })
}

/// The nominal voltage of a cell is 3.86 V, and the present one tells how many are in series: each
/// has more than 3.1 V, even almost empty and under load, and less than 4.6 V.
fn nominal_volts(volts: f64) -> f64 {
    3.86 * (volts / 4.6).ceil()
}

/// The battery as macOS shows it. Only its estimates are read here: those of the battery itself
/// can be an hour away from what the menu of macOS says.
fn power_source() -> Option<Retained<NSDictionary>> {
    // SAFETY: "Copy" gives away what it returns, "Get" only lends it.
    let info = unsafe { Retained::from_raw(IOPSCopyPowerSourcesInfo()) }?;
    let sources = unsafe { Retained::from_raw(IOPSCopyPowerSourcesList(&*info)) }?;
    sources.iter().find_map(|source| {
        let source = unsafe { Retained::retain(IOPSGetPowerSourceDescription(&*info, &*source)) }?;
        let kind = source.objectForKey(&NSString::from_str("Type"))?;
        // A UPS is a power source too.
        let internal = kind.downcast::<NSString>().ok()?.to_string() == "InternalBattery";
        internal.then_some(source)
    })
}

/// Six ASCII digits, from the least significant byte: years since 1992, month and day.
/// Undocumented: checked against the date shown by System Information.
fn manufacture_date(raw: u64) -> Option<Date> {
    let digits = raw.to_le_bytes().map(|byte| char::from(byte).to_digit(10));
    let pair = |at: usize| Some((digits[at]? * 10 + digits[at + 1]?) as i8);
    Date::new(1992 + i16::from(pair(0)?), pair(2)?, pair(4)?).ok()
}

fn service(class: &CStr) -> Option<u32> {
    let service = unsafe { IOServiceGetMatchingService(0, IOServiceMatching(class.as_ptr())) };
    (service != 0).then_some(service)
}

fn properties(class: &CStr) -> Option<Retained<NSDictionary>> {
    let service = service(class)?;
    // SAFETY: "Create" gives away what it returns.
    unsafe {
        let mut props = ptr::null_mut();
        IORegistryEntryCreateCFProperties(service, &mut props, ptr::null(), 0);
        IOObjectRelease(service);
        Retained::from_raw(props)
    }
}

/// Booleans are `NSNumber` too. Negative currents come as `u64`: `as_i64` puts them right.
fn number(dictionary: &NSDictionary, key: &str) -> Option<f64> {
    let value = dictionary.objectForKey(&NSString::from_str(key))?;
    Some(value.downcast::<NSNumber>().ok()?.as_i64() as f64)
}

/// The kernel of a virtual Mac, like those of GitHub Actions, has no energy counters.
#[cfg(test)]
pub fn is_virtual() -> bool {
    let sysctl = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "kern.hv_vmm_present"])
        .output();
    sysctl.unwrap().stdout == b"1\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_spent_for_others_moves_to_who_asked() {
        let mut raw = [0; 64];
        (raw[11], raw[20], raw[21]) = (10_000_000_000, 2_000_000_000, 7_000_000_000);
        (raw[41], raw[42], raw[43]) = (4_000_000_000, 0, 1_000_000_000);
        raw[39] = 500_000_000;
        assert_eq!(
            parse_coalition(&raw).energy,
            Energy {
                cpu: 5.,
                gpu: 3.,
                ane: 0.5
            }
        );
    }

    /// macOS subtracts two counters that keep growing: for an instant the result can be below zero.
    #[test]
    fn disk_bytes_survive_a_counter_below_zero() {
        let mut raw = [0; 64];
        (raw[6], raw[7]) = (4_096, 512u64.wrapping_neg());
        assert_eq!(parse_coalition(&raw).disk_bytes, 3_584.);
        raw[6] = 0;
        assert_eq!(parse_coalition(&raw).disk_bytes, -512.);
    }

    #[test]
    fn title_is_readable_and_hides_secrets() {
        let label = |path: &str, args: &str| {
            let argc = args.split('\0').count() as i32;
            let mut raw = [&argc.to_ne_bytes()[..], path.as_bytes(), b"\0"].concat();
            raw.resize(4 + (raw.len() - 4).next_multiple_of(8), 0);
            raw.extend(format!("{args}\0PASSWORD=secret\0").bytes());
            parse_title(&raw).unwrap().label()
        };
        for (path, args, expected) in [
            ("/opt/2.1.357", "claude", "claude"),
            ("/My App/claude", "/My App/claude\0/file", "claude"),
            ("/My App/My Server", "My Server", "My Server"),
            ("/bin/node", "node", "node"),
            (
                "/bin/node",
                "node\0/x/node_modules/.bin/vite",
                "node · vite",
            ),
            (
                "/bin/node",
                "node\0--option\0/a/app.ts\0secret",
                "node · app.ts",
            ),
            (
                "/bin/python3",
                "python3\0-um\0pytest\0secret",
                "python3 · pytest",
            ),
            // The value of an option is not the script, and code is never shown.
            (
                "/bin/node",
                "node\0-r\0./a.js\0--import\0tsx\0app",
                "node · app",
            ),
            (
                "/bin/node",
                "node\0--env-file-if-exists\0.env\0server.js",
                "node · server.js",
            ),
            (
                "/bin/bun",
                "bun\0--define\0a.b:secret\0-d\0a.b:secret\0app.ts",
                "bun · app.ts",
            ),
            (
                "/bin/python3",
                "python3\0-W\0error\0-I\0app.py",
                "python3 · app.py",
            ),
            (
                "/bin/php",
                "php\0-dlimit=1\0artisan\0secret",
                "php · artisan",
            ),
            ("/bin/bash", "bash\0-euo\0pipefail\0run.sh", "bash · run.sh"),
            ("/bin/bash", "bash\0--unknown\0secret", "bash"),
            ("/bin/bash", "bash\0-lc\0./a.secret", "bash"),
            ("/bin/zsh", "-zsh\0-c\0export TOKEN=secret", "zsh"),
            ("/bin/node", "node\0--eval\0a.secret", "node"),
            ("/bin/python3", "python3\0-c\0login('a.secret')", "python3"),
            ("/bin/perl", "perl\0-I\0secret\0-e\0a.secret", "perl"),
            // Code and values can be attached to their option.
            ("/bin/perl", "perl\0-pe's/a/b/'\0a.secret", "perl"),
            ("/bin/node", "node\0--eval=x\0secret", "node"),
            ("/bin/python3", "python3\0-ucx=1\0secret", "python3"),
            (
                "/bin/python3",
                "python3\0-mpytest\0a.secret",
                "python3 · pytest",
            ),
            ("/bin/ruby", "ruby\0-rset\0rake\0secret", "ruby · rake"),
            ("/bin/perl", "perl\0-MCGI\0app.pl\0secret", "perl · app.pl"),
            ("/bin/perl", "perl\0-xdirI\0app.pl\0secret", "perl · app.pl"),
            ("/bin/php", "php\0-fapp.php\0a.secret", "php · app.php"),
            ("/bin/php", "php\0-f\0app.php\0secret", "php · app.php"),
            ("/bin/zsh", "zsh\0-O\0/run\0secret", "zsh · run"),
            ("/bin/zsh", "zsh\0-9c\0a.secret", "zsh"),
            // The script comes from stdin: what follows is for it.
            ("/bin/sh", "sh\0-s\0--\0--token\0a.secret", "sh"),
            ("/bin/python3", "python3\0-\0a.secret", "python3"),
            ("/bin/php", "php\0--\0a.secret", "php"),
            // Programs that write their own arguments in the title.
            (
                "/bin/node",
                "npm exec @a/b secret --key=secret",
                "npm exec @a/b",
            ),
            (
                "/bin/node",
                "npm install https://secret@b/c.tgz",
                "npm install",
            ),
            ("/bin/node", "npm set //host/:_authToken=secret", "npm set"),
            ("/bin/node", "npm run dev:web secret", "npm run dev:web"),
            ("/bin/node", "npm start secret", "npm start"),
            ("/bin/server", "/bin/server --password secret", "server"),
            ("/bin/server", "/bin/server login a/secret", "server"),
            ("/bin/postgres", "postgres: secret db idle", "postgres"),
            ("/bin/worker", "redis://u:secret@host", "worker"),
            // No name at all, or wiped: the first text left is an option or a variable.
            ("/bin/server", "", "server"),
            ("/bin/server", "\0secret", "server"),
            ("/bin/node", "\0\0\0\0\0\0\0", "node"),
        ] {
            assert_eq!(label(path, args), expected, "{args:?}");
        }
        assert_eq!(parse_title(b"\x01\0"), None);
    }

    #[test]
    fn the_manufacture_date_is_six_digits() {
        let made = |text: &[u8; 8]| manufacture_date(u64::from_le_bytes(*text));
        assert_eq!(made(b"341011\0\0"), Some(jiff::civil::date(2026, 10, 11)));
        assert_eq!(made(b"341311\0\0"), None, "there is no month 13");
        assert_eq!(manufacture_date(0), None);
    }

    #[test]
    fn the_cells_are_the_same_full_and_empty() {
        for (cells, volts) in [(3., 13.5), (3., 11.4), (3., 9.3), (2., 9.), (2., 6.2)] {
            assert_eq!(nominal_volts(volts), 3.86 * cells, "{volts} V");
        }
    }

    /// The battery itself once said 292 minutes when macOS showed 223.
    #[test]
    fn the_time_left_is_the_one_macos_shows() {
        let shown = || {
            let pmset = std::process::Command::new("/usr/bin/pmset")
                .args(["-g", "batt"])
                .output();
            let text = String::from_utf8(pmset.unwrap().stdout).unwrap();
            let time = text.split(" remaining").next()?.rsplit(' ').next()?;
            let (hours, minutes) = time.split_once(':')?;
            let minutes = hours.parse::<f64>().ok()? * 60. + minutes.parse::<f64>().ok()?;
            (minutes > 0.).then_some(minutes)
        };
        let read = || {
            let battery = battery()?;
            battery.minutes_to_full.or(battery.minutes_to_empty)
        };
        // It can change between one reading and the other, not twice in a row.
        assert!((0..2).any(|_| read() == shown()));
    }

    #[test]
    fn a_name_is_written_as_people_type_it() {
        let folder = std::env::temp_dir().join(format!("ubattery-name-{}", std::process::id()));
        // As the Finder saves it: a U, then the two dots.
        let app = folder.join("U\u{308}bersicht.app");
        std::fs::create_dir_all(&app).unwrap();
        let name = display_name(app.to_str().unwrap());
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(name, "\u{dc}bersicht");
    }

    #[test]
    fn sees_who_keeps_the_mac_awake() {
        let mut caffeinate = std::process::Command::new("caffeinate")
            .args(["-d", "-s", "-t", "20"])
            .spawn()
            .unwrap();
        let pid = caffeinate.id() as i32;
        let mine = |plugged| {
            let mut mine = assertions(plugged);
            mine.retain(|assertion| assertion.pid == pid);
            mine
        };
        let both = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            mine(true).len() == 2
        });
        let on_battery = mine(false);
        caffeinate.kill().unwrap();
        caffeinate.wait().unwrap();
        assert!(both, "caffeinate keeps the Mac and the display on");
        let [display] = &on_battery[..] else {
            panic!("on battery macOS ignores -s: {on_battery:?}");
        };
        let now = jiff::Timestamp::now().as_second();
        assert!(display.display && !display.audio && (now - 20..=now).contains(&display.since));
    }

    #[test]
    fn a_program_updated_while_running_keeps_its_path() {
        const COPY: &str = "UBATTERY_COPY";
        if std::env::var_os(COPY).is_some() {
            // The copy started below waits to be closed.
            std::io::stdin().read_line(&mut String::new()).unwrap();
            return;
        }
        // Any program will do, except a copy of a system one: macOS sometimes kills it.
        let path = std::env::temp_dir().join(format!("ubattery-copy-{}", std::process::id()));
        std::fs::copy(std::env::current_exe().unwrap(), &path).unwrap();
        let mut copy = std::process::Command::new(&path)
            .arg("a_program_updated_while_running_keeps_its_path")
            .env(COPY, "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // Once it has written something macOS has checked it, and no longer needs the file.
        std::io::Read::read_exact(copy.stdout.as_mut().unwrap(), &mut [0]).unwrap();
        std::fs::remove_file(&path).unwrap();
        let found = path_of(copy.id() as i32);
        copy.wait().unwrap();
        assert_eq!(found.as_deref(), path.to_str());
    }

    /// Reads the Mac it runs on: this is where a macOS update that changes the counters shows up.
    #[test]
    fn reads_this_mac() {
        let me = std::process::id() as i32;
        assert!(pids().contains(&me));
        let mine = coalition_of(me).unwrap();
        assert!(coalitions()[&mine] > 0);
        let usage = coalition_usage(mine).unwrap();
        assert!(usage.cpu_secs > 0. && usage.memory > 0.);
        assert!(usage.energy.cpu > 0. || is_virtual());
        assert!(process_energy(me).unwrap() > 0. || is_virtual());
        assert!(title_of(me).is_some());
        assert_eq!(process_energy(1), None, "launchd belongs to root");
        assert!(
            icon_png("/System/Applications/Calculator.app")
                .unwrap()
                .starts_with(b"\x89PNG")
        );
        let mut gauge = Gauge::default();
        if let Some(battery) = gauge.read() {
            let signs = gauge.signs.unwrap();
            assert!(!signs.iter().any(|sign| sign.is_nan()), "{signs:?}");
            assert!((1. ..=100.).contains(&battery.percent), "{battery:?}");
            assert!((20. ..=110.).contains(&battery.full_wh), "{battery:?}");
            assert!(
                (5. ..60.).contains(&battery.celsius.unwrap()),
                "{battery:?}"
            );
            assert!(
                battery.made.unwrap() > jiff::civil::date(2020, 1, 1),
                "{battery:?}"
            );
            assert!((0.5..300.).contains(&Smc::open().unwrap().system_power().unwrap()));
        }
    }
}
