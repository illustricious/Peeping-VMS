//! Logo Peeping: segitiga dengan satu mata, digambar dari rumus agar tajam di ukuran apa pun.
use crate::theme;
use eframe::egui::Color32;

fn inside_triangle(x: f32, y: f32, apex_y: f32, base_y: f32, half_base: f32) -> bool {
    y >= apex_y && y <= base_y && (x - 0.5).abs() <= half_base * (y - apex_y) / (base_y - apex_y)
}

/// Warna pada titik (x, y) dalam koordinat 0..1.
fn sample(x: f32, y: f32) -> Color32 {
    if !inside_triangle(x, y, 0.03, 0.93, 0.49) {
        return Color32::TRANSPARENT;
    }
    if !inside_triangle(x, y, 0.17, 0.855, 0.373) {
        return theme::INK;
    }
    let (dx, dy) = (x - 0.5, y - 0.61);
    // Kelopak mata: pertemuan dua busur.
    let lid = |grow: f32| {
        let width = 0.22 + grow;
        dx.abs() < width && dy.abs() < (0.12 + grow) * (1.0 - (dx / width).powi(2))
    };
    let radius = (dx * dx + dy * dy).sqrt();
    if (dx + 0.025).hypot(dy + 0.03) < 0.022 {
        theme::WHITE
    } else if radius < 0.05 {
        theme::INK
    } else if lid(0.0) {
        if radius < 0.095 { theme::VIOLET } else { theme::WHITE }
    } else if lid(0.032) {
        theme::INK
    } else {
        theme::LIME
    }
}

/// Gambar RGBA (alpha tidak dikalikan) berukuran `size` x `size`, dengan anti-aliasing.
pub fn rgba(size: usize) -> Vec<u8> {
    const N: usize = 4;
    let mut out = Vec::with_capacity(size * size * 4);
    for py in 0..size {
        for px in 0..size {
            let (mut color, mut hits) = ([0u32; 3], 0u32);
            for s in 0..N * N {
                let x = (px as f32 + ((s % N) as f32 + 0.5) / N as f32) / size as f32;
                let y = (py as f32 + ((s / N) as f32 + 0.5) / N as f32) / size as f32;
                let c = sample(x, y);
                if c.a() > 0 {
                    hits += 1;
                    for (sum, v) in color.iter_mut().zip([c.r(), c.g(), c.b()]) {
                        *sum += v as u32;
                    }
                }
            }
            out.extend(color.map(|v| (v / hits.max(1)) as u8));
            out.push((hits * 255 / (N * N) as u32) as u8);
        }
    }
    out
}

#[cfg(test)]
mod icon {
    /// Membuat assets/peeping.ico dari logo: `cargo test write_icon -- --ignored`.
    #[test]
    #[ignore]
    fn write_icon() {
        let sizes = [16u32, 24, 32, 48, 64, 128, 256];
        let images: Vec<Vec<u8>> = sizes
            .iter()
            .map(|&n| {
                let rgba = super::rgba(n as _);
                // BITMAPINFOHEADER, tinggi ganda (gambar + mask).
                let mut data: Vec<u8> = [40, n, n * 2].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
                data.extend([1, 0, 32, 0]);
                data.extend([0u8; 24]);
                // Piksel BGRA, baris dari bawah.
                for row in rgba.chunks(n as usize * 4).rev() {
                    data.extend(row.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
                }
                data.resize(data.len() + (n.div_ceil(32) * 4 * n) as usize, 0);
                data
            })
            .collect();
        let mut file = vec![0, 0, 1, 0, sizes.len() as u8, 0];
        let mut offset = 6 + 16 * sizes.len() as u32;
        for (&n, data) in sizes.iter().zip(&images) {
            file.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]); // 256 ditulis 0
            file.extend((data.len() as u32).to_le_bytes());
            file.extend(offset.to_le_bytes());
            offset += data.len() as u32;
        }
        file.extend(images.concat());
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/peeping.ico"), file).unwrap();
    }

    /// Makes the PNG icons used by the Linux and macOS packages (needs ffmpeg):
    /// `cargo test write_png -- --ignored`.
    #[test]
    #[ignore]
    fn write_png() {
        let ffmpeg = crate::stream::find_ffmpeg().expect("ffmpeg on PATH");
        for n in [256usize, 1024] {
            let path = format!("{}/assets/peeping-{n}.png", env!("CARGO_MANIFEST_DIR"));
            crate::media::snapshot(&ffmpeg, &super::rgba(n as _), [n, n], std::path::Path::new(&path)).unwrap();
        }
    }
}
