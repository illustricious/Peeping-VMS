//! Auto scan DVR Xiongmai/XMEye: broadcast UDP 34569 + sapu TCP 34567 di subnet /24.
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Device {
    pub ip: Ipv4Addr,
    pub name: String,
    pub channels: u32,
    /// Nama per channel (indeks 0 = CH1).
    #[serde(default)]
    pub names: Vec<String>,
    /// Login khusus DVR ini; user kosong = pakai login umum.
    #[serde(default)]
    pub user: String,
    /// Password khusus, hanya tersimpan terenkripsi.
    #[serde(default)]
    pub password: Option<String>,
    /// Password khusus dalam bentuk terbuka, hanya di memori.
    #[serde(skip)]
    pub pass: String,
}

impl Device {
    pub fn new(ip: Ipv4Addr, name: impl Into<String>, channels: u32) -> Self {
        let (names, user, password, pass) = Default::default();
        Self { ip, name: name.into(), channels, names, user, password, pass }
    }
}

/// IP lokal dari interface default (connect UDP tidak mengirim paket apa pun).
fn local_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    match s.local_addr().ok()? {
        SocketAddr::V4(a) => Some(*a.ip()),
        _ => None,
    }
}

fn discover(local: Ipv4Addr, found: &mut BTreeMap<Ipv4Addr, Device>) -> std::io::Result<()> {
    let sock = UdpSocket::bind((local, 34569))?;
    sock.set_broadcast(true)?;
    sock.set_read_timeout(Some(Duration::from_millis(300)))?;
    // Header DVRIP 20 byte, message id 1530 (IPSEARCH_REQ).
    let mut req = [0u8; 20];
    req[0] = 0xff;
    req[14..16].copy_from_slice(&1530u16.to_le_bytes());
    sock.send_to(&req, (Ipv4Addr::BROADCAST, 34569))?;

    let end = Instant::now() + Duration::from_secs(3);
    let mut buf = [0u8; 4096];
    while Instant::now() < end {
        let Ok((n, SocketAddr::V4(from))) = sock.recv_from(&mut buf) else { continue };
        if let Some(dev) = parse_reply(*from.ip(), &buf[..n]) {
            found.insert(dev.ip, dev);
        }
    }
    Ok(())
}

fn parse_reply(ip: Ipv4Addr, packet: &[u8]) -> Option<Device> {
    let body = packet.get(20..)?;
    let len = body.iter().rposition(|&b| b != 0 && b != b'\n')? + 1;
    let json: serde_json::Value = serde_json::from_slice(&body[..len]).ok()?;
    let net = json.get("NetWork.NetCommon")?;
    let channels = net["ChannelNum"].as_u64().unwrap_or(4).clamp(1, 64) as u32;
    Some(Device::new(ip, net["HostName"].as_str().unwrap_or("DVR"), channels))
}

fn sweep(local: Ipv4Addr) -> Vec<Ipv4Addr> {
    let [a, b, c, _] = local.octets();
    let jobs: Vec<_> = (1..=254u8)
        .map(|d| {
            thread::spawn(move || {
                let ip = Ipv4Addr::new(a, b, c, d);
                TcpStream::connect_timeout(&(ip, 34567).into(), Duration::from_millis(800))
                    .ok()
                    .map(|_| ip)
            })
        })
        .collect();
    jobs.into_iter().filter_map(|j| j.join().ok().flatten()).collect()
}

/// Gabungkan hasil scan. Perangkat lama tidak dibuang, dan info yang tidak
/// diketahui tidak menimpa nama atau jumlah channel yang sudah ada.
pub fn merge(devices: &mut Vec<Device>, found: Vec<Device>) {
    for mut dev in found {
        match devices.iter_mut().find(|d| d.ip == dev.ip) {
            Some(old) if dev.channels > 0 => (old.name, old.channels) = (dev.name, dev.channels),
            Some(_) => {}
            None => {
                if dev.channels == 0 {
                    dev.channels = 4;
                }
                devices.push(dev);
            }
        }
    }
    devices.sort_by_key(|d| d.ip);
}

pub fn scan() -> Result<Vec<Device>, String> {
    let local = local_ip().ok_or(t!("Tidak ada koneksi jaringan", "No network connection"))?;
    let mut found = BTreeMap::new();
    let udp_err = discover(local, &mut found).err();
    // Sebagian DVR tidak membalas broadcast, jadi tetap disapu lewat TCP.
    for ip in sweep(local) {
        // channels 0 = tidak diketahui.
        found.entry(ip).or_insert(Device::new(ip, "DVR", 0));
    }
    match udp_err {
        Some(e) if found.is_empty() => Err(tf!("Scan gagal: {e}", "Scan failed: {e}")),
        _ => Ok(found.into_values().collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescan_keeps_known_channel_count() {
        let dev = |name: &str, channels| Device::new(Ipv4Addr::LOCALHOST, name, channels);
        let mut list = vec![dev("Gudang", 16)];
        merge(&mut list, vec![dev("DVR", 0)]);
        assert_eq!((list[0].name.as_str(), list[0].channels), ("Gudang", 16));
        merge(&mut list, vec![dev("Baru", 8)]);
        assert_eq!((list.len(), list[0].channels), (1, 8));
    }

    #[test]
    fn parses_discovery_reply() {
        let mut packet = vec![0u8; 20];
        packet.extend_from_slice(b"{\"NetWork.NetCommon\":{\"HostName\":\"X\",\"ChannelNum\":8}}\n\0");
        let dev = parse_reply(Ipv4Addr::LOCALHOST, &packet).unwrap();
        assert_eq!((dev.name.as_str(), dev.channels), ("X", 8));
        assert!(parse_reply(Ipv4Addr::LOCALHOST, &[0u8; 20]).is_none());
    }
}
