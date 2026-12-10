//! Peeping: cukup satu mata untuk menikmati semuanya. Dibuat oleh illustricious.

#[macro_use]
mod i18n;
mod adjust;
mod audio;
mod auth;
mod bg;
mod chrome;
mod config;
mod dvrip;
mod health;
mod layout;
mod live;
mod logo;
mod media;
mod platform;
mod playback;
mod ptz;
mod scan;
mod status;
mod stream;
mod telemetry;
mod theme;
mod timeline;
mod view;

use config::Config;
use eframe::egui;
use scan::Device;
use std::net::Ipv4Addr;
use std::sync::mpsc::{channel, Receiver};

pub const NAME: &str = "Peeping";
fn tagline() -> &'static str {
    t!("Satu mata melihat segalanya.", "One eye sees everything.")
}
const DEVELOPER: &str = "illustricious";

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Live,
    Playback,
    Health,
}

type NamesJob = (Ipv4Addr, Receiver<std::io::Result<Vec<String>>>);

struct App {
    config: Config,
    pass: String,
    manual_ip: String,
    scanning: Option<Receiver<Result<Vec<Device>, String>>>,
    status: String,
    ffmpeg: Option<std::path::PathBuf>,
    tab: Tab,
    fullscreen: bool,
    /// Jendela sedang maximize saat masuk layar penuh.
    was_maximized: bool,
    live: live::Live,
    names: Option<NamesJob>,
    /// Tampilan terakhir yang sudah tercatat, untuk tahu kapan perlu disimpan.
    view: (usize, Vec<Option<(Ipv4Addr, u32)>>),
    logo: Option<egui::TextureHandle>,
    monitor: status::Monitor,
    restore: bool,
    playback: playback::Playback,
    unlocked: bool,
    login_form: auth::LoginForm,
    settings: auth::Settings,
    health: health::Health,
    telemetry: telemetry::Telemetry,
    /// Pesan status terakhir dan kapan munculnya; hilang sendiri.
    notice: (String, std::time::Instant),
}

impl App {
    fn new() -> Self {
        let mut config = Config::load();
        if config.user.is_empty() {
            config.user = std::env::var("DVRUSER").unwrap_or_else(|_| "admin".into());
        }
        i18n::set(config.language.unwrap_or_else(i18n::detect));
        let saved = config.password.as_deref().and_then(platform::unprotect);
        // Buka otomatis hanya dengan password tersimpan, supaya akun DVR tidak terkunci.
        let has_saved = saved.is_some();
        let restore = has_saved && !config.cameras.is_empty();
        let mut live = live::Live::default();
        live.layout = config.layout;
        for dev in &mut config.devices {
            dev.pass = dev.password.as_deref().and_then(platform::unprotect).unwrap_or_default();
        }
        Self {
            view: (config.layout, Vec::new()),
            restore,
            config,
            pass: saved.unwrap_or_else(|| std::env::var("DVRPASS").unwrap_or_default()),
            manual_ip: String::new(),
            scanning: None,
            status: String::new(),
            ffmpeg: stream::find_ffmpeg(),
            tab: Tab::Live,
            fullscreen: false,
            was_maximized: false,
            live,
            names: None,
            logo: None,
            monitor: Default::default(),
            playback: Default::default(),
            unlocked: false,
            login_form: Default::default(),
            settings: Default::default(),
            health: health::Health::new(has_saved),
            telemetry: Default::default(),
            notice: (String::new(), std::time::Instant::now()),
        }
    }

    fn save(&mut self) {
        self.config.password = match self.config.remember {
            true => platform::protect("general", &self.pass),
            false => None,
        };
        for dev in &mut self.config.devices {
            dev.password = match self.config.remember && !dev.user.trim().is_empty() {
                true => platform::protect(&format!("dvr-{}", dev.ip), &dev.pass),
                false => None,
            };
        }
        if let Err(e) = self.config.save() {
            self.status = tf!("Gagal menyimpan konfigurasi: {e}", "Could not save settings: {e}");
        }
    }

    fn open_saved(&mut self, ctx: &egui::Context) {
        self.live.slots = self.config.cameras.clone();
        for (ip, channel) in self.config.cameras.clone().into_iter().flatten() {
            self.open_live(ctx, ip, channel);
        }
    }

    /// Simpan layout dan daftar kamera setiap kali berubah.
    fn track_view(&mut self) {
        let view = (self.live.layout, self.live.slots.clone());
        if view != self.view {
            if view.1 != self.view.1 {
                self.config.cameras = view.1.clone();
            }
            self.config.layout = view.0;
            self.view = view;
            self.save();
        }
    }

    fn fetch_names(&mut self, ctx: &egui::Context, ip: Ipv4Addr) {
        let (user, pass) = self.config.credentials(ip, &self.pass);
        let (user, pass) = (user.to_string(), pass.to_string());
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let addr = std::net::SocketAddr::from((ip, 34567));
            let _ = tx.send(dvrip::Session::login(addr, &user, &pass).and_then(|mut s| s.channel_names()));
            ctx.request_repaint();
        });
        self.names = Some((ip, rx));
        self.status = t!("Mengambil nama kamera...", "Fetching camera names...").into();
    }

    fn poll_names(&mut self) {
        let Some((ip, result)) = self.names.as_ref().and_then(|(ip, rx)| Some((*ip, rx.try_recv().ok()?))) else {
            return;
        };
        self.names = None;
        match result {
            Ok(names) => {
                if let Some(dev) = self.config.devices.iter_mut().find(|d| d.ip == ip) {
                    dev.channels = (names.len() as u32).clamp(1, 64);
                    dev.names = names;
                    self.status = t!("Nama kamera diperbarui", "Camera names updated").into();
                    self.save();
                }
            }
            Err(e) => self.status = tf!("Gagal mengambil nama: {e}", "Could not get names: {e}"),
        }
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(scan::scan());
            ctx.request_repaint();
        });
        self.scanning = Some(rx);
        self.status = t!("Scanning jaringan...", "Scanning the network...").into();
    }

    fn poll_scan(&mut self) {
        let Some(result) = self.scanning.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.scanning = None;
        match result {
            Ok(found) => {
                self.status = tf!("{} perangkat ditemukan", "{} devices found", found.len());
                scan::merge(&mut self.config.devices, found);
                self.save();
            }
            Err(e) => self.status = e,
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        theme::title(ui, "LOGIN DVR");
        egui::Grid::new("login").num_columns(2).show(ui, |ui| {
            ui.label("User");
            if ui.text_edit_singleline(&mut self.config.user).lost_focus() {
                self.save();
            }
            ui.end_row();
            ui.label("Pass");
            if ui.add(egui::TextEdit::singleline(&mut self.pass).password(true)).lost_focus() {
                self.save();
            }
            ui.end_row();
        });
        if platform::CAN_REMEMBER && ui.checkbox(&mut self.config.remember, t!("Ingat password", "Remember password")).changed() {
            self.save();
        }
        ui.separator();
        theme::title(ui, "PERANGKAT");
        let label = if self.scanning.is_some() { t!("Scanning...", "Scanning...") } else { "Auto scan" };
        if theme::button(ui, label, theme::LIME).clicked() && self.scanning.is_none() {
            self.start_scan(ui.ctx());
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.manual_ip).hint_text(t!("IP manual", "Manual IP")).desired_width(130.0));
            if ui.button(t!("Tambah", "Add")).clicked() {
                match self.manual_ip.trim().parse::<Ipv4Addr>() {
                    Ok(ip) if self.config.devices.iter().all(|d| d.ip != ip) => {
                        self.config.devices.push(Device::new(ip, "DVR", 4));
                        self.manual_ip.clear();
                        self.save();
                    }
                    Ok(_) => self.status = t!("IP sudah ada", "IP already added").into(),
                    Err(_) => self.status = t!("IP tidak valid", "Invalid IP").into(),
                }
            }
        });

        let mut open = Vec::new();
        let mut remove = None;
        let mut changed = false;
        let mut fetch = None;
        let mut close = None;
        let mut relogin = None;
        let tab = self.tab;
        // Scrollbar tetap terlihat, bukan hanya saat disorot.
        let bar = egui::scroll_area::ScrollBarVisibility::AlwaysVisible;
        egui::ScrollArea::vertical().scroll_bar_visibility(bar).show(ui, |ui| {
            for dev in &mut self.config.devices {
                let (dot, state) = match self.monitor.online(dev.ip) {
                    Some(true) => (theme::LIME, "online"),
                    Some(false) => (theme::CORAL, "offline"),
                    None => (theme::PAPER, t!("mengecek", "checking")),
                };
                theme::card(theme::WHITE).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, response) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().rect(rect, 0.0, dot, egui::Stroke::new(2.0, theme::INK), egui::StrokeKind::Inside);
                    response.on_hover_text(state);
                    ui.label(egui::RichText::new(&dev.name).font(theme::display(13.0)));
                });
                let watched = (1..=dev.channels).filter(|&c| self.live.is_open((dev.ip, c))).count();
                let header = match watched {
                    0 => dev.ip.to_string(),
                    n => tf!("{}  ({n} dipantau)", "{}  ({n} watched)", dev.ip),
                };
                egui::CollapsingHeader::new(header)
                    .id_salt(dev.ip)
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(t!("Jumlah channel", "Channels"));
                            changed |= ui.add(egui::DragValue::new(&mut dev.channels).range(1..=64)).changed();
                        });
                        if tab == Tab::Live && theme::button(ui, t!("Buka semua", "Open all"), theme::SKY).clicked() {
                            open.extend((1..=dev.channels).map(|c| (dev.ip, c)));
                        }
                        for c in 1..=dev.channels {
                            let index = c as usize - 1;
                            ui.horizontal(|ui| {
                                let watching = self.live.is_open((dev.ip, c));
                                let mut button = egui::Button::new(format!("CH{c}")).sense(egui::Sense::click_and_drag());
                                if watching {
                                    button = button.fill(theme::LIME);
                                }
                                let source = ui.add(button).on_hover_text(t!("Klik: ganti tampilan. Seret: tambahkan ke kotak", "Click: replace the view. Drag: add to a cell"));
                                if watching {
                                    source.context_menu(|ui| {
                                        if ui.button(t!("Tutup siaran", "Close stream")).clicked() {
                                            close = Some((dev.ip, c));
                                            ui.close();
                                        }
                                    });
                                }
                                source.dnd_set_drag_payload((dev.ip, c));
                                if source.clicked() {
                                    open.push((dev.ip, c));
                                }
                                let mut name = dev.names.get(index).cloned().unwrap_or_default();
                                let field = egui::TextEdit::singleline(&mut name).hint_text(t!("nama kamera", "camera name"));
                                let response = ui.add(field.desired_width(140.0));
                                if response.changed() {
                                    dev.names.resize(dev.names.len().max(index + 1), String::new());
                                    dev.names[index] = name;
                                }
                                changed |= response.lost_focus();
                            });
                        }
                        ui.collapsing(t!("Login khusus DVR ini", "Separate login for this DVR"), |ui| {
                            ui.label(t!("Kosongkan user untuk pakai login umum.", "Leave the user empty to use the shared login."));
                            let user = ui.add(egui::TextEdit::singleline(&mut dev.user).hint_text("user"));
                            let field = egui::TextEdit::singleline(&mut dev.pass).password(true).hint_text("password");
                            let pass = ui.add(field);
                            if user.lost_focus() || pass.lost_focus() {
                                changed = true;
                            }
                            if user.changed() || pass.changed() {
                                relogin = Some(dev.ip);
                            }
                        });
                        if ui.button(t!("Ambil nama dari DVR", "Get names from DVR")).clicked() {
                            fetch = Some(dev.ip);
                        }
                        if ui.small_button(t!("Hapus perangkat", "Remove device")).clicked() {
                            remove = Some(dev.ip);
                        }
                    });
                });
            }
        });
        if let Some(ip) = remove {
            self.config.devices.retain(|d| d.ip != ip);
            self.live.remove_device(ip);
            changed = true;
        }
        if changed {
            self.save();
        }
        if let Some(key) = close {
            self.live.close(key);
        }
        if let Some(ip) = relogin {
            self.health.retry(ip);
        }
        if let Some(ip) = fetch {
            self.fetch_names(ui.ctx(), ip);
        }
        match self.tab {
            Tab::Live if !open.is_empty() => {
                self.live.replace(&open);
                for (ip, c) in open {
                    self.open_live(ui.ctx(), ip, c);
                }
            }
            Tab::Playback => open.into_iter().for_each(|(ip, c)| self.playback.select(ip, c)),
            Tab::Live | Tab::Health => {}
        }
    }

    fn open_live(&mut self, ctx: &egui::Context, ip: Ipv4Addr, channel: u32) {
        let Some(ffmpeg) = &self.ffmpeg else { return };
        let login = live::Login { ffmpeg, config: &self.config, pass: &self.pass };
        if let Err(e) = self.live.open(ctx, &login, ip, channel) {
            self.status = e;
        }
    }

    /// Jendela tanpa bingkai yang di-maximize tetap menutupi taskbar setelah keluar
    /// layar penuh, jadi maximize dilepas dulu lalu dipasang lagi.
    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        use egui::ViewportCommand as Command;
        self.fullscreen = on;
        if on {
            self.was_maximized = ctx.input(|i| i.viewport().maximized == Some(true));
            if self.was_maximized {
                ctx.send_viewport_cmd(Command::Maximized(false));
            }
            ctx.send_viewport_cmd(Command::Fullscreen(true));
        } else {
            ctx.send_viewport_cmd(Command::Fullscreen(false));
            if self.was_maximized {
                ctx.send_viewport_cmd(Command::Maximized(true));
            }
        }
    }

    fn toggle_sidebar(&mut self) {
        self.config.hide_sidebar = !self.config.hide_sidebar;
        self.save();
    }

    fn logo_texture(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        self.logo
            .get_or_insert_with(|| {
                let image = egui::ColorImage::from_rgba_unmultiplied([192, 192], &logo::rgba(192));
                ctx.load_texture("logo", image, egui::TextureOptions::LINEAR)
            })
            .clone()
    }

    fn lock_screen(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top").frame(theme::title_bar()).show(ui, |ui| {
            chrome::drag_area(ui);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("PEEPING").font(theme::display(16.0)).color(theme::LIME));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), chrome::window_buttons);
            });
        });
        let logo = self.logo_texture(ui.ctx());
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            bg::paint(ui, ui.max_rect());
            self.unlocked = self.login_form.ui(ui, &mut self.config.account, &logo);
            if self.unlocked {
                self.save();
            }
        });
        chrome::resize_edges(ui.ctx());
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.visuals_mut().override_text_color = Some(theme::PAPER);
        chrome::drag_area(ui);
        let row = egui::vec2(ui.available_width(), 30.0);
        ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let arrow = if self.config.hide_sidebar { ">>" } else { "<<" };
            if theme::button(ui, arrow, theme::WHITE).on_hover_text(t!("Panel perangkat (Ctrl+B)", "Device panel (Ctrl+B)")).clicked() {
                self.toggle_sidebar();
            }
            let logo = self.logo_texture(ui.ctx());
            // Muka tombol berada 2 px di atas tengah baris (sisanya bayangan); logo dan nama ikut.
            let lift = egui::vec2(0.0, -2.0);
            let (slot, _) = ui.allocate_exact_size(egui::vec2(24.0, 30.0), egui::Sense::hover());
            let full = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            let icon = egui::Rect::from_center_size(slot.center() + lift, egui::vec2(24.0, 24.0));
            ui.painter().image(logo.id(), icon, full, egui::Color32::WHITE);
            // Satu label agar nama dan tagline berdiri di garis dasar yang sama.
            let mut brand = egui::text::LayoutJob::default();
            let part = |font, color| egui::TextFormat { font_id: font, color, valign: egui::Align::BOTTOM, ..Default::default() };
            brand.append("PEEPING", 0.0, part(theme::display(17.0), theme::LIME));
            // Tagline disembunyikan bila jendela sempit.
            if ui.ctx().content_rect().width() >= 1150.0 {
                brand.append(tagline(), 8.0, part(egui::FontId::proportional(13.0), theme::PAPER));
            }
            let text = ui.painter().layout_job(brand);
            let (slot, _) = ui.allocate_exact_size(egui::vec2(text.size().x, 30.0), egui::Sense::hover());
            ui.painter().galley(slot.left_center() + lift - egui::vec2(0.0, text.size().y / 2.0), text, theme::PAPER);
            ui.add_space(16.0);
            for (tab, text) in [(Tab::Live, "LIVE"), (Tab::Playback, "PLAYBACK"), (Tab::Health, t!("KESEHATAN", "HEALTH"))] {
                let fill = if self.tab == tab { theme::VIOLET } else { theme::WHITE };
                let problems = if tab == Tab::Health { self.health.problems(&self.config) } else { 0 };
                let (text, fill) = match problems {
                    0 => (text.to_string(), fill),
                    n => (format!("{text} ({n})"), theme::CORAL),
                };
                if theme::button(ui, &text, fill).clicked() {
                    self.tab = tab;
                }
            }
            ui.add_space(16.0);
            if theme::button(ui, t!("Folder hasil", "Output folder"), theme::WHITE).clicked() {
                let dir = media::output_dir();
                let opened = std::fs::create_dir_all(&dir).and_then(|_| platform::open_folder(&dir));
                if let Err(e) = opened {
                    self.status = e.to_string();
                }
            }
            if theme::button(ui, t!("Pengaturan", "Settings"), theme::WHITE).clicked() {
                self.settings.open = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), chrome::window_buttons);
        });
    }
}

impl eframe::App for App {
    /// Pekerjaan yang harus tetap jalan walau jendela diminimalkan atau terkunci.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        i18n::set(self.config.language.unwrap_or_else(i18n::detect));
        self.poll_scan();
        self.poll_names();
        self.monitor.watch(self.config.devices.iter().map(|d| d.ip));
        self.health.tick(ctx, &self.config, &self.pass, &mut self.status);
        self.live.tick(&mut self.status);
        self.playback.poll(&mut self.status);
        let away = !self.unlocked || ctx.input(|i| i.viewport().minimized == Some(true));
        self.live.background(ctx, away || self.tab != Tab::Live);
        self.playback.background(away || self.tab != Tab::Playback);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.unlocked {
            return self.lock_screen(ui);
        }
        let toggle = ctx.input(|i| {
            i.key_pressed(egui::Key::F11) || (self.fullscreen && i.key_pressed(egui::Key::Escape))
        });
        if toggle {
            self.set_fullscreen(&ctx, !self.fullscreen);
        }

        if std::mem::take(&mut self.restore) {
            self.open_saved(ui.ctx());
        }

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::B)) {
            self.toggle_sidebar();
        }

        if !self.fullscreen {
            egui::Panel::top("top").frame(theme::title_bar()).show(ui, |ui| self.top_bar(ui));
            egui::Panel::bottom("status").frame(theme::bar(theme::INK)).show(ui, |ui| {
                ui.visuals_mut().override_text_color = Some(theme::PAPER);
                ui.horizontal(|ui| {
                    if self.ffmpeg.is_none() {
                        ui.strong(t!("ffmpeg belum ada.", "ffmpeg not found."));
                    }
                    let t = self.telemetry.sample();
                    let online = self.config.devices.iter().filter(|d| self.monitor.online(d.ip) == Some(true)).count();
                    ui.label(format!(
                        "Video {}  |  CPU {:.0}%  |  RAM {} MB  |  ffmpeg {}  |  DVR {online}/{}",
                        telemetry::speed(t.down),
                        t.cpu,
                        t.ram / (1 << 20),
                        t.ffmpeg,
                        self.config.devices.len(),
                    ))
                    .on_hover_text(t!("Hanya Peeping beserta ffmpeg. Video: data siaran dan playback dari DVR (rekam live tidak dihitung)", "Peeping and its ffmpeg only. Video: live and playback data from the DVRs (live recording is not counted)"));
                    if self.notice.0 != self.status {
                        self.notice = (self.status.clone(), std::time::Instant::now());
                    }
                    if !self.status.is_empty() && self.notice.1.elapsed().as_secs() < 8 {
                        ui.separator();
                        ui.add(egui::Label::new(&self.status).truncate()).on_hover_text(&self.status);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(tf!("{NAME} {} oleh {DEVELOPER}", "{NAME} {} by {DEVELOPER}", env!("CARGO_PKG_VERSION")));
                    });
                });
            });
            if !self.config.hide_sidebar {
                egui::Panel::left("devices")
                    .frame(theme::bar(theme::PAPER))
                    .default_size(250.0)
                    .show(ui, |ui| self.sidebar(ui));
            }
        }

        let mut restore = false;
        let mut back = false;
        let mut ignored_changed = false;
        let pure = self.fullscreen;
        // Tab Kesehatan berisi teks gelap, jadi latarnya tidak ikut dihitamkan.
        let frame = match pure && self.tab != Tab::Health {
            true => egui::Frame::new().fill(egui::Color32::BLACK),
            false => theme::bar(theme::PAPER),
        };
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            if self.tab == Tab::Health {
                ignored_changed = self.health.ui(ui, &mut self.config, &self.pass);
                return;
            }
            let Some(ffmpeg) = &self.ffmpeg else {
                self.ffmpeg = ffmpeg_help(ui);
                return;
            };
            let login = live::Login { ffmpeg, config: &self.config, pass: &self.pass };
            match self.tab {
                Tab::Live => {
                    let saved = self.config.cameras.iter().flatten().count();
                    if !pure && self.live.has_previous() {
                        if theme::button(ui, t!("Kembali ke tampilan sebelumnya", "Back to the previous view"), theme::SKY).clicked() {
                            back = true;
                        }
                    }
                    if !pure && self.live.is_empty() && saved > 0 {
                        let text = tf!("Buka tampilan terakhir ({saved} kamera)", "Open the last view ({saved} cameras)");
                        restore = theme::button(ui, &text, theme::LIME).clicked();
                    }
                    self.live.ui(ui, &login, &self.config, pure, &mut self.status)
                }
                Tab::Playback => self.playback.ui(ui, &login, &self.config, pure, &mut self.status),
                Tab::Health => {}
            }
        });
        if ignored_changed {
            self.save();
        }
        if back {
            for (ip, channel) in self.live.go_back() {
                self.open_live(&ctx, ip, channel);
            }
        }
        if restore {
            self.open_saved(&ctx);
        }
        if self.settings.open {
            let before = (self.config.saver, self.config.language);
            let (account, lock) =
                self.settings.ui(&ctx, self.config.account.as_ref(), &mut self.config.saver, &mut self.config.language);
            if before != (self.config.saver, self.config.language) {
                self.save();
            }
            if account.is_some() {
                self.config.account = account;
                self.save();
            }
            if lock {
                self.unlocked = false;
                if self.fullscreen {
                    self.set_fullscreen(&ctx, false);
                }
            }
        }
        if !self.fullscreen {
            chrome::resize_edges(&ctx);
        }
        self.track_view();
    }

    fn on_exit(&mut self) {
        self.save();
        self.live.close_all();
        self.playback = Default::default();
        media::wait_recorders();
    }
}

/// Petunjuk saat ffmpeg belum dipasang; mengembalikan lokasinya bila sudah ketemu.
fn ffmpeg_help(ui: &mut egui::Ui) -> Option<std::path::PathBuf> {
    let mut found = None;
    theme::card(theme::WHITE).show(ui, |ui| {
        theme::title(ui, t!("PASANG FFMPEG DULU", "INSTALL FFMPEG FIRST"));
        ui.label(t!("Peeping memakai ffmpeg untuk menampilkan video, dan ffmpeg tidak ikut di installer.", "Peeping uses ffmpeg to show video, and ffmpeg is not part of the installer."));
        let (shell, command) = if cfg!(windows) {
            ("PowerShell", "winget install Gyan.FFmpeg")
        } else if cfg!(target_os = "macos") {
            ("Terminal", "brew install ffmpeg")
        } else {
            ("Terminal", "sudo apt install ffmpeg")
        };
        ui.label(tf!("Cara cepat, jalankan di {shell}:", "Quick way, run this in {shell}:"));
        ui.code(command);
        if ui.button(t!("Salin perintah", "Copy command")).clicked() {
            ui.ctx().copy_text(command.into());
        }
        if cfg!(windows) {
            ui.label(t!("Atau unduh dari https://www.gyan.dev/ffmpeg/builds/ lalu salin ffmpeg.exe ke folder:", "Or download it from https://www.gyan.dev/ffmpeg/builds/ and copy ffmpeg.exe to this folder:"));
        } else {
            ui.label(t!("Atau taruh program ffmpeg di folder ini (atau di PATH):", "Or put the ffmpeg program in this folder (or on PATH):"));
        }
        ui.code(platform::data_dir().display().to_string());
        ui.label(t!("Kalau sudah dipasang tapi belum ketemu, tutup lalu buka lagi Peeping.", "If it is installed but not found, close and reopen Peeping."));
        if theme::button(ui, t!("Cari ulang", "Search again"), theme::LIME).clicked() {
            found = stream::find_ffmpeg();
        }
    });
    found
}

/// Tanpa jendela konsol, crash hilang tanpa jejak; catat ke folder data.
fn log_crashes() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let dir = platform::data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let line = format!("{} {info}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        let file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("crash.log"));
        let _ = file.and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
        default(info);
    }));
}

pub fn run() -> eframe::Result {
    log_crashes();
    // `cargo run -- --scan` : cetak hasil scan tanpa membuka jendela.
    if std::env::args().any(|a| a == "--scan") {
        match scan::scan() {
            Ok(list) => list.iter().for_each(|d| println!("{:<15} {} ch  {}", d.ip, d.channels, d.name)),
            Err(e) => eprintln!("{e}"),
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([900.0, 560.0])
            .with_decorations(false)
            .with_icon(egui::IconData { rgba: logo::rgba(128), width: 128, height: 128 }),
        ..Default::default()
    };
    eframe::run_native(
        NAME,
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            let mut app = App::new();
            app.monitor = status::Monitor::start(cc.egui_ctx.clone());
            app.telemetry = telemetry::Telemetry::start(cc.egui_ctx.clone());
            Ok(Box::new(app))
        }),
    )
}
