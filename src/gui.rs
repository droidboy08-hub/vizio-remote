//! The window. Each row is one button on the remote.
//!
//! Save writes `buttons.toml`. The helper, started from this window, reads
//! that file. Closing the window stops the helper.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;

use crate::config::{self, Draft, DraftKind};

struct Live {
    status: String,
    last: String,
    notice: String,
    running: bool,
}

pub fn start(config_path: &Path) -> Result<(), String> {
    if !config_path.exists() {
        config::write_default_config(config_path)?;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Vizio remote")
            .with_inner_size([760.0, 720.0]),
        ..Default::default()
    };
    let path = config_path.to_path_buf();
    eframe::run_native(
        "Vizio remote",
        options,
        Box::new(move |cc| {
            style(cc);
            Ok(Box::new(Window::open(path)))
        }),
    )
    .map_err(|err| err.to_string())
}

fn style(cc: &eframe::CreationContext<'_>) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        cc.egui_ctx.style_mut_of(theme, |style| {
            style
                .text_styles
                .insert(egui::TextStyle::Small, egui::FontId::proportional(14.0));
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(18.0));
            style
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(18.0));
            style
                .text_styles
                .insert(egui::TextStyle::Heading, egui::FontId::proportional(26.0));
        });
    }
    cc.egui_ctx.set_visuals(egui::Visuals::dark());
}

struct Window {
    path: PathBuf,
    remote_name: String,
    rows: Vec<Draft>,
    dirty: bool,
    message: String,
    live: Arc<Mutex<Live>>,
    child: Option<Child>,
}

impl Window {
    fn open(path: PathBuf) -> Self {
        let (remote_name, rows, message) = match config::Config::load(&path) {
            Ok(config) => (
                config.remote_name.clone(),
                config::drafts_from_config(&config),
                String::new(),
            ),
            Err(err) => ("XRT".to_string(), Vec::new(), err),
        };
        let mut window = Self {
            path,
            remote_name,
            rows,
            dirty: false,
            message,
            live: Arc::new(Mutex::new(Live {
                status: "Not running.".to_string(),
                last: String::new(),
                notice: String::new(),
                running: false,
            })),
            child: None,
        };
        window.start_helper();
        window
    }

    fn start_helper(&mut self) {
        if self.child.is_some() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            self.message = "Could not find this program to start the helper.".to_string();
            return;
        };
        match Command::new(exe)
            .arg("--config")
            .arg(&self.path)
            .arg("run")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(mut child) => {
                let stdout = child.stdout.take();
                let stderr = child.stderr.take();
                watch(stdout, Arc::clone(&self.live), false);
                watch(stderr, Arc::clone(&self.live), true);
                {
                    let mut live = self.live.lock().expect("status lock");
                    live.running = true;
                    live.status = "Starting…".to_string();
                    live.notice.clear();
                }
                self.child = Some(child);
            }
            Err(err) => self.message = format!("Could not start the helper: {err}"),
        }
    }

    fn stop_helper(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let mut live = self.live.lock().expect("status lock");
        live.running = false;
        live.status = "Stopped.".to_string();
    }

    fn save(&mut self) {
        match config::save_drafts(&self.path, &self.remote_name, &self.rows) {
            Ok(()) => {
                self.dirty = false;
                self.message = "Saved.".to_string();
            }
            Err(err) => self.message = err,
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.stop_helper();
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        self.poll_child();
        let (status, last, notice, running) = {
            let live = self.live.lock().expect("status lock");
            (
                live.status.clone(),
                live.last.clone(),
                live.notice.clone(),
                live.running,
            )
        };

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Vizio remote");
            ui.label(status);
            if !last.is_empty() {
                ui.label(format!("Last press: {last}"));
            }
            if !notice.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(240, 180, 80), &notice);
            }
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    self.save();
                }
                if running {
                    if ui.button("Stop").clicked() {
                        self.stop_helper();
                    }
                } else if ui.button("Start").clicked() {
                    self.start_helper();
                }
                if self.dirty {
                    ui.label("Not saved yet.");
                }
            });
            ui.add_space(8.0);
            ui.separator();

            egui::ScrollArea::vertical().show(ui, |ui| {
                for row in &mut self.rows {
                    let highlight = !last.is_empty() && row.label == last;
                    let fill = if highlight {
                        egui::Color32::from_rgb(28, 72, 52)
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    egui::Frame::new()
                        .fill(fill)
                        .inner_margin(6)
                        .show(ui, |ui| {
                            draw_row(ui, row, &mut self.dirty);
                        });
                }
            });
        });
    }
}

fn draw_row(ui: &mut egui::Ui, row: &mut Draft, dirty: &mut bool) {
    ui.horizontal(|ui| {
        ui.add_sized([150.0, 24.0], egui::Label::new(&row.label));
        let mut kind = row.kind;
        egui::ComboBox::from_id_salt(&row.name)
            .selected_text(kind_label(kind))
            .width(200.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut kind, DraftKind::Ignore, "Do nothing");
                ui.selectable_value(&mut kind, DraftKind::Key, "Type a key");
                ui.selectable_value(&mut kind, DraftKind::Command, "Run a command");
                ui.selectable_value(&mut kind, DraftKind::Mouse, "Move the mouse");
            });
        if kind != row.kind {
            row.kind = kind;
            if kind == DraftKind::Mouse && config::parse_mouse(&row.text).is_err() {
                row.text = match row.name.as_str() {
                    "up" | "down" | "left" | "right" => row.name.clone(),
                    _ => "click".to_string(),
                };
            }
            *dirty = true;
        }
        if kind == DraftKind::Command && ui.checkbox(&mut row.repeat, "While held").changed() {
            *dirty = true;
        }
        if kind == DraftKind::Mouse {
            draw_mouse_choice(ui, row, dirty);
        }
    });
    if matches!(row.kind, DraftKind::Key | DraftKind::Command) {
        let hint = if row.kind == DraftKind::Key {
            "enter, up, ctrl+alt+t"
        } else {
            "xdg-open https://…"
        };
        let response = ui.add(
            egui::TextEdit::singleline(&mut row.text)
                .hint_text(hint)
                .desired_width(ui.available_width()),
        );
        if response.changed() {
            *dirty = true;
        }
    }
}

fn draw_mouse_choice(ui: &mut egui::Ui, row: &mut Draft, dirty: &mut bool) {
    let choices = [
        ("up", "Up"),
        ("down", "Down"),
        ("left", "Left"),
        ("right", "Right"),
        ("click", "Left click"),
        ("right_click", "Right click"),
    ];
    let mut choice = if choices.iter().any(|(value, _)| *value == row.text) {
        row.text.clone()
    } else {
        "click".to_string()
    };
    egui::ComboBox::from_id_salt(format!("mouse-{}", row.name))
        .selected_text(mouse_label(&choice))
        .width(150.0)
        .show_ui(ui, |ui| {
            for (value, label) in choices {
                ui.selectable_value(&mut choice, value.to_string(), label);
            }
        });
    if choice != row.text {
        row.text = choice;
        *dirty = true;
    }
}

fn mouse_label(value: &str) -> &'static str {
    match value {
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "right_click" => "Right click",
        _ => "Left click",
    }
}

fn kind_label(kind: DraftKind) -> &'static str {
    match kind {
        DraftKind::Ignore => "Do nothing",
        DraftKind::Key => "Type a key",
        DraftKind::Command => "Run a command",
        DraftKind::Mouse => "Move the mouse",
    }
}

fn watch(stream: Option<impl Read + Send + 'static>, live: Arc<Mutex<Live>>, errors: bool) {
    let Some(stream) = stream else {
        return;
    };
    std::thread::spawn(move || {
        let reader = BufReader::new(stream);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let mut live = live.lock().expect("status lock");
            if errors {
                if !live.notice.is_empty() {
                    live.notice.push('\n');
                }
                live.notice.push_str(&line);
            } else if let Some((label, _)) = line.split_once("  →  ") {
                live.last = label.trim().to_string();
            } else if line.starts_with("Remote:") {
                live.notice.clear();
                live.status = line;
            } else {
                live.status = line;
            }
        }
    });
}

impl Window {
    fn poll_child(&mut self) {
        let finished = self
            .child
            .as_mut()
            .and_then(|child| child.try_wait().ok())
            .flatten()
            .is_some();
        if finished {
            self.child = None;
            let mut live = self.live.lock().expect("status lock");
            live.running = false;
            if live.status == "Starting…" {
                live.status = "The helper stopped.".to_string();
            }
        }
    }
}
