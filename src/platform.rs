//! Semua hal yang berbeda antar sistem operasi dikumpulkan di sini.
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const FFMPEG: &str = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

/// Remembering the password needs a system store: DPAPI, Keychain or Secret Service.
pub const CAN_REMEMBER: bool = true;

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

/// Make the child process die with the app. On Linux the kernel does it; on Windows
/// `adopt` uses a job object. macOS has no equivalent: there ffmpeg ends when its pipe breaks.
pub fn die_with_parent(_cmd: &mut Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: only async-signal-safe `prctl` runs between fork and exec.
        unsafe {
            _cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }
}

/// Start a child process. On Linux `PR_SET_PDEATHSIG` fires when the *thread* that spawned
/// the child exits, not when the process does, so every child is spawned from one thread
/// that lives as long as the app (otherwise ffmpeg would die when a worker thread finishes).
#[allow(unused_mut)]
pub fn spawn(mut cmd: Command) -> io::Result<std::process::Child> {
    #[cfg(target_os = "linux")]
    {
        use std::sync::mpsc::{self, Sender};
        use std::sync::{Mutex, OnceLock};
        type Job = (Command, Sender<io::Result<std::process::Child>>);
        static SPAWNER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
        let spawner = SPAWNER.get_or_init(|| {
            let (tx, jobs) = mpsc::channel::<Job>();
            std::thread::spawn(move || {
                for (mut cmd, reply) in jobs {
                    let _ = reply.send(cmd.spawn());
                }
            });
            Mutex::new(tx)
        });
        let (reply, answer) = mpsc::channel();
        spawner.lock().unwrap().send((cmd, reply)).map_err(io::Error::other)?;
        answer.recv().map_err(io::Error::other)?
    }
    #[cfg(not(target_os = "linux"))]
    cmd.spawn()
}

/// Where GUI apps may find ffmpeg although it is not on their PATH (Homebrew, distro packages).
pub fn extra_ffmpeg_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(windows) {
        if let Some(local) = env_dir("LOCALAPPDATA") {
            dirs.push(local.join("Microsoft/WinGet/Links"));
        }
    } else {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/snap/bin"].map(PathBuf::from));
    }
    dirs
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

    pub fn protect(_slot: &str, text: &str) -> Option<String> {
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

/// macOS Keychain / Linux Secret Service. The config file only stores a pointer ("kc:<slot>");
/// the password itself lives in the system keychain under a stable slot name.
#[cfg(not(windows))]
mod secret {
    use keyring_core::Entry;
    use std::sync::OnceLock;

    const SERVICE: &str = "illustricious.Peeping";

    fn ready() -> bool {
        static READY: OnceLock<bool> = OnceLock::new();
        *READY.get_or_init(|| {
            #[cfg(target_os = "macos")]
            let store = apple_native_keyring_store::keychain::Store::new().map_err(|_| ());
            #[cfg(not(target_os = "macos"))]
            let store = zbus_secret_service_keyring_store::Store::new().map_err(|_| ());
            store.map(|s| keyring_core::set_default_store(s)).is_ok()
        })
    }

    pub fn protect(slot: &str, text: &str) -> Option<String> {
        if !ready() {
            return None;
        }
        Entry::new(SERVICE, slot).ok()?.set_password(text).ok()?;
        Some(format!("kc:{slot}"))
    }

    pub fn unprotect(token: &str) -> Option<String> {
        let slot = token.strip_prefix("kc:")?;
        if !ready() {
            return None;
        }
        Entry::new(SERVICE, slot).ok()?.get_password().ok()
    }
}

pub use secret::{protect, unprotect};

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn password_roundtrip() {
        let sealed = protect("test", "rahasia-123").unwrap();
        assert!(!sealed.contains("rahasia"));
        assert_eq!(unprotect(&sealed).as_deref(), Some("rahasia-123"));
        assert_eq!(unprotect("zz"), None);
    }
}
