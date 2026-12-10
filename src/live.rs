//! Tab live view: layout dengan seret-lepas, zoom, enhancement, snapshot, rekam.
use crate::adjust::{Adjust, History};
use crate::config::Config;
use crate::layout;
use crate::media::{self, Recorder};
use crate::stream::{self, Stream};
use crate::audio::{Audio, State as AudioState};
use crate::ptz::Ptz;
use crate::theme;
use crate::view::{paint_video, Zoom};
use eframe::egui;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Login<'a> {
    pub ffmpeg: &'a Path,
    pub config: &'a Config,
    /// Password umum.
    pub pass: &'a str,
}

impl Login<'_> {
    pub fn url(&self, key: Key, main: bool) -> String {
        let (user, pass) = self.config.credentials(key.0, self.pass);
        stream::rtsp_url(key.0, user, pass, key.1, main)
    }
}

type Key = (Ipv4Addr, u32);

struct Tile {
    key: Key,
    main: bool,
    /// Pilihan manual: Some(true) = HD, Some(false) = SD, None = otomatis.
    quality: Option<bool>,
    url: String,
    stream: Stream,
    texture: Option<egui::TextureHandle>,
    pixels: Option<Arc<egui::ColorImage>>,
    recorder: Option<Recorder>,
    retries: u8,
    ended_at: Option<Instant>,
    zoom: Zoom,
    adjust: Adjust,
    /// Stream dihentikan karena tidak terlihat.
    suspended: bool,
}

fn connect(login: &Login, url: &str, main: bool, adjust: Adjust, ctx: &egui::Context) -> std::io::Result<Stream> {
    let size = if main { stream::HD } else { stream::SD };
    let stream = Stream::live(login.ffmpeg, url, size, ctx.clone())?;
    stream.shared.lock().unwrap().adjust = adjust;
    Ok(stream)
}

impl Tile {
    fn restart(&mut self, login: &Login, ctx: &egui::Context) -> Result<(), String> {
        self.stream = connect(login, &self.url, self.main, self.adjust, ctx).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[derive(Default)]
pub struct Live {
    tiles: Vec<Tile>,
    /// Urutan kotak layout; None = kotak kosong.
    pub slots: Vec<Option<Key>>,
    maximized: Option<Key>,
    /// Jumlah kotak per halaman, 0 = otomatis semua.
    pub layout: usize,
    page: usize,
    /// Ganti halaman otomatis; berisi waktu pergantian terakhir.
    tour: Option<Instant>,
    /// Tampilan sebelum diganti lewat klik daftar.
    previous: Option<(usize, Vec<Option<Key>>)>,
    /// Rekaman kamera yang sedang tidak tampil; tetap berjalan.
    background: Vec<(Key, Recorder)>,
    /// Kamera di kotak besar; memakai stream HD.
    large: Vec<Key>,
    /// Kamera yang panel pengaturan gambarnya terbuka.
    editing: Option<Key>,
    /// Sejak kapan tab live tidak terlihat.
    away: Option<Instant>,
    /// Pesan dari pekerjaan latar (snapshot).
    note: Note,
    /// Open PTZ panel, if any.
    ptz: Option<Ptz>,
    /// The camera whose sound is playing (only one at a time).
    audio: Option<(Key, Audio)>,
    /// Last state reported for the audio, to announce each change once.
    audio_seen: Option<AudioState>,
}

type Note = Arc<Mutex<Option<String>>>;

/// Setelah selama ini tidak terlihat, semua stream dijeda.
const IDLE: Duration = Duration::from_secs(20);

const TOUR: Duration = Duration::from_secs(10);

/// Percobaan sambung ulang beruntun; jedanya membesar sampai 1 menit (total sekitar 17 menit).
const MAX_RETRY: u8 = 20;

fn retry_delay(retries: u8) -> Duration {
    Duration::from_secs((5u64 << retries.min(4)).min(60))
}

/// Taruh `key` di kotak `target`; isi kotak itu pindah ke tempat asal `key` (tukar).
fn place(slots: &mut Vec<Option<Key>>, key: Key, target: usize) {
    if slots.len() <= target {
        slots.resize(target + 1, None);
    }
    let from = slots.iter().position(|s| *s == Some(key));
    let displaced = slots[target].replace(key);
    match from {
        Some(from) if from != target => slots[from] = displaced,
        Some(_) => {}
        // Kamera baru menimpa kotak berisi: yang lama dipindah ke kotak kosong.
        None => {
            if let Some(old) = displaced {
                add(slots, old);
            }
        }
    }
}

fn add(slots: &mut Vec<Option<Key>>, key: Key) {
    if !slots.contains(&Some(key)) {
        match slots.iter_mut().find(|s| s.is_none()) {
            Some(slot) => *slot = Some(key),
            None => slots.push(Some(key)),
        }
    }
}

/// Simpan snapshot di latar belakang; menjalankan ffmpeg di UI membuat layar tersendat.
fn save_snapshots(login: &Login, tiles: Vec<(Key, Arc<egui::ColorImage>)>, note: &Note, ctx: &egui::Context) -> String {
    if tiles.is_empty() {
        return t!("Belum ada gambar", "No picture yet").into();
    }
    let (ffmpeg, note, ctx) = (login.ffmpeg.to_path_buf(), note.clone(), ctx.clone());
    std::thread::spawn(move || {
        let total = tiles.len();
        let results: Vec<std::io::Result<std::path::PathBuf>> = tiles
            .into_iter()
            .map(|(key, image)| {
                let rgba: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
                let path = media::new_file(&format!("snap_{}_ch{}", key.0, key.1), "png")?;
                media::snapshot(&ffmpeg, &rgba, image.resolution(), &path).map(|_| path)
            })
            .collect();
        let message = match results.as_slice() {
            [Ok(path)] => tf!("Tersimpan: {}", "Saved: {}", path.display()),
            [Err(e)] => tf!("Snapshot gagal: {e}", "Snapshot failed: {e}"),
            all => tf!("{} dari {total} snapshot tersimpan", "{} of {total} snapshots saved", all.iter().filter(|r| r.is_ok()).count()),
        };
        *note.lock().unwrap() = Some(message);
        ctx.request_repaint();
    });
    t!("Menyimpan snapshot...", "Saving snapshot...").into()
}

fn toggle_record(login: &Login, tile: &mut Tile) -> String {
    if tile.recorder.take().is_some() {
        return t!("Rekaman disimpan", "Recording saved").into();
    }
    let url = login.url(tile.key, true);
    let prefix = format!("rec_{}_ch{}", tile.key.0, tile.key.1);
    match media::new_file(&prefix, "mkv").and_then(|p| Recorder::start(login.ffmpeg, &url, &p)) {
        Ok(r) => {
            tile.recorder = Some(r);
            t!("Merekam...", "Recording...").into()
        }
        Err(e) => tf!("Rekam gagal: {e}", "Recording failed: {e}"),
    }
}

impl Live {
    pub fn open(
        &mut self,
        ctx: &egui::Context,
        login: &Login,
        ip: Ipv4Addr,
        channel: u32,
    ) -> Result<(), String> {
        let key = (ip, channel);
        let chosen = self.tiles.iter().find(|t| t.key == key).and_then(|t| t.quality);
        let main = chosen.unwrap_or(!login.config.saver || self.maximized == Some(key));
        let url = login.url(key, main);
        let old = self.tiles.iter().position(|t| t.key == key).map(|i| self.tiles.remove(i));
        // Ganti HD/SD tidak boleh menghilangkan rekaman, zoom, atau enhancement.
        let (mut recorder, zoom, adjust, quality) = old
            .map_or((None, Zoom::default(), Adjust::default(), None), |t| (t.recorder, t.zoom, t.adjust, t.quality));
        if let Some(i) = self.background.iter().position(|b| b.0 == key) {
            recorder = Some(self.background.remove(i).1);
        }
        let stream = connect(login, &url, main, adjust, ctx).map_err(|e| tf!("Gagal menjalankan ffmpeg: {e}", "Could not start ffmpeg: {e}"))?;
        self.tiles.push(Tile {
            key,
            main,
            quality,
            url,
            stream,
            texture: None,
            pixels: None,
            recorder,
            retries: 0,
            ended_at: None,
            zoom,
            adjust,
            suspended: false,
        });
        add(&mut self.slots, key);
        Ok(())
    }

    /// Kosongkan tampilan untuk diisi `keys`. Pemanggil lalu membuka kameranya.
    pub fn replace(&mut self, keys: &[Key]) {
        let current = (self.layout, self.slots.clone());
        let same = current.1.iter().flatten().eq(keys.iter());
        if !same && current.1.iter().any(Option::is_some) {
            self.previous = Some(current);
        }
        self.show(0, keys.iter().copied().map(Some).collect());
    }

    fn show(&mut self, layout: usize, slots: Vec<Option<Key>>) {
        let (keep, hidden): (Vec<Tile>, Vec<Tile>) =
            std::mem::take(&mut self.tiles).into_iter().partition(|t| slots.contains(&Some(t.key)));
        self.tiles = keep;
        self.background.extend(hidden.into_iter().filter_map(|t| t.recorder.map(|r| (t.key, r))));
        (self.layout, self.slots, self.page, self.maximized) = (layout, slots, 0, None);
    }

    pub fn has_previous(&self) -> bool {
        self.previous.is_some()
    }

    /// Mengembalikan kamera yang perlu dibuka lagi.
    pub fn go_back(&mut self) -> Vec<Key> {
        let Some((layout, slots)) = self.previous.take() else { return Vec::new() };
        let keys = slots.iter().flatten().copied().collect();
        self.show(layout, slots);
        keys
    }

    pub fn is_open(&self, key: Key) -> bool {
        self.slots.contains(&Some(key))
    }

    /// Stream di luar layar dihentikan agar hemat CPU, lalu disambung lagi saat terlihat.
    /// Saat tur berjalan semua dibiarkan hidup supaya pergantian halaman tidak kosong.
    fn suspend_hidden(&mut self, visible: &[Key], login: &Login, ctx: &egui::Context, status: &mut String) {
        for tile in &mut self.tiles {
            let wanted = self.tour.is_some() || visible.contains(&tile.key);
            if wanted && tile.suspended {
                tile.suspended = false;
                tile.retries = 0;
                if let Err(e) = tile.restart(login, ctx) {
                    *status = e;
                }
            } else if !wanted && !tile.suspended {
                tile.stream.stop();
                tile.suspended = true;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn close(&mut self, key: Key) {
        if self.audio.as_ref().is_some_and(|a| a.0 == key) {
            self.audio = None;
        }
        self.tiles.retain(|t| t.key != key);
        self.background.retain(|b| b.0 != key);
        for slot in &mut self.slots {
            if *slot == Some(key) {
                *slot = None;
            }
        }
        while self.slots.last() == Some(&None) {
            self.slots.pop();
        }
    }

    pub fn remove_device(&mut self, ip: Ipv4Addr) {
        for key in self.slots.clone().into_iter().flatten().filter(|k| k.0 == ip) {
            self.close(key);
        }
    }

    /// `hidden`: tab lain, layar terkunci, atau jendela diminimalkan. Rekaman tetap jalan.
    pub fn background(&mut self, ctx: &egui::Context, hidden: bool) {
        if !hidden {
            self.away = None;
            return;
        }
        let idle = self.away.get_or_insert_with(Instant::now).elapsed();
        if idle < IDLE {
            if self.tiles.iter().any(|t| !t.suspended) {
                ctx.request_repaint_after(IDLE - idle);
            }
            return;
        }
        for tile in self.tiles.iter_mut().filter(|t| !t.suspended) {
            tile.stream.stop();
            tile.suspended = true;
        }
    }

    /// Hentikan semua; rekaman ditutup dengan benar.
    pub fn close_all(&mut self) {
        self.audio = None;
        self.tiles.clear();
        self.slots.clear();
        self.background.clear();
    }

    pub fn tick(&mut self, status: &mut String) {
        if let Some(message) = self.note.lock().unwrap().take() {
            *status = message;
        }
        if let Some((key, audio)) = &self.audio {
            let state = audio.state();
            if self.audio_seen.as_ref() != Some(&state) {
                match &state {
                    AudioState::Silent => {
                        *status = tf!("Tidak ada suara dari {} CH{} (kamera tanpa mikrofon, atau audio DVR mati)",
                            "No sound from {} CH{} (no microphone, or audio is off in the DVR)", key.0, key.1);
                    }
                    AudioState::Failed(why) => *status = tf!("Audio gagal: {why}", "Audio failed: {why}"),
                    _ => {}
                }
                self.audio_seen = Some(state);
            }
        }
        self.background.retain_mut(|(key, recorder)| {
            let running = recorder.running();
            if !running {
                *status = tf!("Rekaman {} CH{} berhenti sendiri", "Recording {} CH{} stopped by itself", key.0, key.1);
            }
            running
        });
        for tile in &mut self.tiles {
            if tile.recorder.as_mut().is_some_and(|r| !r.running()) {
                tile.recorder = None;
                *status = tf!("Rekaman {} CH{} berhenti sendiri", "Recording {} CH{} stopped by itself", tile.key.0, tile.key.1);
            }
        }
    }

    /// Bawaan stream utama (HD). Mode hemat: HD hanya saat diperbesar atau di-zoom.
    fn adjust_quality(&mut self, ctx: &egui::Context, login: &Login, status: &mut String) {
        for tile in &mut self.tiles {
            let big = self.maximized == Some(tile.key) || self.large.contains(&tile.key);
            // Histeresis: naik di atas 1.5x, turun hanya setelah zoom dilepas.
            let auto = big || tile.zoom.factor > 1.5 || (tile.main && tile.zoom.active());
            let main = tile.quality.unwrap_or(!login.config.saver || auto);
            if main != tile.main {
                tile.main = main;
                tile.url = login.url(tile.key, main);
                tile.retries = 0;
                // Kamera yang dijeda cukup ganti alamat; disambung saat terlihat lagi.
                if tile.suspended {
                    continue;
                }
                if let Err(e) = tile.restart(login, ctx) {
                    *status = e;
                }
            }
        }
    }

    fn snapshot_all(&self, login: &Login, ctx: &egui::Context) -> String {
        let shown = self.tiles.iter().filter(|t| !t.suspended);
        let images = shown.filter_map(|t| Some((t.key, t.pixels.clone()?))).collect();
        save_snapshots(login, images, &self.note, ctx)
    }

    /// Tombol 1-4 pilih layout, panah kiri/kanan ganti halaman.
    fn keys(&mut self, ctx: &egui::Context, pages: usize) {
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        ctx.input(|i| {
            for (key, layout) in [(egui::Key::Num0, 0), (egui::Key::Num1, 1), (egui::Key::Num2, 4),
                (egui::Key::Num3, 9), (egui::Key::Num4, 16)] {
                if i.key_pressed(key) {
                    (self.layout, self.page, self.maximized) = (layout, 0, None);
                }
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                self.page = (self.page + 1) % pages;
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.page = (self.page + pages - 1) % pages;
            }
        });
    }

    fn run_tour(&mut self, ctx: &egui::Context, pages: usize) {
        if let Some(since) = self.tour {
            if since.elapsed() >= TOUR {
                self.page = (self.page + 1) % pages;
                self.tour = Some(Instant::now());
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn reconnect(&mut self, ctx: &egui::Context, login: &Login) {
        for tile in &mut self.tiles {
            // Hanya stream yang pernah tampil; password salah tidak diulang agar akun DVR tidak terkunci.
            let ended = tile.stream.shared.lock().unwrap().ended;
            if tile.suspended || !ended || tile.texture.is_none() || tile.retries >= MAX_RETRY {
                continue;
            }
            let since = *tile.ended_at.get_or_insert_with(Instant::now);
            if since.elapsed() >= retry_delay(tile.retries) {
                tile.retries += 1;
                tile.ended_at = None;
                let _ = tile.restart(login, ctx);
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, pages: usize, login: &Login, status: &mut String) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Layout");
            let fill = if self.layout == 0 { theme::VIOLET } else { theme::WHITE };
            let mut chosen = theme::button(ui, "Auto", fill).clicked().then_some(0);
            for (count, id, en) in layout::ALL {
                let name = t!(id, en);
                if layout::button(ui, count, self.layout == count).on_hover_text(name).clicked() {
                    chosen = Some(count);
                }
            }
            if let Some(count) = chosen {
                (self.layout, self.page, self.maximized) = (count, 0, None);
            }
            if pages > 1 {
                ui.add_space(12.0);
                if theme::button(ui, "<", theme::WHITE).clicked() {
                    self.page = (self.page + pages - 1) % pages;
                }
                ui.strong(format!("{}/{pages}", self.page + 1));
                if theme::button(ui, ">", theme::WHITE).clicked() {
                    self.page = (self.page + 1) % pages;
                }
            }
            ui.add_space(12.0);
            let fill = if self.tour.is_some() { theme::VIOLET } else { theme::WHITE };
            if theme::button(ui, t!("Tur 10 dtk", "Tour 10 s"), fill).on_hover_text(t!("Ganti halaman otomatis", "Switch pages automatically")).clicked() {
                self.tour = self.tour.is_none().then(Instant::now);
            }
            if theme::button(ui, t!("Snapshot semua", "Snapshot all"), theme::SKY).clicked() {
                *status = self.snapshot_all(login, ui.ctx());
            }
            if theme::button(ui, t!("Tutup semua", "Close all"), theme::CORAL).clicked() {
                self.close_all();
            }
        });
        ui.add_space(4.0);
    }

    fn editor(&mut self, ctx: &egui::Context, config: &Config) {
        let Some(key) = self.editing else { return };
        let Some(tile) = self.tiles.iter_mut().find(|t| t.key == key) else {
            self.editing = None;
            return;
        };
        let mut open = true;
        egui::Window::new(tf!("Gambar: {}", "Picture: {}", config.camera_label(key.0, key.1)))
            .id(egui::Id::unique("adjust"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                if tile.adjust.editor(ui) {
                    let mut shared = tile.stream.shared.lock().unwrap();
                    shared.adjust = tile.adjust;
                    // Terapkan juga ke gambar yang sedang tampil.
                    let image = shared.render(&mut History::default());
                    shared.frame = image;
                }
            });
        if !open {
            self.editing = None;
        }
    }

    /// Kotak yang tampil sekarang: (indeks slot, isinya).
    fn visible(&mut self) -> Vec<(usize, Option<Key>)> {
        if self.maximized.is_some_and(|key| !self.slots.contains(&Some(key))) {
            self.maximized = None;
        }
        let all = |i: usize| (i, self.slots.get(i).copied().flatten());
        if let Some(key) = self.maximized {
            return (0..self.slots.len()).map(all).filter(|c| c.1 == Some(key)).collect();
        }
        if self.layout == 0 {
            let mut cells: Vec<_> = (0..self.slots.len()).map(all).filter(|c| c.1.is_some()).collect();
            if cells.is_empty() {
                cells.push((0, None));
            }
            return cells;
        }
        (self.page * self.layout..(self.page + 1) * self.layout).map(all).collect()
    }

    /// `pure` = layar penuh: hanya siaran, tanpa toolbar, bingkai, atau nama.
    pub fn ui(&mut self, ui: &mut egui::Ui, login: &Login, config: &Config, pure: bool, status: &mut String) {
        self.reconnect(ui.ctx(), login);
        let pages = match self.layout {
            0 => 1,
            n => self.slots.len().div_ceil(n).max(1),
        };
        self.page = self.page.min(pages - 1);
        self.keys(ui.ctx(), pages);
        self.run_tour(ui.ctx(), pages);
        self.adjust_quality(ui.ctx(), login, status);
        if !pure {
            self.toolbar(ui, pages, login, status);
        }

        let cells = self.visible();
        let visible: Vec<Key> = cells.iter().filter_map(|c| c.1).collect();
        self.suspend_hidden(&visible, login, ui.ctx(), status);
        let single = self.maximized.is_some();
        // Layout tetap memakai susunannya; Auto dan perbesaran memakai grid biasa.
        let shape = if single || self.layout == 0 { cells.len() } else { self.layout };
        let area = ui.available_rect_before_wrap();
        let rects = layout::rects(shape, area);
        let biggest = rects.iter().map(egui::Rect::area).fold(0.0, f32::max);
        let smallest = rects.iter().map(egui::Rect::area).fold(f32::MAX, f32::min);
        self.large = cells
            .iter()
            .zip(&rects)
            .filter(|(_, r)| rects.len() == 1 || (biggest > smallest * 2.0 && r.area() > smallest * 2.0))
            .filter_map(|((_, key), _)| *key)
            .collect();

        let (mut toggle, mut close, mut dropped) = (None, None, None);
        for ((slot, key), full) in cells.into_iter().zip(rects) {
            let rect = if pure { full } else { full.shrink(4.0) };
            let response = ui.interact(rect, ui.scope_id().with(("cell", slot)), egui::Sense::click_and_drag());
            if let Some(source) = response.dnd_release_payload::<Key>() {
                dropped = Some((*source, slot));
            }
            let target = response.dnd_hover_payload::<Key>().is_some();
            let tile = key.and_then(|k| self.tiles.iter_mut().find(|t| t.key == k));

            let Some(tile) = tile else {
                if !pure {
                    paint_video(ui.painter(), rect, None, Zoom::default().uv(), Some(t!("Kosong", "Empty")));
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, t!("Seret kamera ke sini", "Drag a camera here"),
                        egui::FontId::proportional(15.0), theme::WHITE);
                }
                if target {
                    highlight(ui, rect);
                }
                continue;
            };

            let (frame, ended) = {
                let mut shared = tile.stream.shared.lock().unwrap();
                (shared.frame.take(), shared.ended)
            };
            if let Some(image) = frame {
                // Gambar masuk berarti sambungan pulih; hitungan percobaan diulang.
                tile.retries = 0;
                tile.pixels = Some(image.clone());
                match &mut tile.texture {
                    Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        let name = format!("{}-{}", tile.key.0, tile.key.1);
                        tile.texture = Some(ui.ctx().load_texture(name, image, egui::TextureOptions::LINEAR));
                    }
                }
            }

            tile.zoom.handle(ui, &response, rect);
            // Saat zoom, geser dipakai untuk berpindah area; selain itu untuk memindah kamera.
            if !tile.zoom.active() {
                response.dnd_set_drag_payload(tile.key);
            }

            let state = match (ended, tile.texture.is_some()) {
                (true, true) if tile.retries < MAX_RETRY => t!(" - menyambung ulang...", " - reconnecting..."),
                (true, _) => t!(" - terputus (cek password/channel)", " - disconnected (check password/channel)"),
                (false, false) => t!(" - menyambung...", " - connecting..."),
                _ => "",
            };
            let mut label = config.camera_label(tile.key.0, tile.key.1);
            label.push_str(if tile.main { " HD" } else { " SD" });
            if tile.zoom.active() {
                label.push_str(&format!("  {:.1}x", tile.zoom.factor));
            }
            if !tile.adjust.is_default() {
                label.push_str(t!("  *diatur", "  *adjusted"));
            }
            if tile.recorder.is_some() {
                label.push_str("  [REC]");
            }
            if self.audio.as_ref().is_some_and(|a| a.0 == tile.key) {
                label.push_str("  [SOUND]");
            }
            label.push_str(state);
            let label = (!pure).then_some(label.as_str());
            paint_video(ui.painter(), rect, tile.texture.as_ref(), tile.adjust.orient(tile.zoom.uv()), label);
            if !pure {
                zoom_controls(ui, rect, &mut tile.zoom, slot);
            }
            if target {
                highlight(ui, rect);
            }

            if response.double_clicked() {
                toggle = Some(tile.key);
            }
            response.context_menu(|ui| {
                if ui.button(t!("Atur gambar...", "Adjust picture...")).clicked() {
                    self.editing = Some(tile.key);
                    ui.close();
                }
                ui.horizontal(|ui| {
                    ui.label(t!("Kualitas", "Quality"));
                    for (value, text) in [(None, t!("Bawaan", "Default")), (Some(false), "SD"), (Some(true), "HD")] {
                        if ui.selectable_label(tile.quality == value, text).clicked() {
                            tile.quality = value;
                            ui.close();
                        }
                    }
                });
                if tile.zoom.active() && ui.button("Reset zoom").clicked() {
                    tile.zoom = Zoom::default();
                    ui.close();
                }
                if ui.button("Snapshot").clicked() {
                    let image = tile.pixels.clone().map(|i| (tile.key, i));
                    *status = save_snapshots(login, image.into_iter().collect(), &self.note, ui.ctx());
                    ui.close();
                }
                let text = if tile.recorder.is_some() { t!("Stop rekam", "Stop recording") } else { t!("Rekam (HD)", "Record (HD)") };
                if ui.button(text).clicked() {
                    *status = toggle_record(login, tile);
                    ui.close();
                }
                let playing = self.audio.as_ref().is_some_and(|a| a.0 == tile.key);
                if ui.selectable_label(playing, t!("Suara", "Sound")).clicked() {
                    self.audio = None;
                    self.audio_seen = None;
                    if !playing {
                        let url = login.url(tile.key, tile.main);
                        self.audio = Some((tile.key, Audio::start(login.ffmpeg, &url, 80, ui.ctx().clone())));
                    }
                    ui.close();
                }
                if playing {
                    if let Some((_, audio)) = &self.audio {
                        let mut volume = audio.volume.load(std::sync::atomic::Ordering::Relaxed);
                        if ui.add(egui::Slider::new(&mut volume, 0..=100).text(t!("Volume", "Volume"))).changed() {
                            audio.volume.store(volume, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                }
                if ui.button("PTZ...").clicked() {
                    let (user, pass) = config.credentials(tile.key.0, login.pass);
                    self.ptz = Some(Ptz::open(tile.key.0, tile.key.1, user.into(), pass.into(), ui.ctx().clone()));
                    ui.close();
                }
                if ui.button(t!("Sambung ulang", "Reconnect")).clicked() {
                    tile.retries = 0;
                    if let Err(e) = tile.restart(login, ui.ctx()) {
                        *status = e;
                    }
                    ui.close();
                }
                if ui.button(t!("Tutup", "Close")).clicked() {
                    close = Some(tile.key);
                    ui.close();
                }
            });
        }

        self.editor(ui.ctx(), config);
        if let Some(ptz) = &mut self.ptz {
            let (ip, channel) = ptz.camera();
            let title = config.camera_label(ip, channel);
            let (open, error) = ptz.ui(ui.ctx(), &title);
            if let Some(error) = error {
                *status = error;
            }
            if !open {
                self.ptz = None;
            }
        }

        // Nama kamera mengikuti kursor selama diseret.
        if let Some(key) = egui::DragAndDrop::payload::<Key>(ui.ctx()) {
            if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag"));
                ui.ctx().layer_painter(layer).text(pointer + egui::vec2(14.0, 14.0), egui::Align2::LEFT_TOP,
                    config.camera_label(key.0, key.1), egui::FontId::proportional(16.0), theme::VIOLET);
            }
        }

        if let Some((key, slot)) = dropped {
            let is_new = self.tiles.iter().all(|t| t.key != key);
            place(&mut self.slots, key, slot);
            if is_new {
                if let Err(e) = self.open(ui.ctx(), login, key.0, key.1) {
                    *status = e;
                }
            }
        }
        if let Some(key) = toggle {
            self.maximized = self.maximized.is_none().then_some(key);
        }
        if let Some(key) = close {
            self.close(key);
        }
    }
}

/// Tombol zoom di pojok kotak (muncul saat disorot) dan peta kecil posisi zoom.
fn zoom_controls(ui: &mut egui::Ui, rect: egui::Rect, zoom: &mut Zoom, slot: usize) {
    if zoom.active() {
        let map = egui::Rect::from_min_size(rect.right_top() + egui::vec2(-96.0, 8.0), egui::vec2(88.0, 50.0));
        let uv = zoom.uv();
        let view = egui::Rect::from_min_max(
            map.min + uv.min.to_vec2() * map.size(),
            map.min + uv.max.to_vec2() * map.size(),
        );
        let painter = ui.painter();
        painter.rect(map, 0.0, theme::INK.gamma_multiply(0.7), egui::Stroke::new(2.0, theme::WHITE), egui::StrokeKind::Inside);
        painter.rect_stroke(view, 0.0, egui::Stroke::new(2.0, theme::LIME), egui::StrokeKind::Inside);
    }
    if !ui.rect_contains_pointer(rect) {
        return;
    }
    let mut x = rect.right() - 8.0;
    let current = format!("{:.1}x", zoom.factor);
    for (index, text) in ["+", current.as_str(), "-"].into_iter().enumerate() {
        let width = if index == 1 { 52.0 } else { 34.0 };
        let button = egui::Rect::from_min_max(egui::pos2(x - width, rect.bottom() - 40.0), egui::pos2(x, rect.bottom() - 8.0));
        x -= width + 4.0;
        let response = ui.interact(button, ui.scope_id().with(("zoom", slot, index)), egui::Sense::click());
        let fill = if response.hovered() { theme::LIME } else { theme::WHITE };
        ui.painter().rect(button, 0.0, fill, egui::Stroke::new(2.0, theme::INK), egui::StrokeKind::Inside);
        ui.painter().text(button.center(), egui::Align2::CENTER_CENTER, text, theme::display(14.0), theme::INK);
        if response.clicked() {
            match index {
                0 => zoom.zoom_at(egui::Vec2::splat(0.5), 1.5),
                1 => *zoom = Zoom::default(),
                _ => zoom.zoom_at(egui::Vec2::splat(0.5), 1.0 / 1.5),
            }
        }
    }
}

fn highlight(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(5.0, theme::VIOLET), egui::StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_and_drop_moves_and_swaps() {
        let key = |c| (Ipv4Addr::LOCALHOST, c);
        let mut slots = Vec::new();
        place(&mut slots, key(1), 2);
        assert_eq!(slots, [None, None, Some(key(1))]);
        place(&mut slots, key(2), 2); // kamera baru di kotak berisi
        assert_eq!(slots, [Some(key(1)), None, Some(key(2))]);
        place(&mut slots, key(1), 2); // tukar
        assert_eq!(slots, [Some(key(2)), None, Some(key(1))]);
        place(&mut slots, key(1), 1); // pindah ke kotak kosong
        assert_eq!(slots, [Some(key(2)), Some(key(1)), None]);
    }
}
