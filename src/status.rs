//! Pemantau online/offline: coba sambung ke port DVR secara berkala di latar belakang.
use eframe::egui;
use std::collections::HashMap;
use std::net::{Ipv4Addr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct State {
    targets: Vec<Ipv4Addr>,
    online: HashMap<Ipv4Addr, bool>,
}

#[derive(Default)]
pub struct Monitor(Arc<Mutex<State>>);

impl Monitor {
    pub fn start(ctx: egui::Context) -> Self {
        let monitor = Self::default();
        let state = Arc::downgrade(&monitor.0);
        std::thread::spawn(move || {
            let mut waited = 15;
            let mut known = 0;
            // Berhenti sendiri saat Monitor dibuang.
            while let Some(state) = state.upgrade() {
                let targets = state.lock().unwrap().targets.clone();
                if waited >= 15 || targets.len() != known {
                    (waited, known) = (0, targets.len());
                    for ip in targets {
                        let up = TcpStream::connect_timeout(&(ip, 34567).into(), Duration::from_millis(700)).is_ok();
                        if state.lock().unwrap().online.insert(ip, up) != Some(up) {
                            ctx.request_repaint();
                        }
                    }
                }
                drop(state);
                std::thread::sleep(Duration::from_secs(1));
                waited += 1;
            }
        });
        monitor
    }

    pub fn watch(&self, targets: impl Iterator<Item = Ipv4Addr>) {
        self.0.lock().unwrap().targets = targets.collect();
    }

    /// None = belum dicek.
    pub fn online(&self, ip: Ipv4Addr) -> Option<bool> {
        self.0.lock().unwrap().online.get(&ip).copied()
    }
}
