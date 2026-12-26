//! Reads `buttons.toml`.
//!
//! The file is a list of button names. Each name is either one we already
//! know (see `buttons.rs`) or a new name with a `scan` code from `learn`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

use crate::buttons::{self, KnownButton};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub path: PathBuf,
    pub remote_name: String,
    pub buttons: Vec<Button>,
    by_scan: HashMap<u32, usize>,
    /// Linux key code → button, only when that code belongs to one button.
    by_linux_key: HashMap<u16, usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub name: String,
    pub label: String,
    pub scans: Vec<u32>,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Do nothing. The press is still swallowed, so it does not type into a window.
    Ignore,
    /// `hold` is a single key that stays down while the button is held.
    /// A shortcut (ctrl+c) is tapped once.
    Key {
        combo: Combo,
        hold: bool,
    },
    Command {
        line: String,
        repeat: bool,
    },
    /// Move the cursor, or click. The desktop sees this as a real mouse.
    Mouse(MouseAction),
}

/// One mouse action. `x` and `y` are a direction: -1, 0, or 1. The listener
/// decides how many pixels that becomes, so holding the button can speed up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Move { x: i32, y: i32 },
    Click(MouseButton),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
}

impl MouseButton {
    /// Linux evdev code. Wayland wants these, not its own numbering.
    pub fn code(self) -> u32 {
        match self {
            MouseButton::Left => 0x110,
            MouseButton::Right => 0x111,
        }
    }

    pub fn spec(self) -> &'static str {
        match self {
            MouseButton::Left => "click",
            MouseButton::Right => "right_click",
        }
    }
}

impl MouseAction {
    pub fn spec(self) -> &'static str {
        match self {
            MouseAction::Move { x: 0, y: -1 } => "up",
            MouseAction::Move { x: 0, y: 1 } => "down",
            MouseAction::Move { x: -1, y: 0 } => "left",
            MouseAction::Move { x: 1, y: 0 } => "right",
            MouseAction::Move { .. } => "up",
            MouseAction::Click(button) => button.spec(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Combo {
    /// wtype modifier names: ctrl, shift, alt, logo.
    pub modifiers: Vec<String>,
    /// An xkb key name, such as "Up" or "Return".
    pub key: String,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|err| format!("Could not read {}: {err}", path.display()))?;
        parse(&text, path)
    }

    #[cfg(test)]
    pub fn button(&self, name: &str) -> Option<&Button> {
        self.buttons.iter().find(|button| button.name == name)
    }

    pub fn by_scan(&self, scan: u32) -> Option<&Button> {
        self.by_scan.get(&scan).map(|index| &self.buttons[*index])
    }

    pub fn by_linux_key(&self, code: u16) -> Option<&Button> {
        self.by_linux_key
            .get(&code)
            .map(|index| &self.buttons[*index])
    }
}

impl Action {
    pub fn describe(&self) -> String {
        match self {
            Action::Ignore => "do nothing".to_string(),
            Action::Key { combo, hold: true } => format!("hold key {}", combo.key),
            Action::Key { combo, hold: false } => format!("tap {}", combo.display()),
            Action::Command { line, repeat } => {
                if *repeat {
                    format!("run while held: {line}")
                } else {
                    format!("run: {line}")
                }
            }
            Action::Mouse(MouseAction::Move { x, y }) => match (*x, *y) {
                (0, -1) => "move the cursor up".to_string(),
                (0, 1) => "move the cursor down".to_string(),
                (-1, 0) => "move the cursor left".to_string(),
                (1, 0) => "move the cursor right".to_string(),
                _ => "move the cursor".to_string(),
            },
            Action::Mouse(MouseAction::Click(MouseButton::Left)) => "left click".to_string(),
            Action::Mouse(MouseAction::Click(MouseButton::Right)) => "right click".to_string(),
        }
    }
}

impl Combo {
    fn display(&self) -> String {
        if self.modifiers.is_empty() {
            self.key.clone()
        } else {
            format!("{}+{}", self.modifiers.join("+"), self.key)
        }
    }

    /// The text you would type in `buttons.toml`, such as `up` or `ctrl+alt+t`.
    pub fn to_spec(&self) -> String {
        let key = friendly_key(&self.key);
        if self.modifiers.is_empty() {
            key
        } else {
            let modifiers: Vec<&str> = self
                .modifiers
                .iter()
                .map(|modifier| match modifier.as_str() {
                    "logo" => "super",
                    other => other,
                })
                .collect();
            format!("{}+{key}", modifiers.join("+"))
        }
    }
}

/// One row in the window, and one button in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub label: String,
    pub kind: DraftKind,
    pub text: String,
    pub repeat: bool,
    /// A scan code from `learn`, when this button is not in the built-in list.
    pub extra_scan: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftKind {
    Ignore,
    Key,
    Command,
    Mouse,
}

impl Draft {
    pub fn from_button(button: &Button) -> Self {
        let known_scan = buttons::known(&button.name).map(|item| item.scan());
        let extra_scan = button
            .scans
            .iter()
            .copied()
            .find(|scan| Some(*scan) != known_scan);
        let (kind, text, repeat) = match &button.action {
            Action::Ignore => (DraftKind::Ignore, String::new(), false),
            Action::Key { combo, .. } => (DraftKind::Key, combo.to_spec(), false),
            Action::Command { line, repeat } => (DraftKind::Command, line.clone(), *repeat),
            Action::Mouse(action) => (DraftKind::Mouse, action.spec().to_string(), false),
        };
        Self {
            name: button.name.clone(),
            label: button.label.clone(),
            kind,
            text,
            repeat,
            extra_scan,
        }
    }
}

/// Known buttons first, in remote order, then any extra buttons from the file.
pub fn drafts_from_config(config: &Config) -> Vec<Draft> {
    let mut rows = Vec::new();
    for known in buttons::KNOWN {
        if let Some(button) = config.buttons.iter().find(|item| item.name == known.name) {
            rows.push(Draft::from_button(button));
        } else {
            rows.push(Draft {
                name: known.name.to_string(),
                label: known.what.to_string(),
                kind: DraftKind::Ignore,
                text: String::new(),
                repeat: false,
                extra_scan: None,
            });
        }
    }
    for button in &config.buttons {
        if buttons::known(&button.name).is_none() {
            rows.push(Draft::from_button(button));
        }
    }
    rows
}

/// Write the button list. The text is read back before it replaces the file,
/// so a bad row is refused and the old file stays.
pub fn save_drafts(path: &Path, remote_name: &str, drafts: &[Draft]) -> Result<(), String> {
    let text = render_drafts(remote_name, drafts);
    parse(&text, path)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|err| format!("Could not create {}: {err}", dir.display()))?;
    }
    fs::write(path, text).map_err(|err| format!("Could not write {}: {err}", path.display()))
}

fn render_drafts(remote_name: &str, drafts: &[Draft]) -> String {
    let mut out = String::from(
        "# Button settings for the Vizio remote.\n\
         # Press Save in the window to write this file.\n\
         # You can still edit it by hand.\n\n",
    );
    out.push_str("[remote]\n");
    out.push_str(&format!("name = {}\n", toml_string(remote_name)));
    for draft in drafts {
        out.push('\n');
        out.push_str(&format!("# {}\n", draft.label));
        out.push_str(&format!("[buttons.{}]\n", toml_key(&draft.name)));
        if let Some(scan) = draft.extra_scan {
            out.push_str(&format!("scan = \"{}\"\n", buttons::format_scan(scan)));
        }
        match draft.kind {
            DraftKind::Ignore => out.push_str("ignore = true\n"),
            DraftKind::Key => out.push_str(&format!("key = {}\n", toml_string(draft.text.trim()))),
            DraftKind::Command => {
                out.push_str(&format!("command = {}\n", toml_string(draft.text.trim())));
                if draft.repeat {
                    out.push_str("repeat = true\n");
                }
            }
            DraftKind::Mouse => {
                out.push_str(&format!("mouse = {}\n", toml_string(draft.text.trim())));
            }
        }
    }
    out
}

fn toml_key(name: &str) -> String {
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    if plain {
        name.to_string()
    } else {
        toml_string(name)
    }
}

fn toml_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn friendly_key(key: &str) -> String {
    let name = match key {
        "Return" => "enter",
        "Escape" => "escape",
        "Up" => "up",
        "Down" => "down",
        "Left" => "left",
        "Right" => "right",
        "space" => "space",
        "Tab" => "tab",
        "BackSpace" => "backspace",
        "Delete" => "delete",
        "Home" => "home",
        "End" => "end",
        "Page_Up" => "pageup",
        "Page_Down" => "pagedown",
        "Insert" => "insert",
        "Menu" => "menu",
        "Super_L" => "super",
        "XF86AudioMute" => "mute",
        "XF86AudioRaiseVolume" => "volume_up",
        "XF86AudioLowerVolume" => "volume_down",
        "XF86AudioPlay" => "play",
        "XF86AudioPause" => "pause",
        "XF86AudioNext" => "next",
        "XF86AudioPrev" => "previous",
        "XF86AudioStop" => "stop",
        other => return owned_key(other),
    };
    name.to_string()
}

fn owned_key(key: &str) -> String {
    let number = key
        .strip_prefix('F')
        .and_then(|rest| rest.parse::<u8>().ok());
    if number.is_some_and(|value| (1..=24).contains(&value)) {
        key.to_ascii_lowercase()
    } else if key.chars().count() == 1 {
        key.to_string()
    } else {
        format!("xkb:{key}")
    }
}

/// Where the helper looks for `buttons.toml` when you do not pass `--config`.
pub fn default_config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("VIZIO_REMOTE_CONFIG") {
        return PathBuf::from(path);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [
                dir.join("buttons.toml"),
                dir.join("../buttons.toml"),
                dir.join("../../buttons.toml"),
            ] {
                if candidate.is_file() {
                    return candidate.canonicalize().unwrap_or(candidate);
                }
            }
        }
    }
    user_config_path()
}

pub fn user_config_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config/vizio-remote/buttons.toml")
}

/// Write the built-in button list the first time the helper runs
/// and cannot find a config next to the program.
pub fn write_default_config(path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|err| format!("Could not create {}: {err}", dir.display()))?;
    }
    fs::write(path, include_str!("../buttons.toml"))
        .map_err(|err| format!("Could not write {}: {err}", path.display()))
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

#[derive(Debug, Deserialize)]
struct RawFile {
    #[serde(default)]
    remote: RawRemote,
    #[serde(default)]
    buttons: BTreeMap<String, RawButton>,
}

#[derive(Debug, Default, Deserialize)]
struct RawRemote {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawButton {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    ignore: bool,
    #[serde(default)]
    repeat: bool,
    #[serde(default)]
    scan: Option<String>,
    #[serde(default)]
    mouse: Option<String>,
}

fn parse(text: &str, path: &Path) -> Result<Config, String> {
    let raw: RawFile =
        toml::from_str(text).map_err(|err| format!("{} is not valid: {err}", path.display()))?;
    let remote_name = raw
        .remote
        .name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "XRT".to_string());

    let mut buttons: Vec<Button> = Vec::new();
    let mut by_scan = HashMap::new();
    let mut linux_owners: HashMap<u16, Vec<usize>> = HashMap::new();

    for (name, raw_button) in raw.buttons {
        let known = buttons::known(&name);
        if known.is_none() && raw_button.scan.is_none() {
            return Err(format!(
                "Button \"{name}\" is not one this helper already knows, and it has no scan code. \
                 Run `./remote learn`, press that button, and add scan = \"........\" under [buttons.{name}]."
            ));
        }
        let action = action_for(&name, &raw_button)?;
        let mut scans = Vec::new();
        if let Some(button) = known {
            scans.push(button.scan());
        }
        if let Some(text) = raw_button.scan.as_deref() {
            let scan = buttons::parse_scan(text)?;
            if !scans.contains(&scan) {
                scans.push(scan);
            }
        }
        let index = buttons.len();
        for scan in &scans {
            if let Some(other) = by_scan.insert(*scan, index) {
                return Err(format!(
                    "Scan code {} is used by both \"{}\" and \"{name}\". A code can belong to only one button.",
                    buttons::format_scan(*scan),
                    buttons[other].name
                ));
            }
        }
        if let Some(button) = known {
            let code = button.linux_key();
            if code != 0 && code != 240 {
                linux_owners.entry(code).or_default().push(index);
            }
        }
        buttons.push(Button {
            label: known
                .map(|button| button.what.to_string())
                .unwrap_or_else(|| name.clone()),
            name,
            scans,
            action,
        });
    }

    let by_linux_key = linux_owners
        .into_iter()
        .filter(|(_, owners)| owners.len() == 1)
        .map(|(code, owners)| (code, owners[0]))
        .collect();

    Ok(Config {
        path: path.to_path_buf(),
        remote_name,
        buttons,
        by_scan,
        by_linux_key,
    })
}

fn action_for(name: &str, raw: &RawButton) -> Result<Action, String> {
    let key = raw
        .key
        .as_ref()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty());
    let command = raw
        .command
        .as_ref()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty());
    let mouse = raw
        .mouse
        .as_ref()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty());
    let chosen = [
        key.is_some(),
        command.is_some(),
        mouse.is_some(),
        raw.ignore,
    ]
    .into_iter()
    .filter(|on| *on)
    .count();
    if chosen > 1 {
        return Err(format!(
            "Button \"{name}\" has more than one action. Use only one of key, command, mouse, or ignore = true."
        ));
    }
    if chosen == 0 {
        return Err(format!(
            "Button \"{name}\" has no action. Set key, command, mouse, or ignore = true."
        ));
    }
    if raw.ignore {
        return Ok(Action::Ignore);
    }
    if let Some(line) = command {
        return Ok(Action::Command {
            line: line.to_string(),
            repeat: raw.repeat,
        });
    }
    if let Some(spec) = mouse {
        return Ok(Action::Mouse(parse_mouse(spec)?));
    }
    let spec = key.unwrap();
    let (combo, hold) = parse_key(spec)?;
    Ok(Action::Key { combo, hold })
}

pub fn parse_mouse(spec: &str) -> Result<MouseAction, String> {
    match spec.trim().to_ascii_lowercase().as_str() {
        "up" => Ok(MouseAction::Move { x: 0, y: -1 }),
        "down" => Ok(MouseAction::Move { x: 0, y: 1 }),
        "left" => Ok(MouseAction::Move { x: -1, y: 0 }),
        "right" => Ok(MouseAction::Move { x: 1, y: 0 }),
        "click" | "left_click" | "left-click" => Ok(MouseAction::Click(MouseButton::Left)),
        "right_click" | "right-click" | "rightclick" => Ok(MouseAction::Click(MouseButton::Right)),
        other => Err(format!(
            "\"{other}\" is not a mouse action. Use up, down, left, right, click, or right_click."
        )),
    }
}

fn parse_key(spec: &str) -> Result<(Combo, bool), String> {
    if let Some(raw_name) = spec.strip_prefix("xkb:") {
        let raw_name = raw_name.trim();
        if raw_name.is_empty() {
            return Err("xkb: needs a key name after it, for example xkb:XF86AudioPlay.".into());
        }
        return Ok((
            Combo {
                modifiers: Vec::new(),
                key: raw_name.to_string(),
            },
            true,
        ));
    }

    let parts: Vec<&str> = spec
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(format!(
            "\"{spec}\" is not a key. Try \"enter\", \"up\", or \"ctrl+alt+t\"."
        ));
    }
    let (key_part, modifier_parts) = parts.split_last().unwrap();
    let key = key_name(key_part)?;
    let mut modifiers = Vec::new();
    for part in modifier_parts {
        modifiers.push(modifier_name(part)?);
    }
    let hold = modifiers.is_empty();
    Ok((Combo { modifiers, key }, hold))
}

fn modifier_name(part: &str) -> Result<String, String> {
    let name = match part.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => "ctrl",
        "shift" => "shift",
        "alt" => "alt",
        "altgr" => "altgr",
        "super" | "win" | "meta" | "logo" => "logo",
        other => {
            return Err(format!(
                "\"{other}\" is not a modifier. Use ctrl, shift, alt, or super."
            ))
        }
    };
    Ok(name.to_string())
}

fn key_name(part: &str) -> Result<String, String> {
    if part.chars().count() == 1 {
        let ch = part.chars().next().unwrap();
        if ch.is_ascii_alphanumeric() {
            return Ok(part.to_string());
        }
    }
    let name = match part.to_ascii_lowercase().as_str() {
        "enter" | "return" => "Return",
        "esc" | "escape" => "Escape",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "space" => "space",
        "tab" => "Tab",
        "backspace" => "BackSpace",
        "delete" | "del" => "Delete",
        "home" => "Home",
        "end" => "End",
        "pageup" | "page_up" => "Page_Up",
        "pagedown" | "page_down" => "Page_Down",
        "insert" => "Insert",
        "menu" => "Menu",
        "super" | "win" | "meta" => "Super_L",
        "mute" => "XF86AudioMute",
        "volume_up" => "XF86AudioRaiseVolume",
        "volume_down" => "XF86AudioLowerVolume",
        "play" | "playpause" => "XF86AudioPlay",
        "pause" => "XF86AudioPause",
        "next" => "XF86AudioNext",
        "previous" | "prev" => "XF86AudioPrev",
        "stop" => "XF86AudioStop",
        other if function_key(other).is_some() => return Ok(function_key(other).unwrap()),
        other => {
            return Err(format!(
                "\"{other}\" is not a key this helper knows. Try enter, escape, up, f5, or xkb:NAME for anything else."
            ))
        }
    };
    Ok(name.to_string())
}

fn function_key(name: &str) -> Option<String> {
    let number = name.strip_prefix('f')?.parse::<u8>().ok()?;
    if (1..=24).contains(&number) {
        Some(format!("F{number}"))
    } else {
        None
    }
}

/// Buttons from the XRT281 table that the file does not mention.
pub fn missing_known(config: &Config) -> Vec<&'static KnownButton> {
    let present: BTreeSet<&str> = config
        .buttons
        .iter()
        .map(|button| button.name.as_str())
        .collect();
    buttons::KNOWN
        .iter()
        .filter(|button| !present.contains(button.name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str) -> Config {
        parse(text, Path::new("buttons.toml")).unwrap()
    }

    #[test]
    fn shipped_file_covers_every_known_button() {
        let text = include_str!("../buttons.toml");
        let config = parse(text, Path::new("buttons.toml")).unwrap();
        assert!(missing_known(&config).is_empty());
        assert_eq!(config.remote_name, "XRT");
        assert!(matches!(
            config.button("power").unwrap().action,
            Action::Ignore
        ));
        assert!(matches!(
            config.button("volume_up").unwrap().action,
            Action::Command { repeat: true, .. }
        ));
        assert_eq!(
            config
                .by_scan(buttons::known("up").unwrap().scan())
                .unwrap()
                .name,
            "up"
        );
        assert_eq!(buttons::known("spotify").unwrap().scan(), 0x0007_0092);
        match &config.button("spotify").unwrap().action {
            Action::Command {
                line,
                repeat: false,
            } => {
                assert!(line.contains("open.spotify.com"), "{line}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn shortcut_is_a_tap_and_arrow_is_held() {
        let config = load(
            r#"
            [buttons.up]
            key = "up"
            [buttons.terminal]
            scan = "000c0001"
            key = "ctrl+alt+t"
            "#,
        );
        match &config.button("up").unwrap().action {
            Action::Key { hold: true, combo } => assert_eq!(combo.key, "Up"),
            other => panic!("unexpected {other:?}"),
        }
        match &config.button("terminal").unwrap().action {
            Action::Key { hold: false, combo } => {
                assert_eq!(combo.modifiers, vec!["ctrl", "alt"]);
                assert_eq!(combo.key, "t");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn two_actions_are_rejected() {
        let err = parse(
            "[buttons.ok]\nkey = \"enter\"\nignore = true\n",
            Path::new("buttons.toml"),
        )
        .unwrap_err();
        assert!(err.contains("more than one action"), "{err}");
    }

    #[test]
    fn saving_and_loading_keeps_each_action() {
        let original = parse(include_str!("../buttons.toml"), Path::new("buttons.toml")).unwrap();
        let drafts = drafts_from_config(&original);
        let rendered = render_drafts(&original.remote_name, &drafts);
        let loaded = parse(&rendered, Path::new("buttons.toml")).unwrap();
        for button in &original.buttons {
            let again = loaded
                .buttons
                .iter()
                .find(|item| item.name == button.name)
                .unwrap_or_else(|| panic!("missing {}", button.name));
            assert_eq!(button.action, again.action, "{}", button.name);
        }
    }

    #[test]
    fn mouse_actions_round_trip() {
        let config = load(
            r#"
            [buttons.up]
            mouse = "up"
            [buttons.ok]
            mouse = "click"
            [buttons.star]
            mouse = "right_click"
            "#,
        );
        assert_eq!(
            config.button("up").unwrap().action,
            Action::Mouse(MouseAction::Move { x: 0, y: -1 })
        );
        assert_eq!(
            config.button("ok").unwrap().action,
            Action::Mouse(MouseAction::Click(MouseButton::Left))
        );
        let drafts = drafts_from_config(&config);
        let loaded = parse(
            &render_drafts(&config.remote_name, &drafts),
            Path::new("buttons.toml"),
        )
        .unwrap();
        assert_eq!(
            loaded.button("star").unwrap().action,
            config.button("star").unwrap().action
        );
    }

    #[test]
    fn unknown_name_needs_a_scan_code() {
        let err = parse(
            "[buttons.extra]\nignore = true\n",
            Path::new("buttons.toml"),
        )
        .unwrap_err();
        assert!(err.contains("scan"), "{err}");
    }
}
