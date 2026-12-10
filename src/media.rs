//! Pekerjaan file lewat ffmpeg: snapshot, rekam live, dan unduh rekaman DVR ke MP4.
use crate::dvrip::{Demuxer, Record, Session};
use crate::platform;
use crate::stream;
use std::fs;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Folder hasil: Videos\Peeping.
pub fn output_dir() -> PathBuf {
    platform::videos_dir().join("Peeping")
}

pub fn new_file(prefix: &str, ext: &str) -> io::Result<PathBuf> {
    let dir = output_dir();
    fs::create_dir_all(&dir)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%3f");
    Ok(dir.join(format!("{prefix}_{stamp}.{ext}")))
}

pub fn snapshot(ffmpeg: &Path, rgba: &[u8], size: [usize; 2], path: &Path) -> io::Result<()> {
    let size = format!("{}x{}", size[0], size[1]);
    let mut cmd = stream::command(ffmpeg);
    cmd.args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &size, "-i", "pipe:0", "-frames:v", "1", "-y"])
        .arg(path)
        .stdin(Stdio::piped());
    let mut child = platform::spawn(cmd)?;
    child.stdin.take().expect("stdin dipipe").write_all(rgba)?;
    if child.wait()?.success() {
        Ok(())
    } else {
        Err(io::Error::other(t!("ffmpeg gagal", "ffmpeg failed")))
    }
}

/// Jumlah rekaman yang sedang ditutup di latar belakang.
static CLOSING: AtomicUsize = AtomicUsize::new(0);

/// Rekam live tanpa encode ulang, kualitas sama dengan kiriman DVR.
pub struct Recorder(Option<Child>);

impl Recorder {
    pub fn start(ffmpeg: &Path, url: &str, path: &Path) -> io::Result<Self> {
        let mut cmd = stream::command(ffmpeg);
        cmd.args(["-rtsp_transport", "tcp", "-timeout", "10000000", "-i", url])
            .args(["-map", "0:v:0", "-c", "copy", "-y"])
            .arg(path)
            .stdin(Stdio::piped());
        let child = platform::spawn(cmd)?;
        platform::adopt(&child);
        Ok(Self(Some(child)))
    }

    pub fn running(&mut self) -> bool {
        self.0.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else { return };
        // "q" membuat ffmpeg menutup file dengan benar; MKV tetap terbaca bila terpaksa di-kill.
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(b"q");
        }
        CLOSING.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let start = Instant::now();
            while matches!(child.try_wait(), Ok(None)) && start.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
            CLOSING.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

/// Dipanggil saat aplikasi ditutup: tunggu semua file rekaman selesai ditulis.
pub fn wait_recorders() {
    let start = Instant::now();
    while CLOSING.load(Ordering::SeqCst) > 0 && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Tujuan dan akses sebuah unduhan rekaman.
pub struct DownloadJob {
    pub ffmpeg: PathBuf,
    pub addr: SocketAddr,
    pub user: String,
    pub pass: String,
    pub record: Record,
    pub out: PathBuf,
}

pub fn download(job: &DownloadJob, received: &AtomicU64, cancel: &AtomicBool) -> io::Result<()> {
    let raw = job.out.with_extension("raw");
    let result = (|| {
        let mut file = io::BufWriter::new(fs::File::create(&raw)?);
        let mut demux = Demuxer::default();
        let mut video = Vec::new();
        // Awal data asli disimpan untuk diagnosa bila format tidak dikenali.
        let mut sample = Vec::new();
        let original = job.out.with_extension("dvr");
        let mut keep = io::BufWriter::new(fs::File::create(&original)?);
        Session::login(job.addr, &job.user, &job.pass)?.download(&job.record, cancel, |data| {
            received.fetch_add(data.len() as u64, Ordering::Relaxed);
            let room = 4096usize.saturating_sub(sample.len()).min(data.len());
            sample.extend_from_slice(&data[..room]);
            keep.write_all(data)?;
            video.clear();
            demux.push(data, &mut video)?;
            file.write_all(&video)
        })?;
        file.flush()?;
        keep.flush()?;
        drop(keep);
        let convert = |input: &Path, hint: Option<(&str, u8)>| {
            let mut cmd = stream::command(&job.ffmpeg);
            if let Some((format, fps)) = hint {
                cmd.args(["-f", format, "-r", &fps.to_string()]);
            }
            cmd.arg("-i").arg(input).args(["-map", "0:v:0", "-c", "copy", "-y"]).arg(&job.out)
                .stdin(Stdio::null()).status()
        };
        // Bila pembongkaran gagal, biarkan ffmpeg menebak format data asli.
        let mut status = convert(&raw, demux.video);
        if demux.video.is_none() || !status.as_ref().is_ok_and(|s| s.success()) {
            status = convert(&original, None);
        }
        if !status?.success() {
            let diagnosis = output_dir().join("diagnosa_playback.bin");
            fs::write(&diagnosis, &sample)?;
            let head: String = sample.iter().take(16).map(|b| format!("{b:02X} ")).collect();
            let _ = fs::remove_file(&job.out);
            return Err(io::Error::other(tf!("Format tidak dikenal. Awal data: {head}(lihat diagnosa_playback.bin)", "Unknown format. Start of data: {head}(see diagnosa_playback.bin)")));
        }
        Ok(())
    })();
    // File sementara dihapus juga saat gagal atau dibatalkan.
    let _ = fs::remove_file(&raw);
    let _ = fs::remove_file(job.out.with_extension("dvr"));
    result
}
