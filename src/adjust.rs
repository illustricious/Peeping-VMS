//! Pengaturan gambar. Diproses di aplikasi, jadi slider langsung terasa tanpa menyambung ulang.
use crate::theme;
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Default)]
pub struct Adjust {
    // Semua slider -100..100 (tajam dan noise 0..100); 0 = asli.
    pub brightness: f32,
    pub contrast: f32,
    pub shadow: f32,
    pub highlight: f32,
    pub gamma: f32,
    pub saturation: f32,
    pub sharpen: f32,
    pub denoise: f32,
    pub auto_contrast: bool,
    pub negative: bool,
    pub grayscale: bool,
    pub mirror: bool,
    pub flip: bool,
}

/// Keadaan antar frame untuk denoise dan kontras otomatis.
#[derive(Default)]
pub struct History {
    previous: Vec<u8>,
    range: Option<(f32, f32)>,
}

fn luma(p: &[u8]) -> u32 {
    (p[0] as u32 * 54 + p[1] as u32 * 183 + p[2] as u32 * 19) >> 8
}

impl Adjust {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Bagian UV yang dipakai untuk cermin dan balik.
    pub fn orient(&self, mut uv: egui::Rect) -> egui::Rect {
        if self.mirror {
            std::mem::swap(&mut uv.min.x, &mut uv.max.x);
        }
        if self.flip {
            std::mem::swap(&mut uv.min.y, &mut uv.max.y);
        }
        uv
    }

    fn curve(&self, low: f32, high: f32) -> [u8; 256] {
        std::array::from_fn(|i| {
            let mut v = ((i as f32 - low) / (high - low)).clamp(0.0, 1.0);
            v = v.powf(2f32.powf(-self.gamma / 100.0));
            // Bayangan hanya menyentuh area gelap, highlight hanya area terang.
            v += self.shadow / 100.0 * 0.45 * (1.0 - v).powi(3);
            v += self.highlight / 100.0 * 0.45 * v.powi(3);
            v = (v - 0.5) * (1.0 + self.contrast / 100.0) + 0.5 + self.brightness / 200.0;
            let out = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            if self.negative { 255 - out } else { out }
        })
    }

    /// Mengolah piksel RGBA berukuran `width` x tinggi di tempat.
    pub fn apply(&self, pixels: &mut [u8], width: usize, history: &mut History) {
        if self.denoise > 0.0 {
            if history.previous.len() == pixels.len() {
                let keep = (self.denoise / 100.0 * 200.0) as i32;
                for (now, old) in pixels.iter_mut().zip(&history.previous) {
                    let diff = *old as i32 - *now as i32;
                    // Hanya beda kecil (noise) yang diredam; gerakan dibiarkan.
                    if diff.abs() < 28 {
                        *now = (*now as i32 + diff * keep / 256) as u8;
                    }
                }
            }
            history.previous.clear();
            history.previous.extend_from_slice(pixels);
        }

        let (mut low, mut high) = (0.0, 255.0);
        if self.auto_contrast {
            let mut count = [0u32; 256];
            for p in pixels.chunks_exact(4).step_by(7) {
                count[luma(p) as usize] += 1;
            }
            let cut = count.iter().sum::<u32>() / 100;
            let over = |seen: &mut u32, i: usize| {
                *seen += count[i];
                *seen > cut
            };
            let (mut low_seen, mut high_seen) = (0, 0);
            let a = (0..256).find(|&i| over(&mut low_seen, i)).unwrap_or(0) as f32;
            let b = (0..256).rev().find(|&i| over(&mut high_seen, i)).unwrap_or(255) as f32;
            // Dihaluskan antar frame agar tidak berkedip.
            let (pa, pb) = history.range.unwrap_or((a, b));
            let range = (pa * 0.9 + a * 0.1, pb * 0.9 + b * 0.1);
            history.range = Some(range);
            (low, high) = (range.0, range.1.max(range.0 + 32.0));
        }

        let curve = self.curve(low, high);
        let saturation = if self.grayscale { 0 } else { (256.0 * (1.0 + self.saturation / 100.0)) as i32 };
        for p in pixels.chunks_exact_mut(4) {
            for c in &mut p[..3] {
                *c = curve[*c as usize];
            }
            if saturation != 256 {
                let y = luma(p) as i32;
                for c in &mut p[..3] {
                    *c = (y + (*c as i32 - y) * saturation / 256).clamp(0, 255) as u8;
                }
            }
        }

        if self.sharpen > 0.0 {
            let amount = (self.sharpen / 100.0 * 160.0) as i32;
            let source = pixels.to_vec();
            let row = width * 4;
            for i in row..pixels.len().saturating_sub(row) {
                let x = i % row;
                if i % 4 == 3 || x < 4 || x >= row - 4 {
                    continue;
                }
                let center = source[i] as i32;
                let around = source[i - 4] as i32 + source[i + 4] as i32 + source[i - row] as i32 + source[i + row] as i32;
                pixels[i] = (center + (center * 4 - around) * amount / 256).clamp(0, 255) as u8;
            }
        }
    }

    /// Isi panel pengaturan; true bila ada yang berubah.
    pub fn editor(&mut self, ui: &mut egui::Ui) -> bool {
        let before = *self;
        ui.horizontal_wrapped(|ui| {
            let presets = [
                (t!("Asli", "Original"), Self::default()),
                (t!("Terangkan", "Brighten"), Self { shadow: 60.0, gamma: 25.0, ..Default::default() }),
                (t!("Malam", "Night"), Self { shadow: 75.0, gamma: 40.0, denoise: 70.0, sharpen: 25.0, ..Default::default() }),
                (t!("Tajam", "Sharp"), Self { sharpen: 60.0, contrast: 10.0, ..Default::default() }),
                (t!("Negatif", "Negative"), Self { negative: true, ..Default::default() }),
            ];
            for (name, preset) in presets {
                let fill = if *self == preset { theme::LIME } else { theme::WHITE };
                if theme::button(ui, name, fill).clicked() {
                    *self = preset;
                }
            }
        });
        egui::Grid::new("sliders").num_columns(2).show(ui, |ui| {
            for (name, value, min) in [
                (t!("Kecerahan", "Brightness"), &mut self.brightness, -100.0),
                (t!("Kontras", "Contrast"), &mut self.contrast, -100.0),
                (t!("Bayangan", "Shadows"), &mut self.shadow, -100.0),
                (t!("Highlight", "Highlights"), &mut self.highlight, -100.0),
                ("Gamma", &mut self.gamma, -100.0),
                (t!("Saturasi", "Saturation"), &mut self.saturation, -100.0),
                (t!("Ketajaman", "Sharpness"), &mut self.sharpen, 0.0),
                (t!("Redam noise", "Denoise"), &mut self.denoise, 0.0),
            ] {
                ui.label(name);
                ui.add(egui::Slider::new(value, min..=100.0).fixed_decimals(0));
                ui.end_row();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.auto_contrast, t!("Kontras otomatis", "Auto contrast"));
            ui.checkbox(&mut self.negative, t!("Negatif", "Negative"));
            ui.checkbox(&mut self.grayscale, t!("Hitam putih", "Black and white"));
            ui.checkbox(&mut self.mirror, t!("Cermin", "Mirror"));
            ui.checkbox(&mut self.flip, t!("Balik", "Flip"));
        });
        *self != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(adjust: Adjust, pixel: [u8; 4]) -> Vec<u8> {
        let mut pixels = pixel.repeat(9);
        adjust.apply(&mut pixels, 3, &mut History::default());
        pixels[16..20].to_vec()
    }

    #[test]
    fn adjustments_behave() {
        let gray = [60, 60, 60, 255];
        assert_eq!(run(Adjust::default(), gray), gray);
        assert_eq!(run(Adjust { negative: true, ..Default::default() }, gray), [195, 195, 195, 255]);
        assert!(run(Adjust { shadow: 80.0, ..Default::default() }, gray)[0] > 90);
        assert!(run(Adjust { shadow: 80.0, ..Default::default() }, [250, 250, 250, 255])[0] <= 251);
        let mono = run(Adjust { grayscale: true, ..Default::default() }, [200, 20, 20, 255]);
        assert!(mono[0] == mono[1] && mono[1] == mono[2]);
        // Bidang rata tidak berubah oleh penajaman.
        assert_eq!(run(Adjust { sharpen: 100.0, ..Default::default() }, gray), gray);
    }
}
