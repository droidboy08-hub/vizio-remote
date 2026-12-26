//! Turns a button press into a key or a command.
//!
//! Keys are typed with `wtype`, which talks to Wayland. That is what Omarchy
//! uses, so no extra driver is required. Commands are started and not waited
//! on, so a slow program cannot block the next button.

use std::process::{Command, Stdio};
use std::thread;

use crate::config::{Action, Combo, MouseAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Press,
    Repeat,
    Release,
}

/// What the listener should do for one event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Nothing,
    Tap(Combo),
    Down(String),
    Up(String),
    Run(String),
    /// Direction is -1, 0, or 1. The listener turns that into pixels.
    Nudge {
        x: i32,
        y: i32,
    },
    MouseDown(u32),
    MouseUp(u32),
}

pub fn job(action: &Action, step: Step) -> Job {
    match (action, step) {
        (Action::Ignore, _) => Job::Nothing,
        (Action::Key { hold: true, combo }, Step::Press) => Job::Down(combo.key.clone()),
        (Action::Key { hold: true, combo }, Step::Release) => Job::Up(combo.key.clone()),
        (Action::Key { hold: false, combo }, Step::Press) => Job::Tap(combo.clone()),
        (Action::Key { .. }, _) => Job::Nothing,
        (Action::Command { line, .. }, Step::Press) => Job::Run(line.clone()),
        (Action::Command { line, repeat: true }, Step::Repeat) => Job::Run(line.clone()),
        (Action::Command { .. }, _) => Job::Nothing,
        (Action::Mouse(MouseAction::Move { x, y }), Step::Press | Step::Repeat) => {
            Job::Nudge { x: *x, y: *y }
        }
        (Action::Mouse(MouseAction::Move { .. }), Step::Release) => Job::Nothing,
        (Action::Mouse(MouseAction::Click(button)), Step::Press) => Job::MouseDown(button.code()),
        (Action::Mouse(MouseAction::Click(button)), Step::Release) => Job::MouseUp(button.code()),
        (Action::Mouse(MouseAction::Click(_)), Step::Repeat) => Job::Nothing,
    }
}

/// Replace `{config}` with the real path of the button file.
pub fn fill_command(line: &str, config_path: &str) -> String {
    line.replace("{config}", config_path)
}

pub fn perform(job: &Job, config_path: &str) -> Result<(), String> {
    match job {
        Job::Nothing => Ok(()),
        Job::Tap(combo) => tap(combo),
        Job::Down(key) => key_event("-P", key),
        Job::Up(key) => key_event("-p", key),
        Job::Run(line) => run_command(&fill_command(line, config_path)),
        // The listener sends these through the virtual mouse. Reaching here
        // means a caller forgot to do that.
        Job::Nudge { .. } | Job::MouseDown(_) | Job::MouseUp(_) => {
            Err("The cursor action was not sent.".to_string())
        }
    }
}

fn tap(combo: &Combo) -> Result<(), String> {
    let mut command = Command::new("wtype");
    for modifier in &combo.modifiers {
        command.arg("-M").arg(modifier);
    }
    command.arg("-k").arg(&combo.key);
    run_wtype(command)
}

fn key_event(flag: &str, key: &str) -> Result<(), String> {
    let mut command = Command::new("wtype");
    command.arg(flag).arg(key);
    run_wtype(command)
}

fn run_wtype(mut command: Command) -> Result<(), String> {
    command.stdin(Stdio::null());
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("wtype failed ({status}). The key was not typed.")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(
            "wtype is not installed, so key actions cannot be typed. Install it with: sudo pacman -S wtype"
                .to_string(),
        ),
        Err(err) => Err(format!("Could not run wtype: {err}")),
    }
}

fn run_command(line: &str) -> Result<(), String> {
    let mut child = Command::new("sh");
    child.arg("-c").arg(line);
    child.stdin(Stdio::null());
    match child.spawn() {
        Ok(mut child) => {
            // Wait in the background so the helper stays ready for the next button,
            // and so the command does not stay behind as a zombie.
            thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        }
        Err(err) => Err(format!("Could not run the command: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hold_up() -> Action {
        Action::Key {
            combo: Combo {
                modifiers: Vec::new(),
                key: "Up".into(),
            },
            hold: true,
        }
    }

    #[test]
    fn holding_a_key_presses_and_releases() {
        assert!(matches!(job(&hold_up(), Step::Press), Job::Down(key) if key == "Up"));
        assert!(matches!(job(&hold_up(), Step::Repeat), Job::Nothing));
        assert!(matches!(job(&hold_up(), Step::Release), Job::Up(key) if key == "Up"));
    }

    #[test]
    fn repeat_is_opt_in_for_commands() {
        let once = Action::Command {
            line: "echo hi".into(),
            repeat: false,
        };
        let held = Action::Command {
            line: "echo hi".into(),
            repeat: true,
        };
        assert!(matches!(job(&once, Step::Press), Job::Run(_)));
        assert!(matches!(job(&once, Step::Repeat), Job::Nothing));
        assert!(matches!(job(&held, Step::Repeat), Job::Run(_)));
        assert!(matches!(job(&held, Step::Release), Job::Nothing));
    }

    #[test]
    fn holding_a_direction_keeps_nudging_until_release() {
        let up = Action::Mouse(crate::config::MouseAction::Move { x: 0, y: -1 });
        assert!(matches!(job(&up, Step::Press), Job::Nudge { x: 0, y: -1 }));
        assert!(matches!(job(&up, Step::Repeat), Job::Nudge { x: 0, y: -1 }));
        assert!(matches!(job(&up, Step::Release), Job::Nothing));
    }

    #[test]
    fn a_click_is_held_down_and_then_released() {
        let click = Action::Mouse(crate::config::MouseAction::Click(
            crate::config::MouseButton::Left,
        ));
        assert!(matches!(job(&click, Step::Press), Job::MouseDown(code) if code == 0x110));
        assert!(matches!(job(&click, Step::Repeat), Job::Nothing));
        assert!(matches!(job(&click, Step::Release), Job::MouseUp(code) if code == 0x110));
    }

    #[test]
    fn config_token_is_replaced() {
        assert_eq!(
            fill_command("xdg-open {config}", "/tmp/buttons.toml"),
            "xdg-open /tmp/buttons.toml"
        );
    }
}
