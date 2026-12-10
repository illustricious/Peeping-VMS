//! Protokol DVRIP (Sofia, TCP 34567): login, cari rekaman di HDD DVR, unduh rekaman.
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Record {
    pub begin: String,
    pub end: String,
    pub file: String,
    pub kb: u64,
}

fn fail(msg: impl Into<String>) -> io::Error {
    io::Error::other(msg.into())
}

/// Hash password khas Xiongmai: MD5 dilipat jadi 8 karakter alfanumerik.
pub fn sofia_hash(pass: &str) -> String {
    const CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    md5::compute(pass)
        .0
        .chunks(2)
        .map(|c| CHARS[(c[0] as usize + c[1] as usize) % 62] as char)
        .collect()
}

pub(crate) fn send(sock: &mut TcpStream, session: u32, msg: u16, body: &Value) -> io::Result<()> {
    let mut data = serde_json::to_vec(body)?;
    data.extend_from_slice(b"\n\0");
    let mut packet = vec![0u8; 20];
    packet[0] = 0xff;
    packet[4..8].copy_from_slice(&session.to_le_bytes());
    packet[14..16].copy_from_slice(&msg.to_le_bytes());
    packet[16..20].copy_from_slice(&(data.len() as u32).to_le_bytes());
    packet.extend(data);
    sock.write_all(&packet)
}

/// Mengembalikan (message id, penanda akhir, isi).
pub(crate) fn recv(sock: &mut TcpStream) -> io::Result<(u16, u8, Vec<u8>)> {
    let mut head = [0u8; 20];
    sock.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[16], head[17], head[18], head[19]]) as usize;
    if head[0] != 0xff || len > 8 << 20 {
        return Err(fail(t!("Balasan DVR tidak dikenal", "Unrecognised DVR reply")));
    }
    let mut body = vec![0u8; len];
    sock.read_exact(&mut body)?;
    Ok((u16::from_le_bytes([head[14], head[15]]), head[13], body))
}

/// Sebagian firmware menambah byte di depan atau belakang JSON; ambil objek pertamanya.
fn parse(body: &[u8]) -> Option<Value> {
    let from = body.iter().position(|&b| b == b'{')?;
    // Nama file/kanal bisa non UTF-8 pada sebagian firmware.
    let text = String::from_utf8_lossy(&body[from..]);
    serde_json::Deserializer::from_str(&text).into_iter::<Value>().next()?.ok()
}

/// Baca balasan untuk perintah `what`. Balasan tak terbaca dicatat ke file diagnosa
/// dan dilaporkan sebagai `InvalidData`.
fn reply(sock: &mut TcpStream, what: &str) -> io::Result<Value> {
    // KeepAlive dan notifikasi alarm bisa menyelip di antara balasan.
    let (msg, _, body) = loop {
        let packet = recv(sock)?;
        if !matches!(packet.0, 1007 | 1504) {
            break packet;
        }
    };
    parse(&body).or_else(|| binary_refusal(msg, &body)).ok_or_else(|| {
        let head: String = body.iter().take(16).map(|b| format!("{b:02X} ")).collect();
        let peer = sock.peer_addr().map_or_else(|_| "?".into(), |a| a.ip().to_string());
        diagnose(&format!("{peer} {what}: msg {msg}, {} byte", body.len()), &body);
        let text = tf!("Balasan {what} tidak terbaca ({} byte, awal: {head})", "Could not read the {what} reply ({} bytes, start: {head})", body.len());
        io::Error::new(io::ErrorKind::InvalidData, text)
    })
}

/// Sebagian firmware menolak login dengan struktur biner; kode ada di byte 8..12.
fn binary_refusal(msg: u16, body: &[u8]) -> Option<Value> {
    let code = u32::from_le_bytes(body.get(8..12)?.try_into().ok()?);
    (msg == 1001 && (101..1000).contains(&code)).then(|| json!({ "Ret": code }))
}

fn diagnose(title: &str, body: &[u8]) {
    if cfg!(test) {
        return;
    }
    let dir = crate::platform::data_dir();
    let file = dir.join("diagnosa_dvr.txt");
    // Dibatasi agar tidak tumbuh terus.
    let fresh = std::fs::metadata(&file).is_ok_and(|m| m.len() > 64 * 1024);
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(!fresh).write(true).truncate(fresh);
    if std::fs::create_dir_all(&dir).is_ok() {
        if let Ok(mut out) = options.open(file) {
            let shown = &body[..body.len().min(512)];
            let hex: String = shown.iter().map(|b| format!("{b:02X} ")).collect();
            let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = writeln!(out, "{now} {title}\n  hex : {hex}\n  teks: {}", String::from_utf8_lossy(shown).escape_debug());
        }
    }
}

fn connect(addr: SocketAddr) -> io::Result<TcpStream> {
    let sock = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    sock.set_read_timeout(Some(Duration::from_secs(15)))?;
    sock.set_write_timeout(Some(Duration::from_secs(5)))?;
    Ok(sock)
}

pub struct Session {
    sock: TcpStream,
    addr: SocketAddr,
    id: u32,
}

impl Session {
    pub fn login(addr: SocketAddr, user: &str, pass: &str) -> io::Result<Self> {
        let mut sock = connect(addr)?;
        let body = json!({"EncryptType": "MD5", "LoginType": "DVRIP-Web",
            "UserName": user, "PassWord": sofia_hash(pass)});
        send(&mut sock, 0, 1000, &body)?;
        let reply = reply(&mut sock, "login")?;
        let ret = reply["Ret"].as_u64().unwrap_or(0);
        if ret != 100 {
            let why = match ret {
                205 => t!("akun/IP dikunci DVR karena terlalu banyak gagal. Restart DVR atau tunggu 30 menit", "account/IP locked by the DVR after too many failures. Restart the DVR or wait 30 minutes"),
                206 => t!("IP PC ini masuk daftar hitam DVR", "this PC's IP is on the DVR blacklist"),
                _ => t!("cek user/password", "check user/password"),
            };
            return Err(fail(tf!("Login ditolak DVR (kode {ret}): {why}", "Login refused by the DVR (code {ret}): {why}")));
        }
        let id = reply["SessionID"]
            .as_str()
            .and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            .ok_or_else(|| fail(t!("SessionID tidak ada", "SessionID missing")))?;
        Ok(Self { sock, addr, id })
    }

    /// Judul kamera yang tersimpan di DVR, urut dari CH1.
    pub fn channel_names(&mut self) -> io::Result<Vec<String>> {
        let body = json!({"Name": "ChannelTitle", "SessionID": format!("0x{:08X}", self.id)});
        send(&mut self.sock, self.id, 1048, &body)?;
        let reply = reply(&mut self.sock, "ChannelTitle")?;
        let list = reply["ChannelTitle"].as_array().filter(|l| !l.is_empty());
        let list = list.ok_or_else(|| fail(format!("DVR tidak memberi nama (kode {})", reply["Ret"])))?;
        Ok(list.iter().map(|v| v.as_str().unwrap_or_default().to_string()).collect())
    }

    /// PTZ command for a 1-based `channel`. The DVR moves until the same command is
    /// sent again with `preset` 65535 (release); -1 starts a move.
    pub fn ptz(&mut self, channel: u32, command: &str, step: u8, preset: i32) -> io::Result<()> {
        let body = json!({"Name": "OPPTZControl", "SessionID": format!("0x{:08X}", self.id),
            "OPPTZControl": {"Command": command, "Parameter": {
                "AUX": {"Number": 0, "Status": "On"}, "Channel": channel.saturating_sub(1),
                "MenuOpts": "Enter", "POINT": {"bottom": 0, "left": 0, "right": 0, "top": 0},
                "Pattern": "SetBegin", "Preset": preset, "Step": step, "Tour": i32::from(command.contains("Tour"))}}});
        send(&mut self.sock, self.id, 1400, &body)?;
        let reply = reply(&mut self.sock, "OPPTZControl")?;
        match reply["Ret"].as_u64() {
            Some(100) => Ok(()),
            other => Err(fail(tf!("Kamera/DVR menolak perintah PTZ (kode {})", "The camera/DVR refused the PTZ command (code {})",
                other.map_or("?".into(), |c| c.to_string())))),
        }
    }

    /// Ambil satu bagian info/konfigurasi; Null bila DVR tidak menyediakannya.
    pub fn query(&mut self, msg: u16, name: &str) -> io::Result<Value> {
        let body = json!({"Name": name, "SessionID": format!("0x{:08X}", self.id)});
        send(&mut self.sock, self.id, msg, &body)?;
        Ok(reply(&mut self.sock, name)?[name].take())
    }

    /// `channel` mulai dari 1. DVR membalas maksimal 64 file per permintaan.
    pub fn search(&mut self, channel: u32, begin: &str, end: &str) -> io::Result<Vec<Record>> {
        let body = json!({"Name": "OPFileQuery", "SessionID": format!("0x{:08X}", self.id), "OPFileQuery": {
            "BeginTime": begin, "EndTime": end, "Channel": channel - 1,
            "DriverTypeMask": "0x0000FFFF", "Event": "*", "StreamType": "0x00000000", "Type": "h264"}});
        send(&mut self.sock, self.id, 1440, &body)?;
        let reply = reply(&mut self.sock, "OPFileQuery")?;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        Ok(reply["OPFileQuery"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|f| Record {
                        begin: text(&f["BeginTime"]),
                        end: text(&f["EndTime"]),
                        file: text(&f["FileName"]),
                        kb: u64::from_str_radix(text(&f["FileLength"]).trim_start_matches("0x"), 16).unwrap_or(0),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Unduh satu rekaman; tiap potongan data mentah diserahkan ke `sink`.
    pub fn download(
        &mut self,
        rec: &Record,
        cancel: &AtomicBool,
        mut sink: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let id = self.id;
        let request = |action: &str| {
            json!({"Name": "OPPlayBack", "SessionID": format!("0x{id:08X}"), "OPPlayBack": {
                "Action": action, "StartTime": rec.begin, "EndTime": rec.end,
                "Parameter": {"FileName": rec.file, "PlayMode": "ByName", "StreamType": 0,
                    "TransMode": "TCP", "Value": 0}}})
        };
        // Data dikirim di koneksi kedua yang "diklaim"; perintah tetap di koneksi utama.
        let mut data = connect(self.addr)?;
        send(&mut data, id, 1424, &request("Claim"))?;
        let reply = reply(&mut data, "OPPlayBack")?;
        if reply["Ret"].as_u64() != Some(100) {
            return Err(fail(tf!("DVR menolak playback (kode {})", "The DVR refused playback (code {})", reply["Ret"])));
        }
        send(&mut self.sock, id, 1420, &request("DownloadStart"))?;
        let mut alive = std::time::Instant::now();
        loop {
            // Sesi putus bila diam terlalu lama, padahal playback bisa berjalan berjam-jam.
            if alive.elapsed() >= Duration::from_secs(20) {
                alive = std::time::Instant::now();
                send(&mut self.sock, id, 1006, &json!({"Name": "KeepAlive", "SessionID": format!("0x{id:08X}")}))?;
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(fail(t!("Dibatalkan", "Cancelled")));
            }
            let (_, end, body) = recv(&mut data)?;
            if body.is_empty() {
                break;
            }
            crate::telemetry::received(body.len() as u64);
            sink(&body)?;
            if end != 0 {
                break;
            }
        }
        let _ = send(&mut self.sock, id, 1420, &request("DownloadStop"));
        Ok(())
    }
}

/// Kenali codec dari NAL pertama (diawali start code).
fn codec_of(data: &[u8]) -> Option<&'static str> {
    let start = data.windows(3).position(|w| w == [0, 0, 1])?;
    let nal = *data.get(start + 3)?;
    // H.265: VPS/SPS/PPS = 32..34. H.264: SPS/PPS/IDR = 7, 8, 5.
    if nal & 0x81 == 0 && (32..=34).contains(&(nal >> 1)) {
        Some("hevc")
    } else if nal & 0x80 == 0 && matches!(nal & 0x1F, 5 | 7 | 8) {
        Some("h264")
    } else {
        None
    }
}

/// Posisi header frame Xiongmai berikutnya (00 00 01 F9..FE).
fn next_marker(data: &[u8]) -> Option<usize> {
    data.windows(4).position(|w| w[..3] == [0, 0, 1] && (0xF9..=0xFE).contains(&w[3]))
}

/// Membuang bungkus frame Xiongmai sehingga tersisa elementary stream H.264/H.265.
/// Byte asing dilewati, dan stream yang sudah mentah diteruskan apa adanya.
#[derive(Default)]
pub struct Demuxer {
    buf: Vec<u8>,
    raw: bool,
    /// (nama format ffmpeg, fps), diketahui setelah I-frame pertama.
    pub video: Option<(&'static str, u8)>,
}

impl Demuxer {
    pub fn push(&mut self, data: &[u8], out: &mut Vec<u8>) -> io::Result<()> {
        if self.raw {
            out.extend_from_slice(data);
            return Ok(());
        }
        self.buf.extend_from_slice(data);
        if self.video.is_none() && self.buf.starts_with(&[0, 0, 0, 1]) {
            if let Some(codec) = codec_of(&self.buf) {
                (self.raw, self.video) = (true, Some((codec, 25)));
                out.append(&mut self.buf);
                return Ok(());
            }
        }
        let mut pos = 0;
        loop {
            let rest = &self.buf[pos..];
            let Some(skip) = next_marker(rest) else {
                // Sisakan ekor yang mungkin awal header.
                pos += rest.len().saturating_sub(3);
                break;
            };
            pos += skip;
            let rest = &self.buf[pos..];
            if rest.len() < 16 && !(rest.len() >= 8 && matches!(rest[3], 0xF9 | 0xFA | 0xFD)) {
                break;
            }
            let kind = rest[3];
            let (head, len) = match kind {
                0xFC | 0xFE => (16, u32::from_le_bytes([rest[12], rest[13], rest[14], rest[15]]) as usize),
                0xFD => (8, u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize),
                0xFB => (8, u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize),
                _ => (8, u16::from_le_bytes([rest[6], rest[7]]) as usize),
            };
            if len > 8 << 20 {
                pos += 4; // penanda palsu
                continue;
            }
            let Some(payload) = rest.get(head..head + len) else { break };
            if kind == 0xFC && self.video.is_none() {
                let guess = if rest[4] & 0x0F == 3 { "hevc" } else { "h264" };
                let fps = if rest[5] == 0 || rest[5] > 60 { 25 } else { rest[5] };
                self.video = Some((codec_of(payload).unwrap_or(guess), fps));
            }
            // Frame sebelum I-frame pertama tidak bisa didekode.
            if matches!(kind, 0xFC | 0xFD) && self.video.is_some() {
                out.extend_from_slice(payload);
            }
            pos += head + len;
        }
        self.buf.drain(..pos);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn hash_matches_known_value() {
        // Nilai yang dikenal luas: hash untuk password kosong.
        assert_eq!(sofia_hash(""), "tlJwpbo6");
    }

    #[test]
    fn demux_handles_split_packets() {
        let mut data = vec![0, 0, 1, 0xFC, 3, 15, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, b'a', b'b', b'c'];
        data.extend([0, 0, 1, 0xFA, 0, 0, 2, 0, 9, 9]); // audio dibuang
        data.extend([0, 0, 1, 0xFD, 2, 0, 0, 0, b'd', b'e']);
        let (mut demux, mut out) = (Demuxer::default(), Vec::new());
        for chunk in data.chunks(5) {
            demux.push(chunk, &mut out).unwrap();
        }
        assert_eq!(out, b"abcde");
        assert_eq!(demux.video, Some(("hevc", 15)));
    }

    #[test]
    fn demux_skips_garbage_and_accepts_raw_streams() {
        let mut data = b"sampah-di-depan".to_vec();
        data.extend([0, 0, 1, 0xFC, 2, 25, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 1, 0x67, 9]);
        data.extend([7, 7, 7]);
        data.extend([0, 0, 1, 0xFD, 2, 0, 0, 0, b'd', b'e']);
        let (mut demux, mut out) = (Demuxer::default(), Vec::new());
        demux.push(&data, &mut out).unwrap();
        assert_eq!(out, [0, 0, 0, 1, 0x67, 9, b'd', b'e']);
        assert_eq!(demux.video, Some(("h264", 25)));

        let raw = [0, 0, 0, 1, 0x40, 1, 2, 3];
        let (mut demux, mut out) = (Demuxer::default(), Vec::new());
        demux.push(&raw, &mut out).unwrap();
        assert_eq!((out.as_slice(), demux.video), (&raw[..], Some(("hevc", 25))));
    }

    #[test]
    fn parser_tolerates_junk_around_json() {
        assert_eq!(parse(b"\xff\x00{\"Ret\":100}\n\0sisa").unwrap()["Ret"], 100);
        assert!(parse(b"\x01\x02biner").is_none());
    }

    #[test]
    fn reads_binary_login_refusal() {
        // Persis balasan DVR yang akunnya terkunci.
        let mut body = [0u8; 24];
        (body[8], body[16], body[20]) = (0xCD, 0x3F, 0x48);
        assert_eq!(binary_refusal(1001, &body).unwrap()["Ret"], 205);
        assert!(binary_refusal(1021, &body).is_none());
    }

    #[test]
    fn sends_ptz_start_and_release() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut main = listener.accept().unwrap().0;
            assert_eq!(recv(&mut main).unwrap().0, 1000);
            send(&mut main, 7, 1001, &json!({"Ret": 100, "SessionID": "0x00000007"})).unwrap();
            let mut seen = Vec::new();
            for ret in [100, 100, 607] {
                let (msg, _, body) = recv(&mut main).unwrap();
                assert_eq!(msg, 1400);
                let value = parse(&body).unwrap();
                let p = &value["OPPTZControl"];
                seen.push((p["Command"].as_str().unwrap().to_string(), p["Parameter"]["Preset"].as_i64().unwrap(),
                    p["Parameter"]["Channel"].as_u64().unwrap()));
                send(&mut main, 7, 1401, &json!({"Ret": ret})).unwrap();
            }
            seen
        });
        let mut s = Session::login(addr, "u", "p").unwrap();
        s.ptz(3, "DirectionUp", 5, -1).unwrap();
        s.ptz(3, "DirectionUp", 5, 65535).unwrap();
        assert!(s.ptz(3, "ZoomTile", 5, -1).is_err());
        let seen = server.join().unwrap();
        assert_eq!(seen[0], ("DirectionUp".to_string(), -1, 2));
        assert_eq!(seen[1], ("DirectionUp".to_string(), 65535, 2));
        assert_eq!(seen[2].0, "ZoomTile");
    }

    /// DVR tiruan: memeriksa urutan login, cari, klaim, unduh.
    #[test]
    fn talks_to_mock_dvr() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut main = listener.accept().unwrap().0;
            assert_eq!(recv(&mut main).unwrap().0, 1000);
            send(&mut main, 7, 1001, &json!({"Ret": 100, "SessionID": "0x00000007"})).unwrap();
            assert_eq!(recv(&mut main).unwrap().0, 1048);
            send(&mut main, 7, 1049, &json!({"Ret": 100, "ChannelTitle": ["Lobi", "Parkir"]})).unwrap();
            assert_eq!(recv(&mut main).unwrap().0, 1440);
            let file = json!({"BeginTime": "b", "EndTime": "e", "FileName": "f", "FileLength": "0x10"});
            send(&mut main, 7, 1441, &json!({"Ret": 100, "OPFileQuery": [file]})).unwrap();
            let mut data = listener.accept().unwrap().0;
            assert_eq!(recv(&mut data).unwrap().0, 1424);
            send(&mut data, 7, 1425, &json!({"Ret": 100})).unwrap();
            assert_eq!(recv(&mut main).unwrap().0, 1420);
            send(&mut data, 7, 1426, &json!("x")).unwrap();
            let mut last = [0u8; 20];
            last[0] = 0xff;
            data.write_all(&last).unwrap();
        });
        let mut s = Session::login(addr, "u", "p").unwrap();
        assert_eq!(s.channel_names().unwrap(), ["Lobi", "Parkir"]);
        let list = s.search(1, "b", "e").unwrap();
        assert_eq!((list.len(), list[0].kb), (1, 16));
        let mut got = Vec::new();
        s.download(&list[0], &AtomicBool::new(false), |d| {
            got.extend_from_slice(d);
            Ok(())
        })
        .unwrap();
        assert_eq!(got, b"\"x\"\n\0");
        server.join().unwrap();
    }
}
