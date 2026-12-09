//! Angka untuk bar bawah, hanya milik Peeping: video yang diterima, CPU dan RAM beserta ffmpeg.
use eframe::egui;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Default, Clone, Copy)]
pub struct Sample {
    /// Byte video per detik.
    pub down: f64,
    /// Persen dari seluruh core.
    pub cpu: f32,
    pub ram: u64,
    pub ffmpeg: usize,
}

static VIDEO: AtomicU64 = AtomicU64::new(0);

/// Catat byte video yang diterima dari DVR.
pub fn received(bytes: u64) {
    VIDEO.fetch_add(bytes, Ordering::Relaxed);
}

#[derive(Default)]
pub struct Telemetry(Arc<Mutex<Sample>>);

pub fn speed(bytes: f64) -> String {
    let bits = bytes * 8.0;
    match bits {
        b if b >= 1e6 => format!("{:.1} Mbps", b / 1e6),
        b => format!("{:.0} kbps", b / 1e3),
    }
}

impl Telemetry {
    pub fn start(ctx: egui::Context) -> Self {
        let telemetry = Self::default();
        let shared = Arc::downgrade(&telemetry.0);
        std::thread::spawn(move || {
            let me = Pid::from_u32(std::process::id());
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
            // Sistem yang tidak menyediakan angka ini cukup menampilkan nol.
            let Ok(mut system) = System::new() else { return };
            let mut total = VIDEO.load(Ordering::Relaxed);
            let mut last = Instant::now();
            // Berhenti sendiri saat Telemetry dibuang.
            while shared.strong_count() > 0 {
                std::thread::sleep(Duration::from_secs(2));
                let kind = ProcessRefreshKind::nothing().with_cpu().with_memory();
                system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
                let seconds = last.elapsed().as_secs_f64();
                last = Instant::now();
                let mut sample = Sample::default();
                let now = VIDEO.load(Ordering::Relaxed);
                sample.down = (now - total) as f64 / seconds;
                total = now;
                for (pid, process) in system.processes() {
                    let child = process.parent() == Some(me);
                    if *pid == me || child {
                        sample.cpu += process.cpu_usage() / cores;
                        sample.ram += process.memory();
                        sample.ffmpeg += child as usize;
                    }
                }
                let Some(shared) = shared.upgrade() else { break };
                *shared.lock().unwrap() = sample;
                ctx.request_repaint();
            }
        });
        telemetry
    }

    pub fn sample(&self) -> Sample {
        *self.0.lock().unwrap()
    }
}
