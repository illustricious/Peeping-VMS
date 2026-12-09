//! Kesehatan DVR: harddisk, rekaman, sinyal kamera, dan jam.
//! Data yang tidak bisa dibaca dilaporkan sebagai peringatan, bukan dianggap sehat.
use crate::{config::Config, dvrip::Session, theme};
use chrono::{Duration, NaiveDateTime};
use eframe::egui;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

const EVERY: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const TIME: &str = "%Y-%m-%d %H:%M:%S";

#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub enum Level {
    Ok,
    Warn,
    Bad,
}

#[derive(Debug)]
pub struct Item {
    pub level: Level,
    pub channel: Option<u32>,
    pub text: String,
}

fn item(level: Level, channel: Option<u32>, text: impl Into<String>) -> Item {
    Item { level, channel, text: text.into() }
}

fn hex(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| u64::from_str_radix(v.as_str()?.trim_start_matches("0x"), 16).ok())
}

fn time(v: &Value) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(v.as_str()?, TIME).ok()
}

/// `overwrite`: None bila pengaturannya tidak terbaca.
fn disks(info: &Value, overwrite: Option<bool>, now: NaiveDateTime) -> Vec<Item> {
    let Some(list) = info.as_array() else {
        return vec![item(Level::Warn, None, t!("Status harddisk tidak bisa dibaca", "Disk status could not be read"))];
    };
    let parts: Vec<&Value> = list
        .iter()
        .flat_map(|disk| disk["Partition"].as_array().into_iter().flatten())
        .filter(|p| hex(&p["TotalSpace"]).unwrap_or(0) > 0)
        .collect();
    if parts.is_empty() {
        return vec![item(Level::Bad, None, t!("Harddisk tidak terdeteksi", "No disk detected"))];
    }
    let mut out = Vec::new();
    let broken = parts.iter().filter(|p| hex(&p["Status"]).unwrap_or(0) != 0).count();
    if broken > 0 {
        out.push(item(Level::Bad, None, tf!("Harddisk error pada {broken} partisi", "Disk error on {broken} partitions")));
    }
    let sum = |key: &str| parts.iter().filter_map(|p| hex(&p[key])).sum::<u64>();
    let (total, free) = (sum("TotalSpace"), sum("RemainSpace")); // satuan MB
    let mut text = tf!("Harddisk {} GB, sisa {} GB", "Disk {} GB, {} GB free", total / 1024, free / 1024);
    let oldest = parts.iter().filter_map(|p| time(&p["OldStartTime"])).filter(|t| t.and_utc().timestamp() > 946_684_800).min();
    if let Some(oldest) = oldest.filter(|&t| t < now) {
        text += &tf!(", rekaman tertua {} hari lalu", ", oldest recording {} days ago", (now - oldest).num_days());
    }
    let nearly_full = free * 20 < total;
    let level = match overwrite {
        Some(false) if nearly_full => {
            text += t!(". PENUH dan DVR disetel berhenti merekam", ". FULL and the DVR is set to stop recording");
            Level::Bad
        }
        None if nearly_full => {
            text += t!(". Hampir penuh, cek apakah mode timpa aktif", ". Almost full, check that overwrite mode is on");
            Level::Warn
        }
        Some(true) if nearly_full => {
            text += t!(" (normal, rekaman lama ditimpa)", " (normal, old recordings are overwritten)");
            Level::Ok
        }
        _ => Level::Ok,
    };
    out.push(item(level, None, text));
    out
}

/// `last`: akhir rekaman terakhir dalam 24 jam; Err bila pencarian gagal.
fn camera(channel: u32, state: &Value, last: Result<Option<NaiveDateTime>, ()>, now: NaiveDateTime) -> Vec<Item> {
    let index = channel as usize - 1;
    let loss = hex(&state["AlarmState"]["VideoLoss"]).unwrap_or(0);
    if index < 64 && loss & (1 << index) != 0 {
        return vec![item(Level::Bad, Some(channel), t!("Kamera mati / tidak ada sinyal", "Camera off / no signal"))];
    }
    let recording = state["ChannelState"][index]["Record"].as_bool();
    let found = match last {
        _ if recording == Some(true) => item(Level::Ok, Some(channel), t!("Merekam", "Recording")),
        Err(()) => item(Level::Warn, Some(channel), t!("Status rekaman tidak bisa dibaca", "Recording status could not be read")),
        Ok(None) => item(Level::Bad, Some(channel), t!("Tidak ada rekaman 24 jam terakhir", "No recording in the last 24 hours")),
        Ok(Some(end)) => {
            let idle = (now - end).num_minutes().max(0);
            let level = if idle >= 120 { Level::Bad } else { Level::Warn };
            let ago = if idle >= 120 { tf!("{} jam", "{} h", idle / 60) } else { tf!("{idle} menit", "{idle} min") };
            item(level, Some(channel), tf!("Sedang tidak merekam, rekaman terakhir {ago} lalu", "Not recording, last recording {ago} ago"))
        }
    };
    vec![found]
}

fn clock(dvr: Option<NaiveDateTime>, pc: NaiveDateTime) -> Item {
    match dvr {
        None => item(Level::Warn, None, t!("Jam DVR tidak bisa dibaca", "DVR clock could not be read")),
        Some(dvr) if (dvr - pc).num_minutes().abs() >= 5 => {
            item(Level::Warn, None, tf!("Jam DVR meleset: {} (PC {})", "DVR clock is off: {} (PC {})", dvr.format(TIME), pc.format(TIME)))
        }
        Some(_) => item(Level::Ok, None, t!("Jam DVR sesuai", "DVR clock is correct")),
    }
}

/// Akhir rekaman terakhir sejak 24 jam lalu. DVR membalas per 64 file, jadi dilanjutkan.
fn last_record(session: &mut Session, channel: u32, now: NaiveDateTime) -> Result<Option<NaiveDateTime>, ()> {
    let end = (now + Duration::minutes(5)).format(TIME).to_string();
    let mut from = now - Duration::hours(24);
    let mut last = None;
    for _ in 0..30 {
        let list = session.search(channel, &from.format(TIME).to_string(), &end).map_err(|_| ())?;
        let newest = list.iter().filter_map(|r| NaiveDateTime::parse_from_str(&r.end, TIME).ok()).max();
        last = last.max(newest);
        match newest {
            Some(t) if list.len() >= 64 && t > from => from = t,
            _ => break,
        }
    }
    Ok(last)
}

pub fn check(addr: SocketAddr, user: &str, pass: &str, channels: u32) -> std::io::Result<Vec<Item>> {
    let mut session = Session::login(addr, user, pass)?;
    // Satu balasan aneh tidak boleh menggagalkan pemeriksaan lainnya.
    let mut unread = Vec::new();
    let mut ask = |session: &mut Session, msg, name| match session.query(msg, name) {
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            unread.push(item(Level::Warn, None, e.to_string()));
            Ok(Value::Null)
        }
        other => other,
    };
    let storage = ask(&mut session, 1020, "StorageInfo")?;
    let state = ask(&mut session, 1020, "WorkState")?;
    let general = ask(&mut session, 1042, "General.General")?;
    let clock_reply = ask(&mut session, 1452, "OPTimeQuery")?;

    let pc = chrono::Local::now().naive_local();
    let dvr = time(&clock_reply);
    let now = dvr.unwrap_or(pc);
    let overwrite = general["OverWrite"].as_str().map(|v| v.eq_ignore_ascii_case("OverWrite"));

    let mut out = disks(&storage, overwrite, now);
    out.push(clock(dvr, pc));
    out.append(&mut unread);
    if state.is_null() {
        out.push(item(Level::Warn, None, t!("Status sinyal kamera tidak bisa dibaca", "Camera signal status could not be read")));
    }
    for channel in 1..=channels {
        let recording = state["ChannelState"][channel as usize - 1]["Record"].as_bool();
        let last = match recording {
            Some(true) => Ok(None),
            _ => last_record(&mut session, channel, now),
        };
        out.extend(camera(channel, &state, last, now));
    }
    Ok(out)
}

struct Report {
    at: String,
    items: Vec<Item>,
}

type Answer = (Ipv4Addr, std::io::Result<Vec<Item>>);

pub struct Health {
    reports: HashMap<Ipv4Addr, Report>,
    running: HashSet<Ipv4Addr>,
    /// Login ditolak: tidak dicoba otomatis lagi agar akun DVR tidak terkunci.
    rejected: HashSet<Ipv4Addr>,
    /// Pemeriksaan otomatis hanya setelah password tersimpan atau diperiksa manual.
    pub auto: bool,
    tried: HashMap<Ipv4Addr, Instant>,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

impl Default for Health {
    fn default() -> Self {
        let (tx, rx) = channel();
        let (reports, running, rejected, tried) = Default::default();
        Self { reports, running, rejected, auto: false, tried, tx, rx }
    }
}

impl Health {
    pub fn new(auto: bool) -> Self {
        Self { auto, ..Default::default() }
    }

    fn start(&mut self, ctx: &egui::Context, ip: Ipv4Addr, channels: u32, user: &str, pass: &str) {
        if !self.running.insert(ip) {
            return;
        }
        self.tried.insert(ip, Instant::now());
        let (tx, ctx, user, pass) = (self.tx.clone(), ctx.clone(), user.to_string(), pass.to_string());
        std::thread::spawn(move || {
            let _ = tx.send((ip, check(SocketAddr::from((ip, 34567)), &user, &pass, channels)));
            ctx.request_repaint();
        });
    }

    fn check_all(&mut self, ctx: &egui::Context, config: &Config, pass: &str) {
        self.auto = true;
        self.rejected.clear();
        for dev in &config.devices {
            let (user, pass) = config.credentials(dev.ip, pass);
            self.start(ctx, dev.ip, dev.channels, user, pass);
        }
    }

    /// Login DVR diubah: boleh dicoba otomatis lagi.
    pub fn retry(&mut self, ip: Ipv4Addr) {
        self.rejected.remove(&ip);
        self.tried.remove(&ip);
    }

    /// Dipanggil tiap frame: terima hasil dan jadwalkan pemeriksaan berkala.
    pub fn tick(&mut self, ctx: &egui::Context, config: &Config, pass: &str, status: &mut String) {
        while let Ok((ip, result)) = self.rx.try_recv() {
            self.running.remove(&ip);
            let items = result.unwrap_or_else(|e| {
                let text = e.to_string();
                if text.starts_with(t!("Login ditolak", "Login refused")) {
                    self.rejected.insert(ip);
                }
                vec![item(Level::Bad, None, tf!("DVR tidak bisa diperiksa: {text}", "DVR could not be checked: {text}"))]
            });
            let count = |items: &[Item]| bad(ip, items, &config.ignored).count();
            let now = count(&items);
            if now > self.reports.get(&ip).map_or(0, |r| count(&r.items)) {
                *status = tf!("PERHATIAN: {now} masalah pada DVR {ip}, lihat tab Kesehatan", "ATTENTION: {now} problems on DVR {ip}, see the Health tab");
            }
            let at = chrono::Local::now().format("%d/%m %H:%M").to_string();
            self.reports.insert(ip, Report { at, items });
            self.write_log();
        }
        if self.auto {
            for dev in &config.devices {
                let due = self.tried.get(&dev.ip).is_none_or(|t| t.elapsed() >= EVERY);
                if due && !self.rejected.contains(&dev.ip) {
                    let (user, pass) = config.credentials(dev.ip, pass);
                    self.start(ctx, dev.ip, dev.channels, user, pass);
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(30));
        }
    }

    /// Hasil terakhir disalin ke file teks agar bisa dibaca/dikirim saat bermasalah.
    fn write_log(&self) {
        let mut text = String::new();
        for (ip, report) in &self.reports {
            text += &tf!("{ip} (dicek {})\n", "{ip} (checked {})\n", report.at);
            for i in &report.items {
                let channel = i.channel.map_or_else(String::new, |c| format!("CH{c} "));
                text += &format!("  {:?} {channel}{}\n", i.level, i.text);
            }
        }
        let _ = std::fs::write(crate::platform::data_dir().join(t!("kesehatan.txt", "health.txt")), text);
    }

    /// Jumlah masalah berat, untuk penanda di tombol tab.
    pub fn problems(&self, config: &Config) -> usize {
        config
            .devices
            .iter()
            .filter_map(|d| Some(bad(d.ip, &self.reports.get(&d.ip)?.items, &config.ignored).count()))
            .sum()
    }

    /// true bila daftar kamera yang diabaikan berubah.
    pub fn ui(&mut self, ui: &mut egui::Ui, config: &mut Config, pass: &str) -> bool {
        // (kunci, true = abaikan); diterapkan setelah daftar selesai digambar.
        let mut toggle = None;
        ui.horizontal(|ui| {
            let busy = !self.running.is_empty();
            let label = if busy { t!("Memeriksa...", "Checking...") } else { t!("Periksa sekarang", "Check now") };
            if theme::button(ui, label, theme::LIME).clicked() && !busy {
                self.check_all(ui.ctx(), config, pass);
            }
            ui.label(t!("Diulang otomatis tiap 15 menit selama aplikasi terbuka.", "Repeats every 15 minutes while the app is open."));
        });
        if config.devices.is_empty() {
            ui.label(t!("Belum ada perangkat. Pakai Auto scan di panel kiri.", "No devices yet. Use Auto scan in the left panel."));
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for dev in &config.devices {
                theme::card(theme::WHITE).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let report = self.reports.get(&dev.ip);
                    ui.horizontal(|ui| {
                        let worst = report.map(|r| {
                            r.items
                                .iter()
                                .filter(|i| !ignored(dev.ip, i, &config.ignored))
                                .fold(Level::Ok, |w, i| if i.level > w { i.level } else { w })
                        });
                        let (text, fill) = match worst {
                            None => (t!("BELUM DICEK", "NOT CHECKED"), theme::PAPER),
                            Some(Level::Ok) => (t!("SEHAT", "HEALTHY"), theme::LIME),
                            Some(Level::Warn) => (t!("CEK", "CHECK"), theme::SKY),
                            Some(Level::Bad) => (t!("MASALAH", "PROBLEM"), theme::CORAL),
                        };
                        badge(ui, text, fill);
                        ui.label(egui::RichText::new(format!("{}  {}", dev.name, dev.ip)).font(theme::display(14.0)));
                        if self.running.contains(&dev.ip) {
                            ui.spinner();
                        } else if let Some(r) = report {
                            ui.label(tf!("dicek {}", "checked {}", r.at));
                        }
                    });
                    for entry in report.iter().flat_map(|r| &r.items) {
                        let skipped = ignored(dev.ip, entry, &config.ignored);
                        ui.horizontal(|ui| {
                            let (mark, fill) = match entry.level {
                                _ if skipped => ("--", theme::PAPER),
                                Level::Ok => ("OK", theme::LIME),
                                Level::Warn => ("!", theme::SKY),
                                Level::Bad => ("X", theme::CORAL),
                            };
                            badge(ui, mark, fill);
                            let Some(c) = entry.channel else {
                                ui.label(&entry.text);
                                return;
                            };
                            ui.label(format!("{}: {}", config.camera_label(dev.ip, c), entry.text));
                            let key = (dev.ip, c);
                            if skipped {
                                if ui.small_button(t!("Pantau lagi", "Watch again")).clicked() {
                                    toggle = Some((key, false));
                                }
                            } else if entry.level != Level::Ok
                                && ui.small_button(t!("Abaikan", "Ignore")).on_hover_text(t!("Untuk channel yang memang tidak dipakai", "For channels that are not in use")).clicked()
                            {
                                toggle = Some((key, true));
                            }
                        });
                    }
                });
            }
        });
        if let Some((key, ignore)) = toggle {
            config.ignored.retain(|k| *k != key);
            if ignore {
                config.ignored.push(key);
            }
        }
        toggle.is_some()
    }
}

fn badge(ui: &mut egui::Ui, text: &str, fill: egui::Color32) {
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(2.0, theme::INK))
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| ui.label(egui::RichText::new(text).font(theme::display(11.0)).color(theme::INK)));
}

fn ignored(ip: Ipv4Addr, item: &Item, list: &[(Ipv4Addr, u32)]) -> bool {
    item.channel.is_some_and(|c| list.contains(&(ip, c)))
}

fn bad<'a>(ip: Ipv4Addr, items: &'a [Item], list: &'a [(Ipv4Addr, u32)]) -> impl Iterator<Item = &'a Item> {
    items.iter().filter(move |i| i.level == Level::Bad && !ignored(ip, i, list))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dvrip::{recv, send};
    use serde_json::json;

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, TIME).unwrap()
    }

    #[test]
    fn judges_disks() {
        let now = at("2026-01-11 00:00:00");
        let disk = |status: u32, free: &str| {
            json!([{"Partition": [{"Status": status, "TotalSpace": "0x000E8000", "RemainSpace": free,
                "OldStartTime": "2026-01-01 00:00:00"}]}])
        };
        let worst = |items: Vec<Item>| items.iter().fold(Level::Ok, |w, i| if i.level > w { i.level } else { w });
        assert_eq!(worst(disks(&disk(0, "0x00000000"), Some(true), now)), Level::Ok);
        assert_eq!(worst(disks(&disk(0, "0x00000000"), Some(false), now)), Level::Bad);
        assert_eq!(worst(disks(&disk(0, "0x00000000"), None, now)), Level::Warn);
        assert_eq!(worst(disks(&disk(1, "0x00080000"), Some(true), now)), Level::Bad);
        assert_eq!(worst(disks(&json!([]), Some(true), now)), Level::Bad);
        assert_eq!(worst(disks(&Value::Null, Some(true), now)), Level::Warn);
        assert!(disks(&disk(0, "0x00000000"), Some(true), now)[0].text.contains("10 hari"));
    }

    #[test]
    fn checks_mock_dvr() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let now = chrono::Local::now().naive_local().format(TIME).to_string();
        let server = std::thread::spawn(move || {
            let mut sock = listener.accept().unwrap().0;
            let mut answer = |msg: u16, body: Value| {
                assert_eq!(recv(&mut sock).unwrap().0, msg);
                send(&mut sock, 7, msg + 1, &body).unwrap();
            };
            answer(1000, json!({"Ret": 100, "SessionID": "0x00000007"}));
            answer(1020, json!({"Ret": 100, "StorageInfo": [{"Partition": [
                {"Status": 0, "TotalSpace": "0x1000", "RemainSpace": "0x800"}]}]}));
            // CH2 kehilangan sinyal, CH3 tidak merekam.
            answer(1020, json!({"Ret": 100, "WorkState": {"AlarmState": {"VideoLoss": 2},
                "ChannelState": [{"Record": true}, {"Record": false}, {"Record": false}]}}));
            answer(1042, json!({"Ret": 100, "General.General": {"OverWrite": "OverWrite"}}));
            answer(1452, json!({"Ret": 100, "OPTimeQuery": now}));
            for _ in 0..2 {
                answer(1440, json!({"Ret": 119}));
            }
        });
        let items = check(addr, "u", "p", 3).unwrap();
        server.join().unwrap();
        let level = |c| items.iter().find(|i| i.channel == Some(c)).unwrap().level;
        assert_eq!((level(1), level(2), level(3)), (Level::Ok, Level::Bad, Level::Bad));
        assert_eq!(items.iter().filter(|i| i.level == Level::Bad).count(), 2);
    }
}
