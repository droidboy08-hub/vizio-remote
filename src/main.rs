//! Vizio remote helper.
//!
//! The remote is paired to this computer over Bluetooth and shows up as a
//! keyboard. This program reads each button and does what `buttons.toml` says.
//!
//! Start here if you are reading the code:
//!   main.rs      the commands: the window, run, learn, devices, check
//!   gui.rs       the window where you change a button
//!   buttons.rs   the button names and the codes the XRT281 remote sends
//!   config.rs    how buttons.toml is read and saved
//!   listen.rs    waiting for a press
//!   act.rs       typing a key, or running a command
//!   pointer.rs   the cursor the direction pad moves

mod act;
mod buttons;
mod config;
mod gui;
mod listen;
mod pointer;

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    match real_main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(1)
        }
    }
}

fn real_main() -> Result<(), String> {
    let (config_path, command) = arguments()?;
    match command.as_str() {
        "help" => {
            print_help();
            Ok(())
        }
        "devices" => devices(&config_path),
        "check" => check(&config_path),
        "learn" => listen::run(&config_path, listen::Mode::Learn),
        "run" => listen::run(&config_path, listen::Mode::Run),
        "gui" => gui::start(&config_path),
        other => Err(format!("Unknown command \"{other}\". Try:  ./remote help")),
    }
}

fn arguments() -> Result<(PathBuf, String), String> {
    let mut config: Option<PathBuf> = None;
    let mut command: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" | "help" => command = Some("help".to_string()),
            "--config" | "-c" => {
                let path = args
                    .next()
                    .ok_or_else(|| " --config needs a path to a buttons.toml file.".to_string())?;
                config = Some(PathBuf::from(path));
            }
            other if other.starts_with('-') => {
                return Err(format!("Unknown option \"{other}\". Try:  ./remote help"));
            }
            other if command.is_none() => command = Some(other.to_string()),
            other => return Err(format!("Unexpected extra word \"{other}\".")),
        }
    }
    Ok((
        config.unwrap_or_else(config::default_config_path),
        command.unwrap_or_else(|| "gui".to_string()),
    ))
}

fn print_help() {
    println!(
        "\
Vizio remote helper

Use the paired Vizio remote as a controller for this computer.
Every button is set in buttons.toml. You do not need to change the program.

  ./remote              open the window
  ./remote run          start the helper without a window
  ./remote learn        press buttons and see their names
  ./remote devices      show whether the remote is connected
  ./remote check        show what each button will do
  ./remote help

  ./remote --config path/to/buttons.toml run

The first time you use it, allow the program to read the remote:

  sudo ./scripts/allow-remote.sh
"
    );
}

fn devices(config_path: &std::path::Path) -> Result<(), String> {
    let filter = remote_filter(config_path);
    println!("Looking for a device whose name contains \"{filter}\".");
    println!();
    let found = listen::matching_devices(&filter);
    if found.is_empty() {
        println!("No matching remote is connected. Press a button on it to wake it.");
        return Ok(());
    }
    let mut problem = None;
    for device in &found {
        let address = if device.address.is_empty() {
            String::new()
        } else {
            format!("  {}", device.address)
        };
        match listen::access(device) {
            Ok(()) => println!(
                "  {}  ({}){address}  ready",
                device.name,
                device.path.display()
            ),
            Err(err) => {
                println!(
                    "  {}  ({}){address}  connected, not allowed to read it",
                    device.name,
                    device.path.display()
                );
                problem = Some(err);
            }
        }
    }
    if let Some(err) = problem {
        println!();
        return Err(err);
    }
    Ok(())
}

fn check(config_path: &std::path::Path) -> Result<(), String> {
    if !config_path.exists() {
        return Err(format!(
            "No button file at {}. Run `./remote` once to create one, or pass --config.",
            config_path.display()
        ));
    }
    let config = config::Config::load(config_path)?;
    println!("Config: {}", config.path.display());
    println!("Remote name contains: {}", config.remote_name);
    println!();
    let config_path_text = config.path.display().to_string();
    for button in &config.buttons {
        println!(
            "  {:<14} {}",
            button.name,
            describe_for_check(&button.action, &config_path_text)
        );
    }
    let missing = config::missing_known(&config);
    if !missing.is_empty() {
        println!();
        println!("These buttons are not in the file, so they do nothing:");
        for button in missing {
            println!("  {} ({})", button.name, button.what);
        }
    }
    println!();
    let found = listen::matching_devices(&config.remote_name);
    if found.is_empty() {
        println!("The remote is not connected right now.");
    } else {
        for device in &found {
            match listen::access(device) {
                Ok(()) => println!("{} is connected and readable.", device.name),
                Err(err) => return Err(err),
            }
        }
    }
    Ok(())
}

fn describe_for_check(action: &config::Action, config_path: &str) -> String {
    match action {
        config::Action::Command { line, repeat } => {
            let line = act::fill_command(line, config_path);
            if *repeat {
                format!("run while held: {line}")
            } else {
                format!("run: {line}")
            }
        }
        other => other.describe(),
    }
}

fn remote_filter(config_path: &std::path::Path) -> String {
    if config_path.exists() {
        if let Ok(config) = config::Config::load(config_path) {
            return config.remote_name;
        }
    }
    "XRT".to_string()
}
