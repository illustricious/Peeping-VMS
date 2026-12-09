//! Tab playback: cari rekaman di HDD DVR, putar langsung, atau unduh jadi MP4.
use crate::adjust::{Adjust, History};
use crate::config::Config;
use crate::dvrip::{Record, Session};
use crate::live::Login;
use crate::media::{self, DownloadJob};
use crate::stream::{Remote, Stream};
use crate::theme;
use crate::timeline::{clock, seconds, Timeline};
use crate::view::{paint_video, Zoom};
use eframe::egui;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

const STAMP: &str = "%Y-%m-%d %H:%M:%S";

struct Job {
    done: Receiver<std::io::Result<PathBuf>>,
    received: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    total_kb: u64,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Player {
    addr: SocketAddr,
    record: Record,
    title: String,
    stream: Stream,
    texture: Option<egui::TextureHandle>,
    /// Detik dari awal rekaman tempat stream ini dimulai.
    from: u32,
    speed: u32,
    /// Berapa frame mundur dari frame terbaru.
    back: usize,
}

impl Player {
    fn position(&self) -> u32 {
        let shared = self.stream.shared.lock().unwrap();
        let frames = shared.frames.saturating_sub(self.back as u64);
        self.from + (frames * self.speed as u64 / shared.fps.max(1) as u64) as u32
    }

    /// Maju atau mundur satu frame; video ikut dijeda.
    fn step(&mut self, ctx: &egui::Context, forward: bool) {
        let mut shared = self.stream.shared.lock().unwrap();
        shared.paused = true;
        if forward && self.back == 0 {
            shared.step += 1;
        } else {
            let last = shared.recent.len().saturating_sub(1);
            self.back = if forward { self.back - 1 } else { (self.back + 1).min(last) };
            if let Some(image) = shared.recent.get(last - self.back.min(last)) {
                shared.frame = Some(image.clone());
            }
        }
        ctx.request_repaint_after(Duration::from_millis(60));
    }
}

pub struct Playback {
    target: Option<(Ipv4Addr, u32)>,
    date: String,
    from: String,
    to: String,
    records: Vec<Record>,
    searching: Option<Receiver<std::io::Result<Vec<Record>>>>,
    job: Option<Job>,
    player: Option<Player>,
    speed: u32,
    zoom: Zoom,
    adjust: Adjust,
    show_adjust: bool,
    /// Dijeda otomatis karena tidak terlihat.
    auto_paused: bool,
    timeline: Timeline,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            target: None,
            date: chrono::Local::now().format("%Y-%m-%d").to_string(),
            from: "00:00".into(),
            to: "23:59".into(),
            records: Vec::new(),
            searching: None,
            job: None,
            player: None,
            speed: 1,
            zoom: Zoom::default(),
            adjust: Adjust::default(),
            show_adjust: false,
            auto_paused: false,
            timeline: Timeline::default(),
        }
    }
}

/// Rentang waktu dalam format DVR, atau None bila isian tidak valid.
fn range(date: &str, from: &str, to: &str) -> Option<(String, String)> {
    let day = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    let time = |s: &str| chrono::NaiveTime::parse_from_str(s.trim(), "%H:%M").ok();
    let (a, b) = (time(from)?, time(to)?);
    (a < b).then(|| (format!("{day} {}", a.format("%H:%M:00")), format!("{day} {}", b.format("%H:%M:59"))))
}

fn parse(stamp: &str) -> Option<chrono::NaiveDateTime> {
    chrono::NaiveDateTime::parse_from_str(stamp, STAMP).ok()
}

/// Rekaman yang dimulai `offset` detik setelah awalnya.
fn starting_at(record: &Record, offset: u32) -> Record {
    let mut shifted = record.clone();
    if let Some(begin) = parse(&record.begin) {
        shifted.begin = (begin + chrono::Duration::seconds(offset as i64)).format(STAMP).to_string();
    }
    shifted
}

fn duration(record: &Record) -> u32 {
    match (parse(&record.begin), parse(&record.end)) {
        (Some(a), Some(b)) => (b - a).num_seconds().max(0) as u32,
        _ => 0,
    }
}

const TRANSPORT: egui::Vec2 = egui::vec2(44.0, 34.0);

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Back,
    StepBack,
    Play,
    Pause,
    Stop,
    StepForward,
    Forward,
}

/// Tombol transport dengan ikon yang digambar sendiri (tidak bergantung font).
fn transport(ui: &mut egui::Ui, icon: Icon, hint: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(TRANSPORT, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hint));
    let main = matches!(icon, Icon::Play | Icon::Pause);
    let fill = if main || response.hovered() { theme::LIME } else { theme::WHITE };
    let painter = ui.painter();
    painter.rect(rect.shrink(1.0), 0.0, fill, egui::Stroke::new(2.0, theme::INK), egui::StrokeKind::Inside);
    let c = rect.center();
    let at = |x: f32, y: f32| c + egui::vec2(x, y);
    let triangle = |x: f32, dir: f32| {
        let points = vec![at(x - 4.0 * dir, -7.0), at(x + 5.0 * dir, 0.0), at(x - 4.0 * dir, 7.0)];
        painter.add(egui::Shape::convex_polygon(points, theme::INK, egui::Stroke::NONE));
    };
    let block = |x: f32, w: f32| {
        painter.rect_filled(egui::Rect::from_center_size(at(x, 0.0), egui::vec2(w, 14.0)), 0.0, theme::INK);
    };
    match icon {
        Icon::Play => triangle(1.0, 1.0),
        Icon::Pause => {
            block(-4.0, 4.0);
            block(4.0, 4.0);
        }
        Icon::Stop => block(0.0, 13.0),
        Icon::Back => {
            triangle(-5.0, -1.0);
            triangle(5.0, -1.0);
        }
        Icon::Forward => {
            triangle(-5.0, 1.0);
            triangle(5.0, 1.0);
        }
        Icon::StepBack => {
            block(-6.0, 3.0);
            triangle(3.0, -1.0);
        }
        Icon::StepForward => {
            triangle(-3.0, 1.0);
            block(6.0, 3.0);
        }
    }
    response.on_hover_text(hint).on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl Playback {
    pub fn select(&mut self, ip: Ipv4Addr, channel: u32) {
        if self.target != Some((ip, channel)) {
            self.target = Some((ip, channel));
            self.records.clear();
            self.searching = None;
        }
    }

    /// Jeda saat tab playback tidak terlihat, lanjutkan saat kembali.
    pub fn background(&mut self, hidden: bool) {
        let Some(player) = &self.player else { return };
        let mut shared = player.stream.shared.lock().unwrap();
        if hidden && !shared.paused && !shared.ended {
            (shared.paused, self.auto_paused) = (true, true);
        } else if !hidden && self.auto_paused {
            (shared.paused, self.auto_paused) = (false, false);
        }
    }

    pub fn poll(&mut self, status: &mut String) {
        if let Some(result) = self.searching.as_ref().and_then(|r| r.try_recv().ok()) {
            self.searching = None;
            match result {
                Ok(list) => {
                    *status = match list.len() {
                        0 => t!("Tidak ada rekaman pada rentang itu", "No recordings in that range").into(),
                        n if n >= 64 => t!("64 rekaman pertama saja, persempit jam untuk melihat sisanya", "Only the first 64 recordings; narrow the hours to see the rest").into(),
                        n => tf!("{n} rekaman ditemukan", "{n} recordings found"),
                    };
                    self.records = list;
                }
                Err(e) => *status = tf!("Pencarian gagal: {e}", "Search failed: {e}"),
            }
        }
        if let Some(result) = self.job.as_ref().and_then(|j| j.done.try_recv().ok()) {
            self.job = None;
            *status = match result {
                Ok(path) => tf!("Tersimpan: {}", "Saved: {}", path.display()),
                Err(e) => tf!("Unduh gagal: {e}", "Download failed: {e}"),
            };
        }
        if let Some(player) = &self.player {
            if let Some(error) = player.stream.shared.lock().unwrap().error.take() {
                *status = tf!("Playback: {error}", "Playback: {error}");
            }
        }
    }

    fn start_search(&mut self, ctx: &egui::Context, login: &Login, status: &mut String) {
        let (Some((ip, ch)), Some((begin, end))) = (self.target, range(&self.date, &self.from, &self.to)) else {
            *status = t!("Pilih channel di kiri, tanggal YYYY-MM-DD, jam HH:MM", "Pick a channel on the left, a date as YYYY-MM-DD and times as HH:MM").into();
            return;
        };
        let (user, pass) = login.config.credentials(ip, login.pass);
        let (user, pass) = (user.to_string(), pass.to_string());
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let addr = SocketAddr::from((ip, 34567));
            let _ = tx.send(Session::login(addr, &user, &pass).and_then(|mut s| s.search(ch, &begin, &end)));
            ctx.request_repaint();
        });
        self.searching = Some(rx);
        self.records.clear();
        *status = t!("Mencari rekaman...", "Searching recordings...").into();
    }

    fn start_download(&mut self, ctx: &egui::Context, login: &Login, record: Record, status: &mut String) {
        let Some((ip, ch)) = self.target else { return };
        let out = match media::new_file(&format!("playback_{ip}_ch{ch}"), "mp4") {
            Ok(p) => p,
            Err(e) => return *status = e.to_string(),
        };
        let total_kb = record.kb;
        let (user, pass) = login.config.credentials(ip, login.pass);
        let job = DownloadJob {
            ffmpeg: login.ffmpeg.to_path_buf(),
            addr: SocketAddr::from((ip, 34567)),
            user: user.to_string(),
            pass: pass.to_string(),
            record,
            out,
        };
        let received = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let (ctx, got, stop) = (ctx.clone(), received.clone(), cancel.clone());
        std::thread::spawn(move || {
            let result = media::download(&job, &got, &stop);
            let _ = tx.send(result.map(|_| job.out));
            ctx.request_repaint();
        });
        self.job = Some(Job { done: rx, received, cancel, total_kb });
    }

    /// Mulai (atau lompat) memutar `record` dari detik `from`.
    fn play(&mut self, ctx: &egui::Context, login: &Login, addr: SocketAddr, record: Record, title: String, from: u32) {
        let from = from.min(duration(&record).saturating_sub(1));
        let ip = match addr.ip() {
            std::net::IpAddr::V4(ip) => ip,
            std::net::IpAddr::V6(_) => return,
        };
        let (user, pass) = login.config.credentials(ip, login.pass);
        let source = Remote {
            addr,
            user: user.to_string(),
            pass: pass.to_string(),
            record: starting_at(&record, from),
        };
        // Gambar lama dipertahankan saat melompat di rekaman yang sama.
        let texture = self.player.take().filter(|p| p.record.file == record.file).and_then(|p| p.texture);
        let stream = Stream::remote(login.ffmpeg, source, self.speed, self.adjust, ctx.clone());
        self.player = Some(Player { addr, record, title, stream, texture, from, speed: self.speed, back: 0 });
    }

    fn search_bar(&mut self, ui: &mut egui::Ui, login: &Login, config: &Config, status: &mut String) {
        ui.horizontal(|ui| {
            match self.target {
                Some((ip, ch)) => ui.strong(config.camera_label(ip, ch)),
                None => ui.strong(t!("Pilih channel di kiri", "Pick a channel on the left")),
            };
            ui.label(t!("Tanggal", "Date"));
            ui.add(egui::TextEdit::singleline(&mut self.date).desired_width(90.0));
            ui.label(t!("Jam", "Time"));
            ui.add(egui::TextEdit::singleline(&mut self.from).desired_width(45.0));
            ui.label("-");
            ui.add(egui::TextEdit::singleline(&mut self.to).desired_width(45.0));
            if theme::button(ui, t!("Cari", "Search"), theme::LIME).clicked() && self.searching.is_none() {
                self.start_search(ui.ctx(), login, status);
            }
            if self.searching.is_some() {
                ui.spinner();
            }
        });
        let mut cancel = false;
        if let Some(job) = &self.job {
            let mb = job.received.load(Ordering::Relaxed) as f32 / 1_048_576.0;
            let total = job.total_kb as f32 / 1024.0;
            ui.horizontal(|ui| {
                ui.spinner();
                ui.strong(tf!("Mengunduh {mb:.1} / {total:.1} MB", "Downloading {mb:.1} / {total:.1} MB"));
                cancel = theme::button(ui, t!("Batal", "Cancel"), theme::VIOLET).clicked();
            });
            ui.ctx().request_repaint_after(Duration::from_millis(300));
        }
        if cancel {
            self.job = None;
            *status = t!("Unduhan dibatalkan", "Download cancelled").into();
        }
        ui.separator();
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, login: &Login, config: &Config, pure: bool, status: &mut String) {
        if pure {
            return self.player_ui(ui, true);
        }
        self.search_bar(ui, login, config, status);

        let now = self.player.as_ref().and_then(|p| Some(seconds(&p.record.begin)? + p.position()));
        let (mut play, mut download) = (None, None);
        // (detik tujuan, kecepatan) bila stream perlu dimulai ulang.
        let mut restart = None;
        egui::Panel::bottom("controls").show(ui, |ui| {
            self.controls(ui, &mut restart);
            play = self.timeline.ui(ui, &self.records, now);
        });
        egui::Panel::right("records").default_size(260.0).show(ui, |ui| {
            theme::title(ui, t!("REKAMAN", "RECORDINGS"));
            egui::ScrollArea::vertical().show(ui, |ui| {
                for rec in &self.records {
                    let time = |s: &str| s.get(11..).unwrap_or(s).to_string();
                    ui.label(format!("{} - {}  {} MB", time(&rec.begin), time(&rec.end), rec.kb / 1024));
                    ui.horizontal(|ui| {
                        if ui.button(t!("Putar", "Play")).clicked() {
                            play = Some((rec.clone(), 0));
                        }
                        if ui.add_enabled(self.job.is_none(), egui::Button::new(t!("Unduh", "Download"))).clicked() {
                            download = Some(rec.clone());
                        }
                    });
                    ui.separator();
                }
            });
        });
        if let Some(rec) = download {
            self.start_download(ui.ctx(), login, rec, status);
        }
        if let (Some((rec, offset)), Some((ip, ch))) = (play, self.target) {
            let title = config.camera_label(ip, ch);
            self.play(ui.ctx(), login, SocketAddr::from((ip, 34567)), rec, title, offset);
        }
        self.player_ui(ui, false);
        if let Some((from, speed)) = restart {
            self.restart(ui.ctx(), login, from, speed);
        }
    }

    fn restart(&mut self, ctx: &egui::Context, login: &Login, from: u32, speed: u32) {
        self.speed = speed;
        let Some(p) = &self.player else { return };
        let (addr, record, title) = (p.addr, p.record.clone(), p.title.clone());
        self.play(ctx, login, addr, record, title, from);
    }

    fn controls(&mut self, ui: &mut egui::Ui, restart: &mut Option<(u32, u32)>) {
        let speed = self.speed;
        let Some(player) = &mut self.player else {
            ui.label(t!("Cari rekaman, lalu klik Putar atau klik garis waktu.", "Search for recordings, then click Play or click the timeline."));
            return;
        };
        let (ended, paused) = {
            let shared = player.stream.shared.lock().unwrap();
            (shared.ended, shared.paused)
        };
        let position = player.position();
        let total = duration(&player.record);
        // Spasi = jeda, koma/titik = mundur/maju satu frame.
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        let pressed = |key| !typing && ui.input(|i| i.key_pressed(key));
        let (space, comma, period) = (pressed(egui::Key::Space), pressed(egui::Key::Comma), pressed(egui::Key::Period));
        // Seperti pemutar media: waktu di kiri, transport tepat di tengah, kecepatan di kanan.
        let wide = ui.available_width() >= 900.0;
        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
        let part = |ui: &mut egui::Ui, rect, layout| ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
        let left = egui::Layout::left_to_right(egui::Align::Center);

        let mut info = part(ui, row, left);
        if let Some(begin) = seconds(&player.record.begin) {
            info.strong(clock((begin + position) % 86_400));
        }
        info.label(format!("{:02}:{:02} / {:02}:{:02}", position / 60, position % 60, total / 60, total % 60));

        let width = 6.0 * TRANSPORT.x + 5.0 * 8.0;
        let middle = egui::Rect::from_center_size(row.center(), egui::vec2(width, row.height()));
        let mut bar = part(ui, middle, left);
        if transport(&mut bar, Icon::Back, t!("Mundur 10 detik", "Back 10 seconds")).clicked() {
            *restart = Some((position.saturating_sub(10), speed));
        }
        if transport(&mut bar, Icon::StepBack, t!("Mundur satu frame (koma), sampai 30 frame", "Back one frame (comma), up to 30 frames")).clicked() || comma {
            player.step(bar.ctx(), false);
        }
        let (icon, hint) = if paused || ended { (Icon::Play, t!("Putar (spasi)", "Play (space)")) } else { (Icon::Pause, t!("Jeda (spasi)", "Pause (space)")) };
        if transport(&mut bar, icon, hint).clicked() || space {
            if ended {
                *restart = Some((if position >= total.saturating_sub(2) { 0 } else { position }, speed));
            } else {
                player.back = 0;
                player.stream.shared.lock().unwrap().paused = !paused;
            }
        }
        let stop = transport(&mut bar, Icon::Stop, "Stop").clicked();
        if transport(&mut bar, Icon::StepForward, t!("Maju satu frame (titik)", "Forward one frame (period)")).clicked() || period {
            player.step(bar.ctx(), true);
        }
        if transport(&mut bar, Icon::Forward, t!("Maju 10 detik", "Forward 10 seconds")).clicked() {
            *restart = Some((position + 10, speed));
        }

        // Jendela sempit: kecepatan pindah ke baris kedua agar tidak menimpa transport.
        let side = if wide { row } else { ui.allocate_exact_size(row.size(), egui::Sense::hover()).0 };
        let mut right = part(ui, side, egui::Layout::right_to_left(egui::Align::Center));
        if theme::button(&mut right, t!("Atur gambar", "Adjust picture"), theme::SKY).clicked() {
            self.show_adjust = !self.show_adjust;
        }
        for s in [8, 4, 2, 1] {
            let fill = if speed == s { theme::VIOLET } else { theme::WHITE };
            if theme::button(&mut right, &format!("{s}x"), fill).clicked() {
                *restart = Some((position, s));
            }
        }
        if stop {
            self.player = None;
        }
    }

    fn player_ui(&mut self, ui: &mut egui::Ui, pure: bool) {
        let Some(player) = &mut self.player else {
            if !pure {
                ui.centered_and_justified(|ui| ui.heading(t!("Cari rekaman, lalu klik Putar.", "Search for recordings, then click Play.")));
            }
            return;
        };
        let (frame, ended, paused) = {
            let mut shared = player.stream.shared.lock().unwrap();
            (shared.frame.take(), shared.ended, shared.paused)
        };
        if let Some(image) = frame {
            match &mut player.texture {
                Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                None => player.texture = Some(ui.ctx().load_texture("playback", image, egui::TextureOptions::LINEAR)),
            }
        }
        if self.show_adjust && !pure {
            let mut open = true;
            let mut changed = false;
            egui::Window::new(t!("Gambar rekaman", "Recording picture")).open(&mut open).collapsible(false).resizable(false)
                .show(ui.ctx(), |ui| changed = self.adjust.editor(ui));
            self.show_adjust = open;
            if changed {
                let mut shared = player.stream.shared.lock().unwrap();
                shared.adjust = self.adjust;
                // Berlaku juga pada gambar yang sedang dijeda.
                shared.frame = shared.render(&mut History::default());
                ui.ctx().request_repaint();
            }
        }

        let area = ui.available_rect_before_wrap().shrink(if pure { 0.0 } else { 6.0 });
        let width = area.width().min(area.height() * 16.0 / 9.0);
        let rect = egui::Rect::from_center_size(area.center(), egui::vec2(width, width * 9.0 / 16.0));
        let response = ui.interact(rect, ui.scope_id().with("player"), egui::Sense::click_and_drag());
        self.zoom.handle(ui, &response, rect);
        if response.double_clicked() {
            self.zoom = Zoom::default();
        }
        let mut name = format!("{}  {}", player.title, player.record.begin);
        if self.zoom.active() {
            name.push_str(&format!("  {:.1}x", self.zoom.factor));
        }
        if player.texture.is_none() && !ended {
            name.push_str(t!("  - memuat...", "  - loading..."));
        }
        let label = (!pure).then_some(name.as_str());
        paint_video(ui.painter(), rect, player.texture.as_ref(), self.adjust.orient(self.zoom.uv()), label);
        if !paused && !ended {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_time_range() {
        assert_eq!(seconds("2026-12-07 01:00:05"), Some(3605));
        assert_eq!(seconds("rusak"), None);
        let ok = range("2026-12-07", "08:00", "09:30").unwrap();
        assert_eq!(ok, ("2026-12-07 08:00:00".into(), "2026-12-07 09:30:59".into()));
        assert!(range("2026-13-07", "08:00", "09:00").is_none());
        assert!(range("2026-12-07", "10:00", "09:00").is_none());
    }

    #[test]
    fn seeking_shifts_start_time() {
        let record = Record {
            begin: "2026-12-07 23:59:50".into(),
            end: "2026-12-08 00:09:50".into(),
            file: "f".into(),
            kb: 1,
        };
        assert_eq!(duration(&record), 600);
        assert_eq!(starting_at(&record, 20).begin, "2026-12-08 00:00:10");
    }
}
