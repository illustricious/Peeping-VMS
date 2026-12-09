//! Login aplikasi. Password disimpan sebagai hash Argon2 dengan salt, bukan teks asli.
//! Ini mengunci tampilan aplikasi, bukan mengenkripsi data di disk.
use crate::i18n::Lang;
use crate::theme;
use eframe::egui;
use std::time::{Duration, Instant};


#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Account {
    pub user: String,
    salt: [u8; 16],
    hash: [u8; 32],
}

fn derive(pass: &str, salt: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    argon2::Argon2::default().hash_password_into(pass.as_bytes(), salt, &mut out).ok()?;
    Some(out)
}

impl Account {
    pub fn new(user: &str, pass: &str) -> Option<Self> {
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).ok()?;
        Some(Self { user: user.into(), salt, hash: derive(pass, &salt)? })
    }

    fn matches(&self, pass: &str) -> bool {
        derive(pass, &self.salt) == Some(self.hash)
    }
}

/// Akun baru dari isian pengguna.
fn create(user: &str, pass: &str, repeat: &str) -> Result<Account, &'static str> {
    if user.trim().is_empty() {
        Err(t!("User belum diisi", "Enter a user"))
    } else if pass.chars().count() < 4 {
        Err(t!("Password minimal 4 karakter", "The password needs at least 4 characters"))
    } else if pass != repeat {
        Err(t!("Ulangan password tidak sama", "The passwords do not match"))
    } else {
        Account::new(user.trim(), pass).ok_or(t!("Gagal membuat hash password", "Could not hash the password"))
    }
}

fn verify(account: &Account, user: &str, pass: &str) -> bool {
    account.user == user && account.matches(pass)
}

fn field(ui: &mut egui::Ui, label: &str, text: &mut String, secret: bool) -> egui::Response {
    ui.label(egui::RichText::new(label).font(theme::display(12.0)));
    let edit = egui::TextEdit::singleline(text).password(secret).desired_width(f32::INFINITY);
    ui.add(edit.margin(egui::Margin::same(8)))
}

#[derive(Default)]
pub struct LoginForm {
    user: String,
    pass: String,
    repeat: String,
    error: String,
    failures: u32,
    blocked_until: Option<Instant>,
}

impl LoginForm {
    /// true bila berhasil masuk. Tanpa akun, formulir ini membuat akun pertama.
    pub fn ui(&mut self, ui: &mut egui::Ui, account: &mut Option<Account>, logo: &egui::TextureHandle) -> bool {
        let mut ok = false;
        let first = account.is_none();
        let space = (ui.available_height() - if first { 510.0 } else { 430.0 }).max(0.0) / 2.0;
        ui.vertical_centered(|ui| {
            ui.add_space(space);
            theme::card(theme::WHITE).inner_margin(egui::Margin::same(26)).show(ui, |ui| {
                ui.set_width(300.0);
                ui.vertical_centered(|ui| {
                    ui.image((logo.id(), egui::vec2(96.0, 96.0)));
                    ui.label(egui::RichText::new("PEEPING").font(theme::display(30.0)));
                    ui.label(egui::RichText::new(crate::tagline()).size(13.0));
                });
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    if first {
                        ui.label(t!("Pertama kali: buat user dan password aplikasi.", "First time: create an app user and password."));
                    }
                    let user = field(ui, t!("USER", "USER"), &mut self.user, false);
                    let pass = field(ui, "PASSWORD", &mut self.pass, true);
                    let repeat = first.then(|| field(ui, t!("ULANGI PASSWORD", "REPEAT PASSWORD"), &mut self.repeat, true));
                    let left = user.lost_focus() || pass.lost_focus() || repeat.is_some_and(|r| r.lost_focus());
                    let enter = left && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(8.0);
                    let text = if first { t!("BUAT AKUN", "CREATE ACCOUNT") } else { t!("MASUK", "LOG IN") };
                    let clicked = theme::button(ui, text, theme::LIME).clicked();
                    if (clicked || enter) && self.blocked_until.is_none_or(|t| t <= Instant::now()) {
                        let mut problem = t!("User atau password salah", "Wrong user or password");
                        match account {
                            Some(a) => ok = verify(a, self.user.trim(), &self.pass),
                            None => match create(&self.user, &self.pass, &self.repeat) {
                                Ok(a) => (*account, ok) = (Some(a), true),
                                Err(e) => problem = e,
                            },
                        }
                        if ok {
                            *self = Self::default();
                        } else if first {
                            self.error = problem.into();
                        } else {
                            self.failures += 1;
                            self.pass.clear();
                            self.error = problem.into();
                            // Perlambat tebakan beruntun.
                            if self.failures >= 3 {
                                self.blocked_until = Some(Instant::now() + Duration::from_secs(5));
                                self.error = t!("Terlalu banyak percobaan, tunggu 5 detik", "Too many attempts, wait 5 seconds").into();
                            }
                        }
                    }
                    ui.colored_label(theme::CORAL, &self.error);
                });
            });
        });
        ok
    }
}

#[derive(Default)]
pub struct Settings {
    pub open: bool,
    old: String,
    new: String,
    repeat: String,
    message: String,
}

fn change(account: Option<&Account>, old: &str, new: &str, repeat: &str) -> Result<Account, &'static str> {
    match account {
        Some(a) if a.matches(old) => create(&a.user, new, repeat),
        _ => Err(t!("Password lama salah", "The old password is wrong")),
    }
}

impl Settings {
    /// Mengembalikan (akun baru bila password diganti, true bila diminta mengunci).
    pub fn ui(&mut self, ctx: &egui::Context, account: Option<&Account>, saver: &mut bool, language: &mut Option<Lang>) -> (Option<Account>, bool) {
        let (mut changed, mut lock) = (None, false);
        let mut open = self.open;
        egui::Window::new(t!("Pengaturan", "Settings"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(280.0);
                theme::title(ui, "LIVE VIEW");
                ui.checkbox(saver, t!("Mode hemat (SD di grid)", "Saver mode (SD in the grid)"))
                    .on_hover_text(t!("Bawaan semua HD. Nyalakan bila PC atau jaringan terasa berat", "Everything is HD by default. Turn this on if the PC or network struggles"));
                ui.separator();
                theme::title(ui, "LANGUAGE / BAHASA");
                let current = language.unwrap_or_else(crate::i18n::detect);
                ui.horizontal(|ui| {
                    for (lang, name) in [(Lang::Indonesian, "Bahasa Indonesia"), (Lang::English, "English")] {
                        let fill = if current == lang { theme::LIME } else { theme::WHITE };
                        if theme::button(ui, name, fill).clicked() {
                            *language = Some(lang);
                        }
                    }
                });
                ui.separator();
                theme::title(ui, t!("GANTI PASSWORD APLIKASI", "CHANGE APP PASSWORD"));
                field(ui, t!("PASSWORD LAMA", "OLD PASSWORD"), &mut self.old, true);
                field(ui, t!("PASSWORD BARU", "NEW PASSWORD"), &mut self.new, true);
                field(ui, t!("ULANGI PASSWORD BARU", "REPEAT NEW PASSWORD"), &mut self.repeat, true);
                if theme::button(ui, t!("Simpan", "Save"), theme::LIME).clicked() {
                    match change(account, &self.old, &self.new, &self.repeat) {
                        Ok(a) => {
                            changed = Some(a);
                            self.message = t!("Password diganti", "Password changed").into();
                            self.old.clear();
                            self.new.clear();
                            self.repeat.clear();
                        }
                        Err(e) => self.message = e.into(),
                    }
                }
                ui.label(&self.message);
                ui.separator();
                lock = theme::button(ui, t!("Kunci aplikasi", "Lock app"), theme::CORAL).clicked();
            });
        self.open = open && !lock;
        if !self.open {
            *self = Self::default();
        }
        (changed, lock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_account_then_changes_password() {
        assert!(create(" ", "rahasia", "rahasia").is_err());
        assert!(create("budi", "abc", "abc").is_err());
        let first = create(" budi ", "rahasia", "rahasia").ok().unwrap();
        assert!(verify(&first, "budi", "rahasia"));
        assert!(change(Some(&first), "salah", "baru1", "baru1").is_err());
        assert!(change(Some(&first), "rahasia", "baru1", "baru2").is_err());
        let second = change(Some(&first), "rahasia", "baru1", "baru1").ok().unwrap();
        assert!(verify(&second, "budi", "baru1") && !verify(&second, "budi", "rahasia"));
    }
}
