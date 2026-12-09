//! Pengaturan yang disimpan ke disk. Password hanya disimpan dalam bentuk terenkripsi.
use crate::platform;
use crate::scan::Device;
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub user: String,
    pub devices: Vec<Device>,
    pub remember: bool,
    pub password: Option<String>,
    /// Jumlah kotak per halaman, 0 = otomatis.
    pub layout: usize,
    /// Isi kotak layout terakhir kali: (IP, channel), null = kotak kosong.
    pub cameras: Vec<Option<(Ipv4Addr, u32)>>,
    pub hide_sidebar: bool,
    /// Mode hemat: SD di grid, HD hanya saat besar atau di-zoom. Bawaan: semua HD.
    pub saver: bool,
    /// None = follow the system language.
    pub language: Option<crate::i18n::Lang>,
    /// Channel yang tidak dipakai, tidak dihitung di pemeriksaan kesehatan.
    pub ignored: Vec<(Ipv4Addr, u32)>,
    /// None = akun bawaan.
    pub account: Option<crate::auth::Account>,
}

fn path() -> PathBuf {
    platform::data_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        // Lokasi lama ("peeping", "vms-rust") dibaca sekali; simpanan berikutnya ke lokasi baru.
        let old = |name: &str| platform::config_base().join(name).join("config.json");
        let Some((file, bytes)) = [path(), old("peeping"), old("vms-rust")]
            .into_iter()
            .find_map(|p| std::fs::read(&p).ok().map(|b| (p, b)))
        else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            // File rusak disisihkan, jangan sampai tertimpa pengaturan kosong.
            let _ = std::fs::rename(&file, file.with_extension("rusak.json"));
            Self::default()
        })
    }

    pub fn save(&self) -> io::Result<()> {
        std::fs::create_dir_all(platform::data_dir())?;
        // Tulis ke file sementara dulu agar mati listrik tidak merusak pengaturan.
        let temp = path().with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temp, path())
    }

    /// Login untuk satu DVR: khusus bila user-nya diisi, selain itu login umum.
    pub fn credentials<'a>(&'a self, ip: Ipv4Addr, pass: &'a str) -> (&'a str, &'a str) {
        match self.devices.iter().find(|d| d.ip == ip && !d.user.trim().is_empty()) {
            Some(d) => (d.user.trim(), &d.pass),
            None => (&self.user, pass),
        }
    }

    /// Nama kamera, atau "IP CHn" bila belum diberi nama.
    pub fn camera_label(&self, ip: Ipv4Addr, channel: u32) -> String {
        self.devices
            .iter()
            .find(|d| d.ip == ip)
            .and_then(|d| d.names.get(channel as usize - 1))
            .filter(|n| !n.trim().is_empty())
            .map_or_else(|| format!("{ip} CH{channel}"), |n| n.trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_old_config_and_names_cameras() {
        let old = r#"{"user":"a","devices":[{"ip":"10.0.0.1","name":"X","channels":4}]}"#;
        let mut config: Config = serde_json::from_str(old).unwrap();
        let ip = Ipv4Addr::new(10, 0, 0, 1);
        assert_eq!(config.camera_label(ip, 2), "10.0.0.1 CH2");
        config.devices[0].names = vec![String::new(), "Lobi".into()];
        assert_eq!(config.camera_label(ip, 2), "Lobi");
        assert!(!config.remember && config.cameras.is_empty());
        assert_eq!(config.credentials(ip, "umum"), ("a", "umum"));
        (config.devices[0].user, config.devices[0].pass) = ("bpds".into(), "khusus".into());
        assert_eq!(config.credentials(ip, "umum"), ("bpds", "khusus"));
        // Password terbuka tidak boleh ikut tersimpan.
        assert!(!serde_json::to_string(&config).unwrap().contains("khusus"));
    }
}
