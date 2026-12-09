//! Title bar menyatu: jendela tanpa bingkai OS, tombol jendela dan tepi resize buatan sendiri.
use crate::theme;
use eframe::egui::{self, pos2, vec2, Rect, ResizeDirection, ViewportCommand};

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

/// Area bar atas yang bisa diseret. Panggil sebelum widget lain supaya tombol tetap diprioritaskan.
pub fn drag_area(ui: &mut egui::Ui) {
    let rect = ui.max_rect();
    let response = ui.interact(rect, ui.scope_id().with("titlebar"), egui::Sense::click_and_drag());
    if response.double_clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized(ui.ctx())));
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// Tombol minimize, maximize, tutup; diletakkan di layout kanan-ke-kiri.
pub fn window_buttons(ui: &mut egui::Ui) {
    for index in 0..3 {
        let (rect, response) = ui.allocate_exact_size(vec2(34.0, 26.0), egui::Sense::click());
        let close = index == 0;
        let hover = response.hovered();
        let fill = match (hover, close) {
            (true, true) => theme::CORAL,
            (true, false) => theme::LIME,
            _ => theme::INK,
        };
        let color = if hover { theme::INK } else { theme::PAPER };
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, fill);
        let c = rect.center();
        let stroke = egui::Stroke::new(2.0, color);
        match index {
            0 => {
                painter.line_segment([c + vec2(-6.0, -6.0), c + vec2(6.0, 6.0)], stroke);
                painter.line_segment([c + vec2(-6.0, 6.0), c + vec2(6.0, -6.0)], stroke);
            }
            1 => {
                painter.rect_stroke(Rect::from_center_size(c, vec2(12.0, 11.0)), 0.0, stroke, egui::StrokeKind::Middle);
            }
            _ => {
                painter.line_segment([c + vec2(-6.0, 4.0), c + vec2(6.0, 4.0)], stroke);
            }
        }
        if response.clicked() {
            let command = match index {
                0 => ViewportCommand::Close,
                1 => ViewportCommand::Maximized(!maximized(ui.ctx())),
                _ => ViewportCommand::Minimized(true),
            };
            ui.ctx().send_viewport_cmd(command);
        }
    }
}

/// Tepi jendela untuk mengubah ukuran. Panggil paling akhir.
pub fn resize_edges(ctx: &egui::Context) {
    use egui::CursorIcon as C;
    use ResizeDirection as D;
    if maximized(ctx) {
        return;
    }
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.content_rect();
    const EDGE: f32 = 5.0;
    let west = p.x <= r.left() + EDGE;
    let east = p.x >= r.right() - EDGE;
    let north = p.y <= r.top() + EDGE;
    let south = p.y >= r.bottom() - EDGE;
    let (direction, cursor) = match (north, south, west, east) {
        (true, _, true, _) => (D::NorthWest, C::ResizeNorthWest),
        (true, _, _, true) => (D::NorthEast, C::ResizeNorthEast),
        (_, true, true, _) => (D::SouthWest, C::ResizeSouthWest),
        (_, true, _, true) => (D::SouthEast, C::ResizeSouthEast),
        (true, ..) => (D::North, C::ResizeNorth),
        (_, true, ..) => (D::South, C::ResizeSouth),
        (_, _, true, _) => (D::West, C::ResizeWest),
        (_, _, _, true) => (D::East, C::ResizeEast),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
    // Garis tipis agar tepi terlihat.
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("edge"));
    let mark = Rect::from_center_size(pos2(p.x.clamp(r.left(), r.right()), p.y.clamp(r.top(), r.bottom())), vec2(4.0, 4.0));
    ctx.layer_painter(layer).rect_filled(mark, 0.0, theme::LIME);
}
