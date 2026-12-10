//! PTZ (pan/tilt/zoom) control over DVRIP. One logged-in session per open panel; the
//! DVR keeps moving until it receives the release, so releasing must never be lost.
use crate::dvrip::Session;
use crate::theme;
use eframe::egui;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

/// (command name used by the DVR, label)
type Action = (&'static str, &'static str);

const PAD: [[Option<Action>; 3]; 3] = [
    [Some(("DirectionLeftUp", "NW")), Some(("DirectionUp", "N")), Some(("DirectionRightUp", "NE"))],
    [Some(("DirectionLeft", "W")), None, Some(("DirectionRight", "E"))],
    [Some(("DirectionLeftDown", "SW")), Some(("DirectionDown", "S")), Some(("DirectionRightDown", "SE"))],
];

const LENS: [(&str, Action, Action); 3] = [
    ("Zoom", ("ZoomWide", "-"), ("ZoomTile", "+")),
    ("Focus", ("FocusNear", "-"), ("FocusFar", "+")),
    ("Iris", ("IrisSmall", "-"), ("IrisLarge", "+")),
];

/// Screen angle (radians, 0 = pointing right, y down) for a compass label.
fn compass(label: &str) -> Option<f32> {
    let quarter = std::f32::consts::FRAC_PI_4;
    let steps = match label {
        "E" => 0.0,
        "SE" => 1.0,
        "S" => 2.0,
        "SW" => 3.0,
        "W" => 4.0,
        "NW" => 5.0,
        "N" => 6.0,
        "NE" => 7.0,
        _ => return None,
    };
    Some(steps * quarter)
}

enum Order {
    Start(&'static str),
    Stop(&'static str),
    Preset(&'static str, i32),
}

pub struct Ptz {
    ip: Ipv4Addr,
    channel: u32,
    orders: Sender<Order>,
    /// Last message from the worker (errors).
    note: Arc<Mutex<Option<String>>>,
    step: Arc<Mutex<u8>>,
    held: Option<&'static str>,
    preset: i32,
}

impl Ptz {
    pub fn open(ip: Ipv4Addr, channel: u32, user: String, pass: String, ctx: egui::Context) -> Self {
        let (orders, inbox) = mpsc::channel();
        let note = Arc::new(Mutex::new(None));
        let step = Arc::new(Mutex::new(4u8));
        let (worker_note, worker_step) = (note.clone(), step.clone());
        std::thread::spawn(move || {
            let report = |text: String| {
                *worker_note.lock().unwrap() = Some(text);
                ctx.request_repaint();
            };
            let mut session = match Session::login(SocketAddr::from((ip, 34567)), &user, &pass) {
                Ok(s) => s,
                Err(e) => return report(e.to_string()),
            };
            for order in inbox {
                let step = *worker_step.lock().unwrap();
                let result = match order {
                    Order::Start(command) => session.ptz(channel, command, step, -1),
                    Order::Stop(command) => session.ptz(channel, command, step, 65535),
                    Order::Preset(command, number) => session.ptz(channel, command, step, number),
                };
                if let Err(e) = result {
                    report(e.to_string());
                }
            }
        });
        Self { ip, channel, orders, note, step, held: None, preset: 1 }
    }

    pub fn camera(&self) -> (Ipv4Addr, u32) {
        (self.ip, self.channel)
    }

    /// Press-and-hold button: starts on press, releases when the button is let go.
    fn hold(&mut self, ui: &mut egui::Ui, action: Action, size: egui::Vec2) {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let down = response.is_pointer_button_down_on();
        let fill = if down { theme::LIME } else { theme::WHITE };
        ui.painter().rect(rect.shrink(1.0), 0.0, fill, egui::Stroke::new(2.0, theme::INK), egui::StrokeKind::Inside);
        match compass(action.1) {
            // Direction arrows are drawn as triangles: no font needed.
            Some(angle) => {
                let (c, (sin, cos)) = (rect.center(), angle.sin_cos());
                let at = |x: f32, y: f32| c + egui::vec2(x * cos - y * sin, x * sin + y * cos);
                let points = vec![at(7.0, 0.0), at(-5.0, -6.0), at(-5.0, 6.0)];
                ui.painter().add(egui::Shape::convex_polygon(points, theme::INK, egui::Stroke::NONE));
            }
            None => {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, action.1, theme::display(16.0), theme::INK);
            }
        }
        if down && self.held.is_none() {
            self.held = Some(action.0);
            let _ = self.orders.send(Order::Start(action.0));
        } else if !down && self.held == Some(action.0) {
            self.held = None;
            let _ = self.orders.send(Order::Stop(action.0));
        }
    }

    /// Draws the panel; returns false when the user closed it. Returns the latest error.
    pub fn ui(&mut self, ctx: &egui::Context, title: &str) -> (bool, Option<String>) {
        let mut open = true;
        egui::Window::new(format!("PTZ: {title}")).open(&mut open).collapsible(false)
            .resizable(false).show(ctx, |ui| {
                let size = egui::vec2(40.0, 34.0);
                egui::Grid::new("pad").spacing([2.0, 2.0]).show(ui, |ui| {
                    for row in PAD {
                        for cell in row {
                            match cell {
                                Some(action) => self.hold(ui, action, size),
                                None => {
                                    ui.allocate_exact_size(size, egui::Sense::hover());
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(4.0);
                egui::Grid::new("lens").spacing([6.0, 2.0]).show(ui, |ui| {
                    for (name, minus, plus) in LENS {
                        ui.label(name);
                        self.hold(ui, minus, egui::vec2(40.0, 28.0));
                        self.hold(ui, plus, egui::vec2(40.0, 28.0));
                        ui.end_row();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(t!("Kecepatan", "Speed"));
                    let mut step = *self.step.lock().unwrap();
                    if ui.add(egui::Slider::new(&mut step, 1..=8)).changed() {
                        *self.step.lock().unwrap() = step;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Preset");
                    ui.add(egui::DragValue::new(&mut self.preset).range(1..=255));
                    if ui.button(t!("Ke posisi", "Go")).clicked() {
                        let _ = self.orders.send(Order::Preset("GotoPreset", self.preset));
                    }
                    if ui.button(t!("Simpan posisi", "Save")).clicked() {
                        let _ = self.orders.send(Order::Preset("SetPreset", self.preset));
                    }
                });
                ui.small(t!("Hanya untuk kamera PTZ. Belum diuji pada perangkat asli.", "PTZ cameras only. Not yet tested on real hardware."));
            });
        (open, self.note.lock().unwrap().take())
    }
}

impl Drop for Ptz {
    fn drop(&mut self) {
        // Never leave the camera moving when the panel closes.
        if let Some(command) = self.held.take() {
            let _ = self.orders.send(Order::Stop(command));
        }
    }
}
