//! Garis waktu playback yang bisa diperbesar: scroll = zoom, seret = scrubbing.
use crate::dvrip::Record;
use crate::theme;
use eframe::egui;

const DAY: f64 = 86_400.0;
const SPANS: [(f64, &str, &str); 6] = [(DAY, "24 jam", "24 h"), (21_600.0, "6 jam", "6 h"), (3600.0, "1 jam", "1 h"), (600.0, "10 mnt", "10 min"), (120.0, "2 mnt", "2 min"), (30.0, "30 dtk", "30 s")];

/// Bagian hari yang sedang ditampilkan, dalam detik.
pub struct Timeline {
    start: f64,
    span: f64,
    /// Posisi putar sebelumnya, untuk mengikuti saat keluar dari tampilan.
    last: Option<u32>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { start: 0.0, span: DAY, last: None }
    }
}

pub fn clock(s: u32) -> String {
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Detik sejak tengah malam dari "YYYY-MM-DD HH:MM:SS".
pub fn seconds(stamp: &str) -> Option<u32> {
    let time = chrono::NaiveTime::parse_from_str(stamp.get(11..)?, "%H:%M:%S").ok()?;
    Some(chrono::Timelike::num_seconds_from_midnight(&time))
}

impl Timeline {
    /// Ubah lebar tampilan dengan detik `anchor` tetap di tempatnya.
    fn zoom(&mut self, anchor: f64, span: f64) {
        let span = span.clamp(SPANS[SPANS.len() - 1].0, DAY);
        self.start = anchor - (anchor - self.start) * span / self.span;
        self.span = span;
        self.pan(0.0);
    }

    fn pan(&mut self, seconds: f64) {
        self.start = (self.start + seconds).clamp(0.0, DAY - self.span);
    }

    /// Mengembalikan (rekaman, detik di dalamnya) yang dipilih.
    pub fn ui(&mut self, ui: &mut egui::Ui, records: &[Record], playing: Option<u32>) -> Option<(Record, u32)> {
        // Ikuti garis putar hanya saat ia baru saja keluar dari tampilan.
        let inside = |t: u32, start: f64, span: f64| (start..=start + span).contains(&(t as f64));
        if let Some(now) = playing {
            if self.last.is_some_and(|l| inside(l, self.start, self.span)) && !inside(now, self.start, self.span) {
                self.start = now as f64 - self.span * 0.1;
                self.pan(0.0);
            }
        }
        self.last = playing;

        ui.horizontal(|ui| {
            ui.label(t!("Zoom", "Zoom"));
            let focus = playing.map_or(self.start + self.span / 2.0, f64::from);
            for (span, id, en) in SPANS {
                let text = t!(id, en);
                let fill = if self.span == span { theme::VIOLET } else { theme::WHITE };
                if theme::button(ui, text, fill).clicked() {
                    self.span = span;
                    self.start = focus - span / 2.0;
                    self.pan(0.0);
                }
            }
            if theme::button(ui, "<", theme::WHITE).clicked() {
                self.pan(-self.span / 2.0);
            }
            if theme::button(ui, ">", theme::WHITE).clicked() {
                self.pan(self.span / 2.0);
            }
            ui.label(t!("scroll = zoom, seret = pilih waktu", "scroll = zoom, drag = pick a time"));
        });

        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::click_and_drag());
        let bar = egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.min.y + 32.0));
        if let Some(pointer) = response.hover_pos() {
            let under = self.start + ((pointer.x - bar.left()) / bar.width()) as f64 * self.span;
            let scroll = ui.input(|i| i.smooth_scroll_delta);
            if scroll.y != 0.0 {
                self.zoom(under, self.span * (-scroll.y as f64 * 0.005).exp());
            }
            if scroll.x != 0.0 {
                self.pan(-scroll.x as f64 / bar.width() as f64 * self.span);
            }
        }
        let (start, span) = (self.start, self.span);
        let x = |s: f64| bar.left() + (bar.width() as f64 * (s - start) / span) as f32;
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(bar, 0.0, theme::WHITE);
        let ranges = || {
            records.iter().filter_map(|r| {
                let (a, b) = (seconds(&r.begin)?, seconds(&r.end)?);
                // Rekaman yang melewati tengah malam dipotong di ujung hari.
                Some((r, a, if b < a { DAY as u32 } else { b }))
            })
        };
        for (_, a, b) in ranges() {
            let block = egui::Rect::from_x_y_ranges(x(a as f64)..=x(b as f64).max(x(a as f64) + 2.0), bar.y_range());
            painter.rect_filled(block, 0.0, theme::LIME);
        }
        // Jarak garis dipilih agar label tidak bertumpuk.
        let step = [1.0, 5.0, 10.0, 30.0, 60.0, 300.0, 600.0, 1800.0, 3600.0, 10_800.0]
            .into_iter()
            .find(|s| bar.width() as f64 * s / span >= 70.0)
            .unwrap_or(21_600.0);
        let mut tick = (start / step).ceil() * step;
        while tick <= start + span {
            let t = tick as u32;
            let mut text = clock(t);
            if step >= 60.0 {
                text.truncate(5);
            }
            painter.vline(x(tick), bar.y_range(), egui::Stroke::new(1.0, theme::INK.gamma_multiply(0.4)));
            painter.text(egui::pos2(x(tick), bar.bottom() + 2.0), egui::Align2::CENTER_TOP, text,
                egui::FontId::proportional(11.0), theme::INK);
            tick += step;
        }
        painter.rect_stroke(bar, 0.0, egui::Stroke::new(2.0, theme::INK), egui::StrokeKind::Inside);
        let marker = |at: f64, color| {
            let line = egui::Rect::from_x_y_ranges(x(at) - 1.5..=x(at) + 1.5, bar.y_range());
            painter.rect_filled(line, 0.0, color);
        };
        if let Some(now) = playing {
            marker(now as f64, theme::CORAL);
        }

        let pointer = response.interact_pointer_pos().or(response.hover_pos())?;
        let at = (start + ((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0) as f64 * span) as u32;
        if response.dragged() {
            marker(at as f64, theme::VIOLET);
        }
        let hit = ranges().find(|(_, a, b)| (*a..=*b).contains(&at));
        let picked = response.clicked() || response.drag_stopped();
        let tip = match hit {
            Some(_) => clock(at),
            None => tf!("{} (tidak ada rekaman)", "{} (no recording)", clock(at)),
        };
        response.on_hover_text_at_pointer(tip);
        hit.filter(|_| picked).map(|(record, a, _)| (record.clone(), at - a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_anchor_and_stays_within_the_day() {
        let mut line = Timeline::default();
        line.zoom(43_200.0, 3600.0);
        assert_eq!((line.start, line.span), (41_400.0, 3600.0));
        line.pan(1e9);
        assert_eq!(line.start, DAY - 3600.0);
        line.zoom(0.0, 1.0);
        assert_eq!(line.span, 30.0);
    }
}
