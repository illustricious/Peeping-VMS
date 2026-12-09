//! Semua hal yang berbeda antar sistem operasi dikumpulkan di sini.
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const FFMPEG: &str = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

/// Penyimpanan password terenkripsi baru tersedia di Windows.
pub const CAN_REMEMBER: bool = cfg!(windows);

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home() -> PathBuf {
    env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default()
}

/// Folder induk untuk konfigurasi.
pub fn config_base() -> PathBuf {
    if cfg!(windows) {
        env_dir("APPDATA").unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support")
    } else {
        env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config"))
    }
}

/// Folder data aplikasi: konfigurasi, diagnosa, dan catatan crash.
pub fn data_dir() -> PathBuf {
    config_base().join("illustricious").join("Peeping")
}

/// Ikat proses pembantu ke aplikasi: bila aplikasi mati paksa, Windows ikut mematikannya.
/// Tanpa ini ffmpeg perekam bisa terus berjalan sendiri.
pub fn adopt(_child: &std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let job = *JOB.get_or_init(|| {
            // SAFETY: job tanpa nama; struktur batas diisi nol lalu satu flag.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(job, JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(), size_of_val(&limits) as u32);
                job as usize
            }
        });
        // SAFETY: handle proses milik `_child` masih terbuka; job hidup selama aplikasi.
        unsafe { AssignProcessToJobObject(job as _, _child.as_raw_handle().cast()) };
    }
}

/// Folder induk untuk snapshot dan rekaman.
pub fn videos_dir() -> PathBuf {
    home().join(if cfg!(target_os = "macos") { "Movies" } else { "Videos" })
}

pub fn open_folder(dir: &Path) -> io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(program).arg(dir).spawn().map(|_| ())
}

/// Cegah jendela konsol muncul saat menjalankan program pembantu.
pub fn hide_console(_cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

/// Enkripsi dengan DPAPI: hanya akun Windows yang sama di PC ini yang bisa membuka.
#[cfg(windows)]
mod secret {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn run(input: &[u8], protect: bool) -> Option<Vec<u8>> {
        let source = CRYPT_INTEGER_BLOB { cbData: input.len().try_into().ok()?, pbData: input.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let none = std::ptr::null_mut();
        // SAFETY: `source` menunjuk `input` yang hidup selama panggilan; `out` diisi Windows.
        let ok = unsafe {
            if protect {
                CryptProtectData(&source, std::ptr::null(), std::ptr::null(), none, std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            } else {
                CryptUnprotectData(&source, std::ptr::null_mut(), std::ptr::null(), none, std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            }
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: bila sukses, `out` berisi `cbData` byte yang wajib dibebaskan dengan LocalFree.
        unsafe {
            let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData.cast());
            Some(data)
        }
    }

    pub fn protect(text: &str) -> Option<String> {
        Some(run(text.as_bytes(), true)?.iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn unprotect(hex: &str) -> Option<String> {
        if !hex.is_ascii() || hex.len() % 2 != 0 {
            return None;
        }
        let bytes: Option<Vec<u8>> =
            (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect();
        String::from_utf8(run(&bytes?, false)?).ok()
    }
}

#[cfg(not(windows))]
mod secret {
    pub fn protect(_text: &str) -> Option<String> {
        None
    }
    pub fn unprotect(_hex: &str) -> Option<String> {
        None
    }
}

pub use secret::{protect, unprotect};

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn password_roundtrip() {
        let sealed = protect("rahasia-123").unwrap();
        assert!(!sealed.contains("rahasia"));
        assert_eq!(unprotect(&sealed).as_deref(), Some("rahasia-123"));
        assert_eq!(unprotect("zz"), None);
    }
}
