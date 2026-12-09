//! Latar layar login: gelombang warna psikedelik dengan ikon-ikon melayang.
//! Gerakannya sengaja lambat dan tanpa kedipan.
use eframe::egui::{self, epaint::Hsva, pos2, vec2, Color32, Mesh, Pos2, Rect, Shape, Stroke, Vec2};
use std::f32::consts::{PI, TAU};

fn waves(painter: &egui::Painter, area: Rect, t: f32) {
    const COLS: u32 = 64;
    const ROWS: u32 = 40;
    let mut mesh = Mesh::default();
    for y in 0..=ROWS {
        for x in 0..=COLS {
            let p = vec2(x as f32 / COLS as f32, y as f32 / ROWS as f32);
            let d = (p - vec2(0.5, 0.5)) * vec2(area.width() / area.height().max(1.0), 1.0);
            let swirl = d.length() * 11.0 - t * 0.9 + (d.y.atan2(d.x) * 5.0 + t * 0.4).sin() * 1.3;
            let ripple = (p.x * 7.0 + t * 0.5).sin() + (p.y * 9.0 - t * 0.35).cos();
            let hue = (swirl.sin() * 0.18 + ripple * 0.11 + t * 0.025 + d.length() * 0.35).rem_euclid(1.0);
            let value = 0.55 + 0.3 * (swirl * 1.7).sin().abs();
            mesh.colored_vertex(area.min + p * area.size(), Hsva::new(hue, 0.85, value, 1.0).into());
        }
    }
    for y in 0..ROWS {
        for x in 0..COLS {
            let a = y * (COLS + 1) + x;
            let b = a + COLS + 1;
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(a + 1, b + 1, b);
        }
    }
    painter.add(mesh);
}

/// Pena dalam koordinat ikon (-1..1), sudah diputar dan diskalakan.
struct Pen<'a> {
    painter: &'a egui::Painter,
    center: Pos2,
    size: f32,
    angle: f32,
    color: Color32,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        let (s, c) = self.angle.sin_cos();
        self.center + vec2(x * c - y * s, x * s + y * c) * self.size
    }

    /// Warna detail (mata, lubang) yang tetap kontras dengan badan ikon.
    fn hole(&self) -> Color32 {
        if self.color == DARK { Color32::WHITE } else { DARK }
    }

    fn stroke(&self) -> Stroke {
        Stroke::new((self.size * 0.09).max(1.5), self.color)
    }

    fn line(&self, points: &[(f32, f32)], closed: bool) {
        let points: Vec<Pos2> = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.painter.add(if closed {
            Shape::closed_line(points, self.stroke())
        } else {
            Shape::line(points, self.stroke())
        });
    }

    /// Hanya untuk bentuk cembung.
    fn fill(&self, points: &[(f32, f32)], color: Color32) {
        let points = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    }

    fn ring(&self, x: f32, y: f32, radius: f32) {
        self.painter.circle_stroke(self.at(x, y), radius * self.size, self.stroke());
    }

    fn dot(&self, x: f32, y: f32, radius: f32, color: Color32) {
        self.painter.circle_filled(self.at(x, y), radius * self.size, color);
    }
}

fn eye(pen: &Pen) {
    pen.line(&[(0.0, -1.0), (0.95, 0.68), (-0.95, 0.68)], true);
    let lid = |sign: f32| -> Vec<(f32, f32)> {
        (0..=12).map(|i| i as f32 / 6.0 - 1.0).map(|x| (x * 0.44, 0.18 + sign * 0.24 * (1.0 - x * x))).collect()
    };
    pen.line(&lid(-1.0), false);
    pen.line(&lid(1.0), false);
    pen.dot(0.0, 0.18, 0.13, pen.color);
}

fn nuclear(pen: &Pen) {
    pen.ring(0.0, 0.0, 0.98);
    for blade in 0..3 {
        let base = blade as f32 * TAU / 3.0 - PI / 2.0;
        // Tiap bilah dipecah jadi potongan cembung.
        for step in 0..6 {
            let a = base - PI / 6.0 + step as f32 * PI / 18.0;
            let b = a + PI / 18.0;
            let p = |angle: f32, r: f32| (angle.cos() * r, angle.sin() * r);
            pen.fill(&[p(a, 0.24), p(a, 0.8), p(b, 0.8), p(b, 0.24)], pen.color);
        }
    }
    pen.dot(0.0, 0.0, 0.15, pen.color);
}

fn leaf(pen: &Pen) {
    // (arah dalam derajat dari atas, panjang)
    for (degrees, length) in [(0.0f32, 1.0f32), (36.0, 0.86), (-36.0, 0.86), (74.0, 0.66), (-74.0, 0.66), (115.0, 0.4), (-115.0, 0.4)] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let point = |along: f32, side: f32| (along * sin + side * cos, 0.3 - along * cos + side * sin);
        let width = length * 0.13;
        pen.fill(
            &[point(0.0, 0.0), point(length * 0.45, width), point(length, 0.0), point(length * 0.45, -width)],
            pen.color,
        );
    }
    pen.line(&[(0.0, 0.3), (0.04, 0.95)], false);
}

fn peace(pen: &Pen) {
    pen.ring(0.0, 0.0, 0.95);
    pen.line(&[(0.0, -0.95), (0.0, 0.95)], false);
    pen.line(&[(0.0, 0.0), (-0.67, 0.67)], false);
    pen.line(&[(0.0, 0.0), (0.67, 0.67)], false);
}

fn alien(pen: &Pen) {
    let head: Vec<(f32, f32)> = (0..24)
        .map(|i| {
            let (s, c) = (i as f32 / 24.0 * TAU).sin_cos();
            // Dahi lebar, dagu meruncing.
            (c * 0.8 * (1.0 - 0.45 * s.max(0.0)), s * if s > 0.0 { 0.98 } else { 0.72 })
        })
        .collect();
    pen.fill(&head, pen.color);
    for side in [-1.0f32, 1.0] {
        let eye: Vec<(f32, f32)> = (0..16)
            .map(|i| {
                let (s, c) = (i as f32 / 16.0 * TAU).sin_cos();
                let (x, y) = (c * 0.3, s * 0.15);
                let (ts, tc) = (side * 0.55).sin_cos();
                (side * 0.33 + x * tc - y * ts, 0.02 + x * ts + y * tc)
            })
            .collect();
        pen.fill(&eye, pen.hole());
    }
}

fn hacker(pen: &Pen, t: f32) {
    pen.line(&[(-1.0, -0.72), (1.0, -0.72), (1.0, 0.72), (-1.0, 0.72)], true);
    pen.line(&[(-1.0, -0.42), (1.0, -0.42)], false);
    for x in [-0.8, -0.6, -0.4] {
        pen.dot(x, -0.57, 0.06, pen.color);
    }
    pen.line(&[(-0.65, -0.15), (-0.3, 0.1), (-0.65, 0.35)], false);
    // Kursor berkedip pelan.
    if (t * 0.8).fract() < 0.6 {
        pen.line(&[(-0.1, 0.38), (0.45, 0.38)], false);
    }
}

fn oval(cx: f32, cy: f32, rx: f32, ry: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    (0..=20)
        .map(|i| {
            let (s, c) = (from + (to - from) * i as f32 / 20.0).sin_cos();
            (cx + c * rx, cy + s * ry)
        })
        .collect()
}

const DARK: Color32 = Color32::from_rgb(14, 14, 16);

fn ufo(pen: &Pen, t: f32) {
    pen.fill(&oval(0.0, -0.05, 0.45, 0.5, PI, TAU), pen.color);
    pen.fill(&oval(0.0, 0.1, 1.0, 0.32, 0.0, TAU), pen.color);
    for (i, x) in [-0.55f32, 0.0, 0.55].into_iter().enumerate() {
        // Lampu bergantian pelan.
        let lit = (t * 0.7) as usize % 3 == i;
        pen.dot(x, 0.12, 0.09, if lit { Color32::from_rgb(255, 92, 70) } else { pen.hole() });
    }
    pen.line(&[(-0.35, 0.45), (-0.7, 0.98)], false);
    pen.line(&[(0.35, 0.45), (0.7, 0.98)], false);
}

fn skull(pen: &Pen) {
    pen.fill(&oval(0.0, -0.2, 0.82, 0.72, 0.0, TAU), pen.color);
    pen.fill(&[(-0.45, 0.3), (0.45, 0.3), (0.38, 0.85), (-0.38, 0.85)], pen.color);
    for x in [-0.33, 0.33] {
        pen.dot(x, -0.12, 0.22, pen.hole());
    }
    pen.fill(&[(0.0, 0.12), (0.12, 0.34), (-0.12, 0.34)], pen.hole());
    for x in [-0.18, 0.0, 0.18] {
        pen.dot(x, 0.68, 0.055, pen.hole());
    }
}

fn mushroom(pen: &Pen) {
    pen.fill(&oval(0.0, 0.05, 0.98, 0.9, PI, TAU), pen.color);
    pen.fill(&[(-0.25, 0.05), (0.25, 0.05), (0.36, 0.92), (-0.36, 0.92)], pen.color);
    for (x, y, r) in [(-0.45, -0.3, 0.16), (0.05, -0.55, 0.14), (0.48, -0.22, 0.15)] {
        pen.dot(x, y, r, pen.hole());
    }
}

fn biohazard(pen: &Pen) {
    for blade in 0..3 {
        let a = blade as f32 * TAU / 3.0 - PI / 2.0;
        pen.ring(a.cos() * 0.45, a.sin() * 0.45, 0.5);
    }
    pen.ring(0.0, 0.0, 0.42);
    pen.dot(0.0, 0.0, 0.14, pen.color);
}

fn yin_yang(pen: &Pen) {
    pen.fill(&oval(0.0, 0.0, 0.95, 0.95, -PI / 2.0, PI / 2.0), pen.color);
    pen.dot(0.0, -0.475, 0.475, pen.color);
    pen.dot(0.0, 0.475, 0.475, pen.hole());
    pen.dot(0.0, -0.475, 0.13, pen.hole());
    pen.dot(0.0, 0.475, 0.13, pen.color);
    pen.ring(0.0, 0.0, 0.95);
}

fn cctv(pen: &Pen) {
    pen.fill(&[(-0.95, -0.6), (0.55, -0.3), (0.4, 0.3), (-1.0, 0.0)], pen.color);
    pen.fill(&[(0.55, -0.2), (0.95, -0.12), (0.85, 0.28), (0.45, 0.2)], pen.color);
    pen.dot(-0.65, -0.28, 0.14, pen.hole());
    pen.line(&[(-0.1, 0.2), (-0.1, 0.65), (0.75, 0.65)], false);
    pen.line(&[(0.75, 0.35), (0.75, 0.95)], false);
}

fn lock(pen: &Pen) {
    pen.line(&oval(0.0, -0.3, 0.45, 0.55, PI, TAU), false);
    pen.line(&[(-0.45, -0.3), (-0.45, 0.0)], false);
    pen.line(&[(0.45, -0.3), (0.45, 0.0)], false);
    pen.fill(&[(-0.75, -0.05), (0.75, -0.05), (0.75, 0.95), (-0.75, 0.95)], pen.color);
    pen.dot(0.0, 0.34, 0.16, pen.hole());
    pen.fill(&[(-0.07, 0.4), (0.07, 0.4), (0.1, 0.7), (-0.1, 0.7)], pen.hole());
}

fn bolt(pen: &Pen) {
    pen.fill(&[(0.15, -1.0), (-0.55, 0.15), (0.05, 0.15)], pen.color);
    pen.fill(&[(-0.05, -0.15), (0.55, -0.15), (-0.15, 1.0)], pen.color);
}

fn planet(pen: &Pen) {
    pen.dot(0.0, 0.0, 0.55, pen.color);
    pen.line(&oval(0.0, 0.0, 1.05, 0.3, -0.15, PI + 0.15), false);
}

fn fingerprint(pen: &Pen) {
    for i in 1..=4 {
        let r = i as f32 * 0.23;
        pen.line(&oval(0.0, 0.1, r * 0.85, r, PI * 0.8, PI * (2.1 + 0.1 * (i % 2) as f32)), false);
    }
}

/// Angka acak tetap dari indeks, 0..1.
fn noise(i: usize, salt: f32) -> f32 {
    ((i as f32 * 12.9898 + salt).sin() * 43_758.547).rem_euclid(1.0)
}

fn matrix_rain(painter: &egui::Painter, area: Rect, t: f32) {
    let columns = (area.width() / 28.0) as usize;
    for i in 0..columns {
        let speed = 30.0 + 50.0 * noise(i, 1.0);
        let head = (t * speed + noise(i, 2.0) * 2000.0).rem_euclid(area.height() + 220.0);
        for k in 0..9 {
            let y = head - k as f32 * 18.0;
            if !(0.0..area.height()).contains(&y) {
                continue;
            }
            let bit = if noise(i * 31 + k, (t * 0.7).floor()) > 0.5 { "1" } else { "0" };
            painter.text(
                pos2(area.left() + i as f32 * 28.0 + 12.0, area.top() + y),
                egui::Align2::CENTER_CENTER,
                bit,
                egui::FontId::monospace(15.0),
                Color32::from_rgb(198, 255, 52).gamma_multiply(0.55 * (1.0 - k as f32 / 9.0)),
            );
        }
    }
}

pub fn paint(ui: &egui::Ui, area: Rect) {
    let t = ui.input(|i| i.time) as f32;
    let painter = ui.painter_at(area);
    waves(&painter, area, t);
    matrix_rain(&painter, area, t);
    const COLS: usize = 11;
    const ROWS: usize = 7;
    for i in 0..COLS * ROWS {
        let size = 17.0 + 30.0 * noise(i, 3.0).powi(2);
        let drift: Vec2 = vec2((noise(i, 4.0) - 0.5) * 30.0, -(8.0 + 22.0 * noise(i, 5.0)));
        let span = area.size() + Vec2::splat(size * 2.5);
        // Disebar merata dalam grid, lalu melayang dan muncul lagi dari sisi seberang.
        let start = vec2((i % COLS) as f32 + noise(i, 6.0) * 0.6, (i / COLS) as f32 + noise(i, 7.0) * 0.6)
            / vec2(COLS as f32, ROWS as f32)
            * span;
        let moved = start + drift * t;
        let center = area.min + vec2(moved.x.rem_euclid(span.x), moved.y.rem_euclid(span.y)) - Vec2::splat(size * 1.25);
        let angle = (t * (0.2 + noise(i, 8.0) * 0.35) + i as f32).sin() * 0.5;
        let color = [
            Color32::WHITE,
            Color32::from_rgb(198, 255, 52),
            DARK,
            Color32::from_rgb(255, 230, 60),
            Color32::from_rgb(110, 240, 255),
        ][i % 5];
        // Bayangan keras ala neobrutalisme.
        for (offset, color) in [(vec2(3.0, 3.0), Color32::from_black_alpha(110)), (Vec2::ZERO, color)] {
            let pen = Pen { painter: &painter, center: center + offset, size, angle, color };
            // Lompatan 5 agar ikon sejenis tidak berderet.
            match (i * 5) % 16 {
                0 => eye(&pen),
                1 => nuclear(&pen),
                2 => leaf(&pen),
                3 => peace(&pen),
                4 => alien(&pen),
                5 => hacker(&pen, t),
                6 => ufo(&pen, t),
                7 => skull(&pen),
                8 => mushroom(&pen),
                9 => biohazard(&pen),
                10 => yin_yang(&pen),
                11 => cctv(&pen),
                12 => lock(&pen),
                13 => bolt(&pen),
                14 => planet(&pen),
                _ => fingerprint(&pen),
            }
        }
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}
