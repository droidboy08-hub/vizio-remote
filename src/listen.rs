//! Finds the paired remote and reads each press.
//!
//! The remote shows up as a keyboard. We take it exclusively (`grab`) so a
//! press does not also type into whatever window is open. Power, for example,
//! would otherwise be handled by the desktop.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use evdev::{Device, EventType, MiscCode};

use crate::act::{self, Job, Step};
use crate::buttons;
use crate::config::{self, Config};
use crate::pointer::Pointer;

macro_rules! say {
    ($($arg:tt)*) => {{
        println!($($arg)*);
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }};
}

const POLL_MS: i32 = 400;
/// How often a held command button may fire again. The kernel repeats much faster.
const REPEAT_GAP: Duration = Duration::from_millis(180);

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

#[derive(Clone, Debug)]
pub struct Found {
    pub path: PathBuf,
    pub name: String,
    pub address: String,
}

pub fn matching_devices(name_part: &str) -> Vec<Found> {
    let filter = name_part.to_lowercase();
    let mut found = Vec::new();
    let entries = match std::fs::read_dir("/sys/class/input") {
        Ok(entries) => entries,
        Err(_) => return found,
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let event_name = file_name.to_string_lossy();
        if !event_name.starts_with("event") {
            continue;
        }
        let device_dir = entry.path().join("device");
        let Ok(name) = std::fs::read_to_string(device_dir.join("name")) else {
            continue;
        };
        let name = name.trim().to_string();
        if !name.to_lowercase().contains(&filter) {
            continue;
        }
        let address = std::fs::read_to_string(device_dir.join("uniq"))
            .unwrap_or_default()
            .trim()
            .to_string();
        found.push(Found {
            path: PathBuf::from("/dev/input").join(event_name.as_ref()),
            name,
            address,
        });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

pub fn access(found: &Found) -> Result<(), String> {
    match Device::open(&found.path) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == ErrorKind::PermissionDenied => Err(permission_message(found)),
        Err(err) => Err(format!("Could not open {}: {err}", found.path.display())),
    }
}

fn permission_message(found: &Found) -> String {
    format!(
        "The remote \"{}\" is connected ({}) but this program is not allowed to read it.\n\
         \n\
         Run this once:\n\
         \n\
             sudo {}\n\
         \n\
         That installs a device rule for remotes whose name starts with XRT. It does not change your other keyboards.",
        found.name,
        found.path.display(),
        setup_script()
    )
}

fn setup_script() -> String {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [
                dir.join("scripts/allow-remote.sh"),
                dir.join("../scripts/allow-remote.sh"),
                dir.join("../../scripts/allow-remote.sh"),
            ] {
                if candidate.is_file() {
                    let path = candidate.canonicalize().unwrap_or(candidate);
                    return path.display().to_string();
                }
            }
        }
    }
    "./scripts/allow-remote.sh".to_string()
}

pub enum Mode {
    Run,
    Learn,
}

/// Wait for the remote and handle presses until Ctrl-C or a stop signal.
pub fn run(config_path: &Path, mode: Mode) -> Result<(), String> {
    install_stop_handler()?;
    let mut config = load_or_create(config_path)?;
    let mut stamp = config::modified(&config.path);
    say!("Config: {}", config.path.display());

    let mut announced_wait = false;
    while !STOP.load(Ordering::SeqCst) {
        let devices = matching_devices(&config.remote_name);
        if devices.is_empty() {
            if !announced_wait {
                say!(
                    "Waiting for a remote whose name contains \"{}\". Press a button on it to wake it.",
                    config.remote_name
                );
                announced_wait = true;
            }
            sleep_until_stop(Duration::from_secs(1));
            reload_if_changed(&mut config, &mut stamp);
            continue;
        }
        announced_wait = false;
        match session(&devices, &mut config, &mut stamp, &mode) {
            Ok(()) => return Ok(()),
            Err(SessionEnd::Stopped) => return Ok(()),
            Err(SessionEnd::Disconnected) => {
                say!("The remote disconnected. Waiting for it to come back.");
            }
            Err(SessionEnd::Message(message)) => return Err(message),
        }
    }
    Ok(())
}

enum SessionEnd {
    Stopped,
    Disconnected,
    Message(String),
}

struct Opened {
    found: Found,
    device: Device,
}

struct Held {
    scan: Option<u32>,
    /// Key we told wtype to hold down, so we can release it.
    down_key: Option<String>,
    /// Mouse button held down, so a click can also drag.
    mouse_button: Option<u32>,
    last_command: Option<Instant>,
    /// How many repeats of this hold we have already acted on.
    repeats: u16,
}

fn blank_held(scan: Option<u32>) -> Held {
    Held {
        scan,
        down_key: None,
        mouse_button: None,
        last_command: None,
        repeats: 0,
    }
}

fn session(
    devices: &[Found],
    config: &mut Config,
    stamp: &mut Option<SystemTime>,
    mode: &Mode,
) -> Result<(), SessionEnd> {
    let mut opened = Vec::new();
    for found in devices {
        let mut device = Device::open(&found.path).map_err(|err| {
            if err.kind() == ErrorKind::PermissionDenied {
                SessionEnd::Message(permission_message(found))
            } else {
                SessionEnd::Message(format!("Could not open {}: {err}", found.path.display()))
            }
        })?;
        device.set_nonblocking(true).map_err(|err| {
            SessionEnd::Message(format!(
                "Could not set {} non-blocking: {err}",
                found.path.display()
            ))
        })?;
        device.grab().map_err(|err| {
            SessionEnd::Message(format!(
                "Could not take exclusive use of {} ({}). Another program may already be using it. ({err})",
                found.name,
                found.path.display()
            ))
        })?;
        let address = if found.address.is_empty() {
            String::new()
        } else {
            format!("  {}", found.address)
        };
        say!("Remote: {} ({}){address}", found.name, found.path.display());
        opened.push(Opened {
            found: found.clone(),
            device,
        });
    }
    match mode {
        Mode::Learn => {
            say!("Press each button. Nothing is typed into other windows. Ctrl-C stops.")
        }
        Mode::Run => say!(
            "Presses stay in this helper. Edit the config file to change a button. Ctrl-C stops."
        ),
    }

    let mut pending_scan: Option<u32> = None;
    let mut held: HashMap<u16, Held> = HashMap::new();
    let mut reported_unknown: HashSet<u32> = HashSet::new();
    let mut cursor: Option<Pointer> = None;
    let config_path = config.path.display().to_string();

    loop {
        if STOP.load(Ordering::SeqCst) {
            release_all(&held, &mut cursor);
            return Err(SessionEnd::Stopped);
        }
        if let Some(pointer) = cursor.as_mut() {
            pointer.drain();
        }
        if reload_if_changed(config, stamp) {
            reported_unknown.clear();
        }

        let fds: Vec<i32> = opened
            .iter()
            .map(|remote| remote.device.as_raw_fd())
            .collect();
        match wait_any(&fds, POLL_MS) {
            Ok(false) => continue,
            Ok(true) => {}
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::ConnectionReset => {
                release_all(&held, &mut cursor);
                return Err(SessionEnd::Disconnected);
            }
            Err(err) => {
                release_all(&held, &mut cursor);
                return Err(SessionEnd::Message(format!(
                    "Could not wait on the remote: {err}"
                )));
            }
        }

        for remote in &mut opened {
            let events = match remote.device.fetch_events() {
                Ok(events) => events.collect::<Vec<_>>(),
                Err(err) if err.kind() == ErrorKind::WouldBlock => continue,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if disconnected(&err) => {
                    release_all(&held, &mut cursor);
                    return Err(SessionEnd::Disconnected);
                }
                Err(err) => {
                    release_all(&held, &mut cursor);
                    return Err(SessionEnd::Message(format!(
                        "Stopped reading {}: {err}",
                        remote.found.path.display()
                    )));
                }
            };

            for event in events {
                if event.event_type() == EventType::MISC && event.code() == MiscCode::MSC_SCAN.0 {
                    pending_scan = Some(event.value() as u32);
                    continue;
                }
                if event.event_type() != EventType::KEY {
                    if event.event_type() == EventType::SYNCHRONIZATION {
                        pending_scan = None;
                    }
                    continue;
                }
                let step = match event.value() {
                    0 => Step::Release,
                    1 => Step::Press,
                    2 => Step::Repeat,
                    _ => continue,
                };
                let code = event.code();
                let scan = match step {
                    Step::Press => pending_scan
                        .take()
                        .or_else(|| held.get(&code).and_then(|item| item.scan)),
                    Step::Repeat | Step::Release => held
                        .get(&code)
                        .and_then(|item| item.scan)
                        .or(pending_scan.take()),
                };

                if step == Step::Release {
                    if let Some(item) = held.remove(&code) {
                        if let Some(key) = item.down_key {
                            if let Err(err) = act::perform(&Job::Up(key), &config_path) {
                                eprintln!("error: {err}");
                            }
                        }
                        if let Some(button) = item.mouse_button {
                            if let Err(err) = send_mouse(&mut cursor, &Job::MouseUp(button), 0) {
                                eprintln!("error: {err}");
                            }
                        }
                    }
                    continue;
                }

                let button = scan
                    .and_then(|value| config.by_scan(value))
                    .or_else(|| config.by_linux_key(code));

                match mode {
                    Mode::Learn => {
                        if step == Step::Press {
                            print_learn(scan, code, button.map(|item| item.name.as_str()));
                        }
                        held.entry(code).or_insert(blank_held(scan));
                    }
                    Mode::Run => {
                        let Some(button) = button else {
                            if step == Step::Press {
                                note_unknown(scan, code, &mut reported_unknown);
                            }
                            held.entry(code).or_insert(blank_held(scan));
                            continue;
                        };
                        if step == Step::Repeat {
                            let too_soon = held
                                .get(&code)
                                .and_then(|item| item.last_command)
                                .is_some_and(|when| when.elapsed() < REPEAT_GAP);
                            if too_soon {
                                continue;
                            }
                        }
                        let repeats = match step {
                            Step::Press => 0,
                            Step::Repeat => held
                                .get(&code)
                                .map(|item| item.repeats.saturating_add(1))
                                .unwrap_or(1),
                            Step::Release => 0,
                        };
                        let action_job = act::job(&button.action, step);
                        let down_key = match &action_job {
                            Job::Down(key) => Some(key.clone()),
                            _ => None,
                        };
                        let mouse_button = match &action_job {
                            Job::MouseDown(button) => Some(*button),
                            _ => None,
                        };
                        let ran_command = matches!(action_job, Job::Run(_));
                        let moves_cursor = matches!(
                            action_job,
                            Job::Nudge { .. } | Job::MouseDown(_) | Job::MouseUp(_)
                        );
                        if step == Step::Press {
                            say!("{}  →  {}", button.label, button.action.describe());
                        }
                        let result = if moves_cursor {
                            send_mouse(&mut cursor, &action_job, repeats)
                        } else {
                            act::perform(&action_job, &config_path)
                        };
                        if let Err(err) = result {
                            eprintln!("error: {err}");
                        }
                        let entry = held.entry(code).or_insert(blank_held(scan));
                        entry.scan = scan;
                        entry.repeats = repeats;
                        if let Some(key) = down_key {
                            entry.down_key = Some(key);
                        }
                        if let Some(button) = mouse_button {
                            entry.mouse_button = Some(button);
                        }
                        if ran_command {
                            entry.last_command = Some(Instant::now());
                        }
                    }
                }
            }
        }
    }
}

fn print_learn(scan: Option<u32>, code: u16, name: Option<&str>) {
    let scan_text = scan
        .map(buttons::format_scan)
        .unwrap_or_else(|| "no scan".to_string());
    match name {
        Some(name) => say!(
            "{name:<14} scan {scan_text}    linux {}",
            buttons::linux_key_name(code)
        ),
        None => {
            say!(
                "(no name)       scan {scan_text}    linux {}",
                buttons::linux_key_name(code)
            );
            if let Some(scan) = scan {
                say!("  Add this to buttons.toml:");
                say!("  [buttons.some_name]");
                say!("  scan = \"{}\"", buttons::format_scan(scan));
                say!("  command = \"echo pressed\"");
            }
        }
    }
}

fn note_unknown(scan: Option<u32>, code: u16, seen: &mut HashSet<u32>) {
    let key = scan.unwrap_or(u32::from(code));
    if !seen.insert(key) {
        return;
    }
    match scan {
        Some(scan) => eprintln!(
            "No button is set for scan {}. Linux called it {}. Run `./remote learn` to name it.",
            buttons::format_scan(scan),
            buttons::linux_key_name(code)
        ),
        None => eprintln!(
            "A press arrived with no scan code (linux {}). It was ignored.",
            buttons::linux_key_name(code)
        ),
    }
}

fn release_all(held: &HashMap<u16, Held>, cursor: &mut Option<Pointer>) {
    for item in held.values() {
        if let Some(key) = &item.down_key {
            if let Err(err) = act::perform(&Job::Up(key.clone()), "") {
                eprintln!("error: {err}");
            }
        }
        if let Some(button) = item.mouse_button {
            if let Err(err) = send_mouse(cursor, &Job::MouseUp(button), 0) {
                eprintln!("error: {err}");
            }
        }
    }
}

fn send_mouse(cursor: &mut Option<Pointer>, job: &Job, repeats: u16) -> Result<(), String> {
    let pointer = match cursor {
        Some(pointer) => pointer,
        None => {
            let pointer = Pointer::connect()?;
            say!("Cursor is on. The direction pad moves it, and OK clicks.");
            cursor.insert(pointer)
        }
    };
    match job {
        Job::Nudge { x, y } => {
            let step = crate::pointer::step_pixels(repeats);
            pointer.move_by(x * step, y * step)
        }
        Job::MouseDown(code) => pointer.button(*code, true),
        Job::MouseUp(code) => pointer.button(*code, false),
        _ => Ok(()),
    }
}

fn disconnected(err: &std::io::Error) -> bool {
    matches!(err.raw_os_error(), Some(5 | 19 | 6))
}

fn reload_if_changed(config: &mut Config, stamp: &mut Option<SystemTime>) -> bool {
    let now = config::modified(&config.path);
    if now == *stamp {
        return false;
    }
    match Config::load(&config.path) {
        Ok(fresh) => {
            say!("Reloaded {}", fresh.path.display());
            *config = fresh;
            *stamp = now;
            true
        }
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!("Keeping the previous button settings.");
            *stamp = now;
            false
        }
    }
}

fn load_or_create(path: &Path) -> Result<Config, String> {
    if !path.exists() {
        config::write_default_config(path)?;
        say!("Wrote a button list at {}", path.display());
    }
    Config::load(path)
}

fn sleep_until_stop(duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end && !STOP.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_any(fds: &[i32], timeout_ms: i32) -> std::io::Result<bool> {
    let mut pollfds: Vec<libc::pollfd> = fds
        .iter()
        .map(|fd| libc::pollfd {
            fd: *fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let result = unsafe {
        libc::poll(
            pollfds.as_mut_ptr(),
            pollfds.len() as libc::nfds_t,
            timeout_ms,
        )
    };
    if result < 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() == ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(err);
    }
    let hung_up = pollfds
        .iter()
        .any(|pollfd| pollfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0);
    if hung_up {
        return Err(std::io::Error::new(
            ErrorKind::ConnectionReset,
            "the remote went away",
        ));
    }
    Ok(result > 0)
}

fn install_stop_handler() -> Result<(), String> {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_stop as *const () as libc::sighandler_t;
        if libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut()) != 0
            || libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut()) != 0
        {
            return Err("Could not install the stop handler.".into());
        }
    }
    Ok(())
}
