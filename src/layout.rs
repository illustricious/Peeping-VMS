//! Susunan kotak kamera. ID layout = jumlah kotaknya; 0 = otomatis.
use crate::theme;
use eframe::egui::{self, pos2, vec2, Rect};

/// Kotak dalam satuan grid: (x, y, lebar, tinggi). Tiap satuan berbentuk 16:9.
pub type Cell = (u8, u8, u8, u8);

pub const ALL: [(usize, &str, &str); 13] = [
    (1, "1", "1"),
    (2, "2", "2"),
    (3, "1 besar + 2", "1 large + 2"),
    (4, "4", "4"),
    (5, "Besar di tengah + 4", "Large in the middle + 4"),
    (6, "1 besar + 5", "1 large + 5"),
    (7, "3 besar + 4", "3 large + 4"),
    (8, "1 besar + 7", "1 large + 7"),
    (9, "9", "9"),
    (10, "2 besar + 8", "2 large + 8"),
    (12, "12", "12"),
    (13, "Besar di tengah + 12", "Large in the middle + 12"),
    (16, "16", "16"),
];

fn uniform(cols: u8, rows: u8) -> Vec<Cell> {
    (0..rows).flat_map(|y| (0..cols).map(move |x| (x, y, 1, 1))).collect()
}

/// (kolom, baris, kotak). Kotak pertama adalah yang utama.
pub fn cells(count: usize) -> (u8, u8, Vec<Cell>) {
    match count {
        2 => (2, 1, uniform(2, 1)),
        3 => (3, 2, vec![(0, 0, 2, 2), (2, 0, 1, 1), (2, 1, 1, 1)]),
        5 => (4, 2, vec![(1, 0, 2, 2), (0, 0, 1, 1), (0, 1, 1, 1), (3, 0, 1, 1), (3, 1, 1, 1)]),
        6 => (3, 3, vec![(0, 0, 2, 2), (2, 0, 1, 1), (2, 1, 1, 1), (0, 2, 1, 1), (1, 2, 1, 1), (2, 2, 1, 1)]),
        // Dua besar di atas; di bawah satu besar di tengah diapit dua kecil tiap sisi.
        7 => (4, 4, vec![(0, 0, 2, 2), (2, 0, 2, 2), (1, 2, 2, 2), (0, 2, 1, 1), (0, 3, 1, 1), (3, 2, 1, 1), (3, 3, 1, 1)]),
        8 => {
            let mut list = vec![(0, 0, 3, 3)];
            list.extend((0..3).map(|y| (3, y, 1, 1)));
            list.extend((0..4).map(|x| (x, 3, 1, 1)));
            (4, 4, list)
        }
        10 => {
            let mut list = vec![(0, 0, 2, 2), (2, 0, 2, 2)];
            list.extend((2..4).flat_map(|y| (0..4).map(move |x| (x, y, 1, 1))));
            (4, 4, list)
        }
        12 => (4, 3, uniform(4, 3)),
        13 => {
            let mut list = vec![(1, 1, 2, 2)];
            list.extend(uniform(4, 4).into_iter().filter(|&(x, y, ..)| !((1..3).contains(&x) && (1..3).contains(&y))));
            (4, 4, list)
        }
        n => {
            let cols = (n.max(1) as f32).sqrt().ceil() as u8;
            let rows = n.max(1).div_ceil(cols as usize) as u8;
            let mut list = uniform(cols, rows);
            list.truncate(n.max(1));
            (cols, rows, list)
        }
    }
}

/// Posisi tiap kotak di dalam `area`, dengan rasio 16:9 terjaga.
pub fn rects(count: usize, area: Rect) -> Vec<Rect> {
    let (cols, rows, list) = cells(count);
    let unit_x = (area.width() / cols as f32).min(area.height() / rows as f32 * 16.0 / 9.0);
    let unit = vec2(unit_x, unit_x * 9.0 / 16.0);
    let origin = area.center() - vec2(cols as f32, rows as f32) * unit / 2.0;
    list.into_iter()
        .map(|(x, y, w, h)| Rect::from_min_size(origin + vec2(x as f32, y as f32) * unit, vec2(w as f32, h as f32) * unit))
        .collect()
}

/// Tombol bergambar miniatur layout.
pub fn button(ui: &mut egui::Ui, count: usize, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(36.0, 26.0), egui::Sense::click());
    let fill = if selected { theme::VIOLET } else if response.hovered() { theme::LIME } else { theme::WHITE };
    ui.painter().rect(rect, 0.0, fill, egui::Stroke::new(2.0, theme::INK), egui::StrokeKind::Inside);
    let (cols, rows, list) = cells(count);
    let inner = rect.shrink(4.0);
    let unit = vec2(inner.width() / cols as f32, inner.height() / rows as f32);
    let color = if selected { theme::WHITE } else { theme::INK };
    for (x, y, w, h) in list {
        let min = pos2(inner.left() + x as f32 * unit.x, inner.top() + y as f32 * unit.y);
        let cell = Rect::from_min_size(min, vec2(w as f32 * unit.x, h as f32 * unit.y));
        ui.painter().rect_filled(cell.shrink(0.6), 0.0, color);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_keeps_16_by_9() {
        for size in [vec2(1000.0, 300.0), vec2(300.0, 1000.0)] {
            let area = Rect::from_min_size(egui::Pos2::ZERO, size);
            for rect in rects(5, area) {
                assert!((rect.width() / rect.height() - 16.0 / 9.0).abs() < 0.001);
                assert!(area.expand(0.01).contains_rect(rect));
            }
        }
    }

    #[test]
    fn every_layout_is_complete_and_does_not_overlap() {
        for (count, ..) in ALL {
            let (cols, rows, list) = cells(count);
            assert_eq!(list.len(), count, "layout {count}");
            let mut used = std::collections::HashSet::new();
            for (x, y, w, h) in list {
                assert!(x + w <= cols && y + h <= rows, "layout {count}");
                for dx in 0..w {
                    for dy in 0..h {
                        assert!(used.insert((x + dx, y + dy)), "layout {count} tumpang tindih");
                    }
                }
            }
        }
    }
}
