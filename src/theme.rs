//! Gaya neobrutalisme Peeping: font tebal, warna mencolok, bingkai hitam, bayangan keras.
use eframe::egui::{self, vec2, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle};
use std::sync::Arc;

pub const INK: Color32 = Color32::from_rgb(14, 14, 16);
pub const PAPER: Color32 = Color32::from_rgb(242, 238, 227);
pub const WHITE: Color32 = Color32::from_rgb(255, 253, 247);
pub const LIME: Color32 = Color32::from_rgb(198, 255, 52);
pub const VIOLET: Color32 = Color32::from_rgb(124, 92, 255);
pub const CORAL: Color32 = Color32::from_rgb(255, 92, 57);
pub const SKY: Color32 = Color32::from_rgb(120, 220, 255);

const DISPLAY: &str = "display";

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

/// Pakai font bawaan Windows (dibaca saat jalan, tidak ikut didistribusikan).
/// Di OS lain atau bila berkasnya tidak ada, kembali ke font bawaan egui.
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("Fonts");
    let mut load = |name: &str, file: &str| {
        let data = std::fs::read(dir.join(file)).ok()?;
        fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(data)));
        Some(name.to_string())
    };
    let body = load("body", "bahnschrift.ttf");
    let heavy = load(DISPLAY, "seguibl.ttf");
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    if let Some(body) = body {
        proportional.insert(0, body);
    }
    let mut chain = proportional.clone();
    if let Some(heavy) = heavy {
        chain.insert(0, heavy);
    }
    fonts.families.insert(FontFamily::Name(DISPLAY.into()), chain);
    fonts
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, display(20.0)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (TextStyle::Button, FontId::proportional(15.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        let v = &mut style.visuals;
        v.override_text_color = Some(INK);
        v.panel_fill = PAPER;
        v.window_fill = WHITE;
        v.extreme_bg_color = WHITE;
        v.window_stroke = Stroke::new(3.0, INK);
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        let shadow = Shadow { offset: [6, 6], blur: 0, spread: 0, color: INK };
        v.window_shadow = shadow;
        v.popup_shadow = shadow;
        v.selection.bg_fill = LIME;
        v.selection.stroke = Stroke::new(2.0, INK);
        let w = &mut v.widgets;
        for (state, fill) in [
            (&mut w.noninteractive, PAPER),
            (&mut w.inactive, WHITE),
            (&mut w.hovered, LIME),
            (&mut w.active, LIME),
            (&mut w.open, SKY),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(2.0, INK);
            state.fg_stroke = Stroke::new(2.0, INK);
            state.corner_radius = CornerRadius::ZERO;
            state.expansion = 0.0;
        }
        style.spacing.button_padding = vec2(10.0, 6.0);
        style.spacing.item_spacing = vec2(8.0, 8.0);
        // Pegangan scroll memakai warna tinta; warna bawaan (putih) tidak terlihat.
        let mut scroll = egui::style::ScrollStyle::solid();
        (scroll.foreground_color, scroll.bar_width) = (true, 10.0);
        style.spacing.scroll = scroll;
    });
}

fn text_on(fill: Color32) -> Color32 {
    if fill == VIOLET || fill == INK { WHITE } else { INK }
}

/// Tombol buatan sendiri: bayangan keras, dan "amblas" saat ditekan.
pub fn button(ui: &mut egui::Ui, text: &str, fill: Color32) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), display(13.0), text_on(fill));
    let size = vec2((galley.size().x + 20.0).max(30.0), 26.0);
    let (outer, response) = ui.allocate_exact_size(size + vec2(4.0, 4.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let shift = if response.is_pointer_button_down_on() {
        vec2(4.0, 4.0)
    } else if response.hovered() {
        vec2(-1.0, -1.0)
    } else {
        vec2(0.0, 0.0)
    };
    let face = egui::Rect::from_min_size(outer.min + shift, size);
    let painter = ui.painter();
    painter.rect_filled(egui::Rect::from_min_size(outer.min + vec2(4.0, 4.0), size), 0.0, INK);
    painter.rect(face, 0.0, fill, Stroke::new(2.0, INK), egui::StrokeKind::Inside);
    painter.galley(face.center() - galley.size() / 2.0, galley, text_on(fill));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Kartu putih berbingkai dengan bayangan.
pub fn card(fill: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(2.0, INK))
        .shadow(Shadow { offset: [4, 4], blur: 0, spread: 0, color: INK })
        .inner_margin(Margin::same(10))
        .outer_margin(Margin { left: 0, right: 6, top: 0, bottom: 6 })
}

pub fn bar(fill: Color32) -> egui::Frame {
    egui::Frame::new().fill(fill).stroke(Stroke::new(2.0, INK)).inner_margin(Margin::same(10))
}

/// Bar judul tipis.
pub fn title_bar() -> egui::Frame {
    egui::Frame::new().fill(INK).inner_margin(Margin { left: 8, right: 4, top: 2, bottom: 2 })
}

/// Judul bagian bergaya stiker.
pub fn title(ui: &mut egui::Ui, text: &str) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), display(13.0), WHITE);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(16.0, 8.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, INK);
    ui.painter().galley(rect.min + vec2(8.0, 4.0), galley, WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_button_receives_clicks() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let mut rect = egui::Rect::NOTHING;
        let mut frame = |events: Vec<egui::Event>| {
            let mut clicked = false;
            let input = egui::RawInput { events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let response = button(ui, "PLAYBACK", WHITE);
                rect = response.rect;
                clicked |= response.clicked();
            });
            output.textures_delta.clear();
            (clicked, rect.center())
        };
        let (_, pos) = frame(vec![]);
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![press(true)]);
        assert!(frame(vec![press(false)]).0);
    }
}
