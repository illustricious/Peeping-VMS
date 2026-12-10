//! Satu video = satu proses ffmpeg yang mengirim frame RGBA mentah lewat stdout.
use crate::adjust::{Adjust, History};
use crate::dvrip::{Demuxer, Record, Session};
use crate::platform;
use eframe::egui;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const SD: [usize; 2] = [640, 360];
pub const HD: [usize; 2] = [1280, 720];
/// Frame per detik untuk live view.
pub const FPS: u32 = 12;
/// Frame playback yang disimpan untuk mundur (1280x720, sekitar 110 MB).
const KEEP: usize = 30;

/// Dicari di sebelah aplikasi, folder data, PATH, lalu pasangan winget (PATH baru
/// belum terbaca oleh aplikasi yang sudah terbuka).
pub fn find_ffmpeg() -> Option<PathBuf> {
    let name = platform::FFMPEG;
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name)));
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).map(|d| d.join(name)).collect::<Vec<_>>())
        .unwrap_or_default();
    let data = platform::data_dir().join(name);
    let extra = platform::extra_ffmpeg_dirs().into_iter().map(|d| d.join(name));
    beside.into_iter().chain([data]).chain(on_path).chain(extra).find(|p| p.is_file())
}

/// Potongan data yang boleh menunggu di antrean (sekitar 4 MB, belasan detik video).
const QUEUE: usize = 512;
/// Sebelum mulai diputar, kumpulkan sampai sebanyak ini atau selama ini.
const PREROLL: (usize, Duration) = (2 << 20, Duration::from_secs(3));

/// Teruskan data DVR ke ffmpeg. Awalnya ditahan sebentar supaya jeda kiriman DVR
/// tidak langsung terasa sebagai gambar macet.
fn feed(mut stdin: ChildStdin, queue: Receiver<Vec<u8>>) {
    let start = std::time::Instant::now();
    let mut held = Vec::new();
    let mut size = 0;
    for chunk in queue.iter() {
        size += chunk.len();
        held.push(chunk);
        if size >= PREROLL.0 || start.elapsed() >= PREROLL.1 {
            break;
        }
    }
    // Penahanan berakhir juga bila DVR selesai mengirim; sisanya tetap dikirim.
    for chunk in held.into_iter().chain(queue.iter()) {
        if stdin.write_all(&chunk).is_err() {
            break;
        }
    }
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn rtsp_url(ip: Ipv4Addr, user: &str, pass: &str, channel: u32, main: bool) -> String {
    let (u, p) = (encode(user), encode(pass));
    let stream = if main { 0 } else { 1 };
    // Kredensial di authority dipakai ffmpeg untuk digest; di path untuk firmware XM lama.
    format!("rtsp://{u}:{p}@{ip}:554/user={u}&password={p}&channel={channel}&stream={stream}.sdp?")
}

/// ffmpeg tanpa jendela konsol dan tanpa log.
pub fn command(ffmpeg: &Path) -> Command {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-loglevel", "quiet"]).stdout(Stdio::null()).stderr(Stdio::null());
    platform::hide_console(&mut cmd);
    platform::die_with_parent(&mut cmd);
    cmd
}

#[derive(Default)]
pub struct Shared {
    pub frame: Option<Arc<egui::ColorImage>>,
    pub ended: bool,
    pub adjust: Adjust,
    pub paused: bool,
    /// Jumlah frame yang sudah ditampilkan, untuk menghitung posisi playback.
    pub frames: u64,
    pub error: Option<String>,
    /// Frame per detik stream ini.
    pub fps: u32,
    /// Jumlah frame yang diminta maju saat dijeda.
    pub step: u32,
    /// Frame terakhir untuk mundur per frame; hanya diisi saat playback.
    pub recent: VecDeque<Arc<egui::ColorImage>>,
    keep: usize,
    /// Frame asli terakhir, untuk diolah ulang saat video dijeda.
    raw: Vec<u8>,
    size: [usize; 2],
}

impl Shared {
    /// Terapkan pengaturan ke frame asli terakhir.
    pub fn render(&self, history: &mut History) -> Option<Arc<egui::ColorImage>> {
        if self.raw.is_empty() {
            return None;
        }
        let mut pixels = self.raw.clone();
        if !self.adjust.is_default() {
            self.adjust.apply(&mut pixels, self.size[0], history);
        }
        Some(Arc::new(egui::ColorImage::from_rgba_premultiplied(self.size, &pixels)))
    }
}

/// Sumber rekaman di DVR untuk diputar langsung.
pub struct Remote {
    pub addr: SocketAddr,
    pub user: String,
    pub pass: String,
    pub record: Record,
}

pub struct Stream {
    child: Arc<Mutex<Option<Child>>>,
    cancel: Arc<AtomicBool>,
    pub shared: Arc<Mutex<Shared>>,
}

fn output(cmd: &mut Command, pre: &str, fps: u32, size: [usize; 2]) {
    cmd.args(["-an", "-vf", &format!("{pre}fps={fps},scale={}:{}", size[0], size[1])])
        .args(["-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .stdout(Stdio::piped());
}

/// Baca frame sampai habis atau dibatalkan. Saat dijeda, berhenti membaca sehingga
/// ffmpeg dan DVR ikut menunggu.
fn read_frames(mut out: ChildStdout, shared: Arc<Mutex<Shared>>, cancel: Arc<AtomicBool>, ctx: egui::Context) {
    let size = shared.lock().unwrap().size;
    let mut buf = vec![0u8; size[0] * size[1] * 4];
    let mut history = History::default();
    while !cancel.load(Ordering::Relaxed) {
        let wait = {
            let mut state = shared.lock().unwrap();
            let wait = state.paused && state.step == 0;
            if !wait {
                state.step = state.step.saturating_sub(1);
            }
            wait
        };
        if wait {
            thread::sleep(Duration::from_millis(40));
            continue;
        }
        if out.read_exact(&mut buf).is_err() {
            break;
        }
        let adjust = shared.lock().unwrap().adjust;
        // Diolah di luar kunci agar UI tidak ikut menunggu.
        let image = if adjust.is_default() {
            egui::ColorImage::from_rgba_premultiplied(size, &buf)
        } else {
            let mut pixels = buf.clone();
            adjust.apply(&mut pixels, size[0], &mut history);
            egui::ColorImage::from_rgba_premultiplied(size, &pixels)
        };
        let mut state = shared.lock().unwrap();
        let image = Arc::new(image);
        if state.keep > 0 {
            if state.recent.len() == state.keep {
                state.recent.pop_front();
            }
            state.recent.push_back(image.clone());
        }
        state.frame = Some(image);
        state.frames += 1;
        // Tukar buffer, bukan menyalin: frame asli disimpan, buffer lama dipakai ulang.
        std::mem::swap(&mut state.raw, &mut buf);
        drop(state);
        buf.resize(size[0] * size[1] * 4, 0);
        // Banyak kamera digabung dalam satu gambar ulang, bukan satu per frame.
        ctx.request_repaint_after(Duration::from_millis(40));
    }
    shared.lock().unwrap().ended = true;
    ctx.request_repaint();
}

impl Stream {
    fn empty(size: [usize; 2], adjust: Adjust) -> Self {
        Self {
            child: Default::default(),
            cancel: Default::default(),
            shared: Arc::new(Mutex::new(Shared { adjust, size, fps: FPS, ..Default::default() })),
        }
    }

    /// Live view dari RTSP.
    pub fn live(ffmpeg: &Path, url: &str, size: [usize; 2], ctx: egui::Context) -> io::Result<Self> {
        let stream = Self::empty(size, Adjust::default());
        let mut cmd = command(ffmpeg);
        // Satu thread per kamera: memori jauh lebih kecil; nobuffer: jeda lebih pendek.
        cmd.args(["-threads", "1", "-fflags", "nobuffer", "-rtsp_transport", "tcp", "-timeout", "10000000", "-i", url]);
        // Keluaran pertama hanya salinan ke tempat sampah: ukurannya = byte video yang diterima.
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        cmd.args(["-progress", "pipe:2", "-stats_period", "1"])
            .args(["-map", "0:v:0", "-c", "copy", "-f", "data", "-y", null, "-map", "0:v:0"]);
        output(&mut cmd, "", FPS, size);
        cmd.stdin(Stdio::null()).stderr(Stdio::piped());
        let mut child = platform::spawn(cmd)?;
        platform::adopt(&child);
        let out = child.stdout.take().expect("stdout dipipe");
        let progress = io::BufReader::new(child.stderr.take().expect("stderr dipipe"));
        thread::spawn(move || {
            let mut last = 0;
            for line in io::BufRead::lines(progress).map_while(Result::ok) {
                if let Some(total) = line.strip_prefix("total_size=").and_then(|v| v.parse::<u64>().ok()) {
                    crate::telemetry::received(total.saturating_sub(last));
                    last = total;
                }
            }
        });
        *stream.child.lock().unwrap() = Some(child);
        let (shared, cancel) = (stream.shared.clone(), stream.cancel.clone());
        thread::spawn(move || read_frames(out, shared, cancel, ctx));
        Ok(stream)
    }

    /// Putar rekaman langsung dari DVR sambil datanya diterima.
    pub fn remote(ffmpeg: &Path, source: Remote, speed: u32, adjust: Adjust, ctx: egui::Context) -> Self {
        let stream = Self::empty(HD, adjust);
        let (shared, cancel, child) = (stream.shared.clone(), stream.cancel.clone(), stream.child.clone());
        let ffmpeg = ffmpeg.to_path_buf();
        thread::spawn(move || {
            let mut demux = Demuxer::default();
            let mut input: Option<SyncSender<Vec<u8>>> = None;
            let mut video = Vec::new();
            let mut sample: Vec<u8> = Vec::new();
            let result = Session::login(source.addr, &source.user, &source.pass).and_then(|mut session| {
                session.download(&source.record, &cancel, |data| {
                    if sample.len() < 16 {
                        sample.extend(data.iter().take(16 - sample.len()));
                    }
                    video.clear();
                    demux.push(data, &mut video)?;
                    // ffmpeg baru dijalankan setelah codec diketahui.
                    if input.is_none() {
                        let Some((format, fps)) = demux.video else { return Ok(()) };
                        let mut cmd = command(&ffmpeg);
                        cmd.args(["-probesize", "32768", "-readrate", &speed.to_string()])
                            .args(["-f", format, "-r", &fps.to_string(), "-i", "pipe:0"]);
                        // Playback memakai fps asli rekaman agar bisa maju per frame.
                        let rate = u32::from(fps).clamp(1, 30);
                        {
                            let mut state = shared.lock().unwrap();
                            (state.fps, state.keep) = (rate, KEEP);
                        }
                        output(&mut cmd, &format!("setpts=PTS/{speed},"), rate, HD);
                        cmd.stdin(Stdio::piped());
                        let mut process = platform::spawn(cmd)?;
                        platform::adopt(&process);
                        let out = process.stdout.take().expect("stdout dipipe");
                        let (tx, rx) = sync_channel(QUEUE);
                        input = Some(tx);
                        let stdin = process.stdin.take().expect("stdin dipipe");
                        thread::spawn(move || feed(stdin, rx));
                        let mut slot = child.lock().unwrap();
                        if cancel.load(Ordering::Relaxed) {
                            let _ = process.kill();
                            return Err(io::Error::other(t!("Dibatalkan", "Cancelled")));
                        }
                        *slot = Some(process);
                        let (shared, cancel, ctx) = (shared.clone(), cancel.clone(), ctx.clone());
                        thread::spawn(move || read_frames(out, shared, cancel, ctx));
                    }
                    // Antrean menyerap DVR yang mengirim dalam rombongan; penuh = DVR ikut menunggu.
                    let queue = input.as_ref().expect("sudah dibuat");
                    queue.send(video.clone()).map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))
                })
            });
            let started = input.is_some();
            drop(input); // EOF: ffmpeg menyelesaikan sisa frame.
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let error = match result {
                Err(e) => Some(e.to_string()),
                Ok(()) if !started => {
                    let head: String = sample.iter().map(|b| format!("{b:02X} ")).collect();
                    Some(tf!("Format tidak dikenal. Awal data: {head}", "Unknown format. Start of data: {head}"))
                }
                Ok(()) => None,
            };
            let mut state = shared.lock().unwrap();
            state.error = error;
            if !started {
                state.ended = true;
            }
            drop(state);
            ctx.request_repaint();
        });
        stream
    }

    /// Hentikan proses; frame terakhir tetap tersimpan.
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_video(ffmpeg: &Path) -> Vec<u8> {
        Command::new(ffmpeg)
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=s=352x288:r=15", "-t", "3"])
            .args(["-c:v", "libx264", "-bf", "0", "-g", "100", "-f", "h264", "pipe:1"])
            .output()
            .unwrap()
            .stdout
    }

    /// DVR tiruan untuk satu kali playback.
    fn mock_playback(video: Vec<u8>) -> Remote {
        use crate::dvrip::{recv, send};
        use serde_json::json;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let mut main = listener.accept().unwrap().0;
            recv(&mut main).unwrap();
            send(&mut main, 1, 1001, &json!({"Ret": 100, "SessionID": "0x00000001"})).unwrap();
            let mut data = listener.accept().unwrap().0;
            recv(&mut data).unwrap();
            send(&mut data, 1, 1425, &json!({"Ret": 100})).unwrap();
            recv(&mut main).unwrap();
            // Satu I-frame Xiongmai berisi seluruh video, lalu penanda akhir.
            let mut body = vec![0, 0, 1, 0xFC, 2, 15, 0, 0, 0, 0, 0, 0];
            body.extend((video.len() as u32).to_le_bytes());
            body.extend(&video);
            let mut head = [0u8; 20];
            head[0] = 0xff;
            head[16..20].copy_from_slice(&(body.len() as u32).to_le_bytes());
            // Boleh gagal: penerima bisa ditutup di tengah jalan.
            let _ = data.write_all(&head).and_then(|_| data.write_all(&body));
            head[16..20].fill(0);
            let _ = data.write_all(&head);
            let _ = recv(&mut main);
        });
        let record = Record { begin: "b".into(), end: "e".into(), file: "f".into(), kb: 1 };
        Remote { addr, user: "u".into(), pass: "p".into(), record }
    }

    fn wait_until(limit: u64, done: impl Fn() -> bool) {
        let start = std::time::Instant::now();
        while !done() && start.elapsed() < Duration::from_secs(limit) {
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Ujung ke ujung: DVR tiruan -> demuxer -> ffmpeg -> frame. Butuh ffmpeg di PATH.
    #[test]
    #[ignore]
    fn plays_remote_recording_from_mock_dvr() {
        let ffmpeg = find_ffmpeg().expect("ffmpeg di PATH");
        let source = mock_playback(test_video(&ffmpeg));
        let start = std::time::Instant::now();
        let stream = Stream::remote(&ffmpeg, source, 1, Adjust::default(), egui::Context::default());
        wait_until(20, || stream.shared.lock().unwrap().ended);
        let state = stream.shared.lock().unwrap();
        assert_eq!(state.error, None);
        assert!((40..=50).contains(&state.frames), "frames {}", state.frames);
        // Fps asli rekaman (15) dipakai, dan frame terakhir disimpan untuk mundur.
        assert_eq!((state.fps, state.recent.len()), (15, KEEP));
        // Diputar sesuai kecepatan asli, bukan sekaligus.
        assert!(start.elapsed() > Duration::from_secs(2));
    }

    /// (memori privat MB, jumlah handle) proses ini.
    #[cfg(windows)]
    fn usage() -> (usize, u32) {
        use windows_sys::Win32::System::ProcessStatus::*;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        // SAFETY: pseudo-handle proses sendiri; struktur keluaran berukuran benar.
        unsafe {
            let mut memory: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, size_of_val(&memory) as u32);
            let mut handles = 0;
            GetProcessHandleCount(GetCurrentProcess(), &mut handles);
            (memory.PagefileUsage >> 20, handles)
        }
    }

    /// Buka-tutup stream berulang. Jalankan sendirian agar angkanya bersih.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn soak_open_close_does_not_leak() {
        let ffmpeg = find_ffmpeg().expect("ffmpeg di PATH");
        let video = test_video(&ffmpeg);
        let ctx = egui::Context::default();
        let mut baseline = (0, 0);
        for cycle in 1..=120 {
            let playback = Stream::remote(&ffmpeg, mock_playback(video.clone()), 4, Adjust::default(), ctx.clone());
            let live = Stream::live(&ffmpeg, "rtsp://127.0.0.1:1/x", HD, ctx.clone()).unwrap();
            wait_until(5, || playback.shared.lock().unwrap().frames > 0);
            assert!(playback.shared.lock().unwrap().frames > 0, "tidak ada gambar di putaran {cycle}");
            drop((playback, live));
            if cycle % 20 == 0 {
                thread::sleep(Duration::from_secs(1));
                let now = usage();
                println!("putaran {cycle}: {} MB, {} handle", now.0, now.1);
                if cycle == 20 {
                    baseline = now;
                }
            }
        }
        let end = usage();
        assert!(end.0 < baseline.0 + 40, "memori naik: {} -> {} MB", baseline.0, end.0);
        assert!(end.1 < baseline.1 + 40, "handle naik: {} -> {}", baseline.1, end.1);
    }

    /// Aplikasi dimatikan paksa tidak boleh meninggalkan ffmpeg yang terus berjalan.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn killing_the_app_also_kills_ffmpeg() {
        let ffmpeg = find_ffmpeg().expect("ffmpeg di PATH");
        if std::env::var_os("PEEPING_PARENT").is_some() {
            // Berperan sebagai aplikasi: jalankan ffmpeg tanpa akhir, lalu diam.
            let child = command(&ffmpeg)
                .args(["-re", "-f", "lavfi", "-i", "testsrc", "-f", "null", "-"])
                .spawn()
                .unwrap();
            platform::adopt(&child);
            println!("PID={}", child.id());
            thread::sleep(Duration::from_secs(60));
            return;
        }
        let mut parent = Command::new(std::env::current_exe().unwrap())
            .args(["killing_the_app_also_kills_ffmpeg", "--ignored", "--nocapture"])
            .env("PEEPING_PARENT", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = io::BufRead::lines(io::BufReader::new(parent.stdout.take().unwrap()));
        let pid = lines.map_while(Result::ok).find_map(|l| Some(l.split_once("PID=")?.1.to_string())).unwrap();
        let alive = || {
            let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).contains("ffmpeg")
        };
        assert!(alive(), "ffmpeg uji tidak jalan");
        parent.kill().unwrap();
        parent.wait().unwrap();
        wait_until(5, || !alive());
        assert!(!alive(), "ffmpeg tertinggal setelah aplikasi dimatikan");
    }

    #[test]
    fn url_encodes_credentials() {
        let url = rtsp_url(Ipv4Addr::new(10, 0, 0, 1), "admin", "a@b&c", 2, false);
        assert!(url.starts_with("rtsp://admin:a%40b%26c@10.0.0.1:554/"));
        assert!(url.ends_with("&channel=2&stream=1.sdp?"));
    }
}
