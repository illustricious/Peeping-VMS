//! Tampilan video yang dipakai live dan playback: digital zoom dan penggambaran.
use crate::theme;
use eframe::egui::{self, pos2, vec2, Rect, Vec2};

const MAX_ZOOM: f32 = 8.0;

/// Digital zoom: `center` adalah titik tengah area yang dilihat, dalam koordinat 0..1.
#[derive(Clone, Copy)]
pub struct Zoom {
    pub factor: f32,
    center: Vec2,
}

impl Default for Zoom {
    fn default() -> Self {
        Self { factor: 1.0, center: vec2(0.5, 0.5) }
    }
}

impl Zoom {
    pub fn active(&self) -> bool {
        self.factor > 1.0
    }

    pub fn uv(&self) -> Rect {
        let size = Vec2::splat(1.0 / self.factor);
        Rect::from_center_size(self.center.to_pos2(), size)
    }

    fn clamp(&mut self) {
        let half = 0.5 / self.factor;
        self.center.x = self.center.x.clamp(half, 1.0 - half);
        self.center.y = self.center.y.clamp(half, 1.0 - half);
    }

    /// Perbesar dengan titik `anchor` (0..1 di dalam kotak) tetap di tempatnya.
    pub fn zoom_at(&mut self, anchor: Vec2, multiplier: f32) {
        let uv = self.uv();
        let point = uv.min.to_vec2() + anchor * uv.size();
        self.factor = (self.factor * multiplier).clamp(1.0, MAX_ZOOM);
        self.center = point + (Vec2::splat(0.5) - anchor) / self.factor;
        self.clamp();
    }

    /// Scroll untuk zoom, geser untuk berpindah saat sedang zoom.
    pub fn handle(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect) {
        if let Some(pointer) = response.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.zoom_at((pointer - rect.min) / rect.size(), (scroll * 0.004).exp());
            }
        }
        if self.active() && response.dragged_by(egui::PointerButton::Primary) {
            self.center -= response.drag_delta() / rect.size() / self.factor;
            self.clamp();
        }
    }
}

/// `label` None = siaran murni tanpa bingkai (layar penuh).
pub fn paint_video(
    painter: &egui::Painter,
    rect: Rect,
    texture: Option<&egui::TextureHandle>,
    uv: Rect,
    label: Option<&str>,
) {
    if label.is_some() {
        painter.rect_filled(rect.translate(vec2(4.0, 4.0)), 0.0, theme::INK);
        painter.rect_filled(rect, 0.0, egui::Color32::from_gray(30));
    } else {
        painter.rect_filled(rect, 0.0, egui::Color32::BLACK);
    }
    if let Some(t) = texture {
        painter.image(t.id(), rect, uv, egui::Color32::WHITE);
    }
    let Some(label) = label else { return };
    painter.rect_stroke(rect, 0.0, egui::Stroke::new(3.0, theme::INK), egui::StrokeKind::Inside);
    let text = painter.layout_no_wrap(label.to_string(), egui::FontId::proportional(13.0), theme::INK);
    let tag = Rect::from_min_size(rect.min, text.size() + vec2(12.0, 6.0));
    painter.rect_filled(tag, 0.0, theme::LIME);
    painter.galley(pos2(tag.min.x + 6.0, tag.min.y + 3.0), text, theme::INK);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_anchor_and_stays_inside() {
        let mut zoom = Zoom::default();
        zoom.zoom_at(vec2(1.0, 1.0), 2.0);
        assert_eq!(zoom.uv(), Rect::from_min_max(pos2(0.5, 0.5), pos2(1.0, 1.0)));
        zoom.zoom_at(vec2(0.0, 0.0), 100.0);
        assert_eq!(zoom.factor, MAX_ZOOM);
        assert!(zoom.uv().min.x >= 0.0 && zoom.uv().max.y <= 1.0);
        zoom.zoom_at(vec2(0.5, 0.5), 0.001);
        assert_eq!(zoom.uv(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    }
}
