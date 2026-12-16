use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, RichText,
    Stroke, TextStyle,
};
use std::sync::Arc;

pub const PANEL_BG: Color32 = Color32::from_rgb(15, 19, 26);
pub const PANEL_ALT: Color32 = Color32::from_rgb(18, 23, 31);
pub const RAISED_BG: Color32 = Color32::from_rgb(23, 29, 39);
pub const CONTROL_BG: Color32 = Color32::from_rgb(28, 35, 46);
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(36, 45, 59);
pub const CONTROL_ACTIVE: Color32 = Color32::from_rgb(44, 56, 73);
pub const CANVAS_BG: Color32 = Color32::from_rgb(7, 10, 14);
pub const BORDER: Color32 = Color32::from_rgb(43, 52, 66);
pub const BORDER_SOFT: Color32 = Color32::from_rgb(30, 37, 48);
pub const TEXT: Color32 = Color32::from_rgb(232, 237, 244);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(151, 162, 177);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(100, 111, 126);
pub const ACCENT: Color32 = Color32::from_rgb(104, 166, 255);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(31, 56, 86);
pub const CYAN: Color32 = Color32::from_rgb(89, 211, 229);
pub const COPPER: Color32 = Color32::from_rgb(238, 137, 91);
pub const DANGER: Color32 = Color32::from_rgb(235, 104, 104);

pub fn configure_style(ctx: &egui::Context) {
    install_allo_fonts(ctx);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL_BG;
    visuals.window_fill = RAISED_BG;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = CornerRadius::same(7);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.faint_bg_color = PANEL_ALT;
    visuals.extreme_bg_color = Color32::from_rgb(11, 15, 20);
    visuals.text_edit_bg_color = Some(Color32::from_rgb(12, 16, 22));
    visuals.override_text_color = Some(TEXT);
    visuals.weak_text_color = Some(TEXT_MUTED);
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.warn_fg_color = COPPER;
    visuals.error_fg_color = DANGER;
    visuals.clip_rect_margin = 3.0;
    visuals.button_frame = true;
    visuals.collapsing_header_frame = false;
    visuals.indent_has_left_vline = false;
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.45 };

    visuals.widgets.noninteractive = widget_visual(
        PANEL_BG,
        PANEL_BG,
        Stroke::new(1.0_f32, BORDER_SOFT),
        Stroke::new(1.0_f32, TEXT),
        4,
        0.0,
    );
    visuals.widgets.inactive = widget_visual(
        CONTROL_BG,
        CONTROL_BG,
        Stroke::new(1.0_f32, BORDER),
        Stroke::new(1.0_f32, TEXT_MUTED),
        4,
        0.0,
    );
    visuals.widgets.hovered = widget_visual(
        CONTROL_HOVER,
        CONTROL_HOVER,
        Stroke::new(1.0_f32, Color32::from_rgb(75, 91, 113)),
        Stroke::new(1.0_f32, TEXT),
        4,
        0.0,
    );
    visuals.widgets.active = widget_visual(
        CONTROL_ACTIVE,
        CONTROL_ACTIVE,
        Stroke::new(1.0_f32, ACCENT),
        Stroke::new(1.0_f32, TEXT),
        4,
        0.0,
    );
    visuals.widgets.open = widget_visual(
        CONTROL_HOVER,
        RAISED_BG,
        Stroke::new(1.0_f32, ACCENT_SOFT),
        Stroke::new(1.0_f32, TEXT),
        4,
        0.0,
    );
    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(12.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(12.0, FontFamily::Monospace),
        );
        style
            .text_styles
            .insert(TextStyle::Heading, medium_font(17.0));
        style.spacing.item_spacing = egui::vec2(7.0, 7.0);
        style.spacing.button_padding = egui::vec2(9.0, 4.0);
        style.spacing.interact_size = egui::vec2(20.0, 23.0);
        style.spacing.slider_width = 150.0;
        style.spacing.slider_rail_height = 4.0;
        style.spacing.combo_width = 170.0;
        style.spacing.text_edit_width = 170.0;
        style.spacing.icon_width = 15.0;
        style.spacing.icon_width_inner = 7.0;
        style.spacing.icon_spacing = 6.0;
        style.spacing.indent = 14.0;
        style.spacing.menu_margin = Margin::same(7);
        style.spacing.window_margin = Margin::same(10);
    });
}

fn install_allo_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Allo".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/Allo-Regular.otf"
        ))),
    );
    fonts.font_data.insert(
        "AlloMedium".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/Allo-Medium.otf"
        ))),
    );
    fonts.font_data.insert(
        "AlloSemiBold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/Allo-SemiBold.otf"
        ))),
    );

    if let Some(proportional) = fonts.families.get_mut(&FontFamily::Proportional) {
        proportional.insert(0, "Allo".to_owned());
    }
    fonts.families.insert(
        FontFamily::Name("AlloMedium".into()),
        vec!["AlloMedium".to_owned(), "Allo".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Name("AlloSemiBold".into()),
        vec!["AlloSemiBold".to_owned(), "Allo".to_owned()],
    );
    if let Some(monospace) = fonts.families.get_mut(&FontFamily::Monospace) {
        monospace.push("Allo".to_owned());
    }
    ctx.set_fonts(fonts);
}

fn widget_visual(
    weak_bg: Color32,
    bg: Color32,
    stroke: Stroke,
    fg: Stroke,
    radius: u8,
    expansion: f32,
) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        weak_bg_fill: weak_bg,
        bg_fill: bg,
        bg_stroke: stroke,
        fg_stroke: fg,
        corner_radius: CornerRadius::same(radius),
        expansion,
    }
}

pub fn medium_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("AlloMedium".into()))
}

pub fn medium_text(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text.into())
        .family(FontFamily::Name("AlloMedium".into()))
        .size(size)
        .color(color)
}

pub fn semibold_text(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text.into())
        .family(FontFamily::Name("AlloSemiBold".into()))
        .size(size)
        .color(color)
}

pub fn muted_text(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(11.0).color(TEXT_MUTED)
}

pub fn faint_text(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(10.5).color(TEXT_FAINT)
}

pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(3.0);
    ui.label(semibold_text(text.to_uppercase(), 10.0, TEXT_FAINT));
    ui.add_space(1.0);
}

pub fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL_BG)
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .inner_margin(Margin::symmetric(12, 10))
}

pub fn top_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgb(12, 16, 22))
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .inner_margin(Margin::symmetric(12, 2))
}

pub fn bottom_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgb(12, 16, 22))
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .inner_margin(Margin::symmetric(10, 4))
}

pub fn card_frame(fill: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(9, 8))
}

pub fn type_color(kind: &str) -> Color32 {
    match kind {
        "Guide" => Color32::from_rgb(128, 146, 165),
        "Movement" => ACCENT,
        "Fill" => COPPER,
        _ => TEXT_MUTED,
    }
}
