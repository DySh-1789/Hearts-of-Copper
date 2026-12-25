use bevy_egui::egui::{self, Color32, CornerRadius, Stroke, epaint::Shadow};

/// Design tokens distilled from the Nano Banana "Hearts of Copper" 1936 war-room concepts.
pub mod palette {
    use super::Color32;

    // Core dark gunmetal surfaces.
    pub const PANEL_BG: Color32 = Color32::from_rgb(24, 29, 35);
    pub const PANEL_BG_DARK: Color32 = Color32::from_rgb(17, 21, 26);
    pub const HEADER_PLATE: Color32 = Color32::from_rgb(38, 33, 30);
    pub const CARD_BG: Color32 = Color32::from_rgb(29, 34, 41);

    // Oxidized bronze and brushed copper trims.
    pub const COPPER_BRIGHT: Color32 = Color32::from_rgb(217, 152, 98);
    pub const COPPER_MID: Color32 = Color32::from_rgb(184, 115, 67);
    pub const COPPER_DIM: Color32 = Color32::from_rgb(112, 72, 44);
    pub const COPPER_GLOW: Color32 = Color32::from_rgb(232, 178, 118);

    // Aged parchment typography & modal dispatch surface.
    pub const CREAM_TEXT: Color32 = Color32::from_rgb(239, 229, 210);
    pub const MUTED_TEXT: Color32 = Color32::from_rgb(164, 160, 150);
    pub const PARCHMENT_BG: Color32 = Color32::from_rgb(233, 222, 196);
    pub const PARCHMENT_EDGE: Color32 = Color32::from_rgb(186, 168, 134);
    pub const SEPIA_INK: Color32 = Color32::from_rgb(36, 29, 22);

    // Semantic war-room status hues (muted vintage saturation, zero neon).
    pub const ORG_GREEN: Color32 = Color32::from_rgb(84, 168, 122);
    pub const STR_AMBER: Color32 = Color32::from_rgb(212, 158, 76);
    pub const ALERT_CRIMSON: Color32 = Color32::from_rgb(198, 76, 66);
    pub const GOLD_SELECT: Color32 = Color32::from_rgb(242, 196, 98);
}

/// Applies the cohesive brushed-copper & gunmetal theme globally across all `egui` windows.
pub fn apply_copper_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    let mut visuals = egui::Visuals::dark();

    visuals.override_text_color = Some(palette::CREAM_TEXT);
    visuals.panel_fill = palette::PANEL_BG;
    visuals.window_fill = Color32::from_rgba_unmultiplied(24, 29, 35, 242);
    visuals.extreme_bg_color = palette::PANEL_BG_DARK;
    visuals.faint_bg_color = palette::CARD_BG;
    visuals.code_bg_color = palette::PANEL_BG_DARK;

    visuals.window_stroke = Stroke::new(1.5, palette::COPPER_MID);
    visuals.window_corner_radius = CornerRadius::same(4);
    visuals.window_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(155),
    };
    visuals.popup_shadow = visuals.window_shadow;
    visuals.menu_corner_radius = CornerRadius::same(3);

    // Selection & hyperlinks.
    visuals.selection.bg_fill = Color32::from_rgb(92, 60, 36);
    visuals.selection.stroke = Stroke::new(1.0, palette::COPPER_BRIGHT);
    visuals.hyperlink_color = palette::COPPER_BRIGHT;
    visuals.warn_fg_color = palette::STR_AMBER;
    visuals.error_fg_color = palette::ALERT_CRIMSON;

    // Non-interactive borders (separators, group frames).
    visuals.widgets.noninteractive.bg_fill = palette::CARD_BG;
    visuals.widgets.noninteractive.weak_bg_fill = palette::PANEL_BG_DARK;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette::COPPER_DIM);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette::CREAM_TEXT);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(3);

    // Inactive buttons, toggles, combo boxes.
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(35, 40, 48);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(32, 37, 44);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, palette::COPPER_DIM);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, palette::CREAM_TEXT);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(3);

    // Hover state lights up brushed copper rim.
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(56, 46, 38);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(56, 46, 38);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2, palette::COPPER_BRIGHT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, palette::CREAM_TEXT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(3);

    // Active/pressed state uses rich bronze core.
    visuals.widgets.active.bg_fill = Color32::from_rgb(108, 68, 40);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(108, 68, 40);
    visuals.widgets.active.bg_stroke = Stroke::new(1.4, palette::COPPER_GLOW);
    visuals.widgets.active.fg_stroke = Stroke::new(1.4, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(3);

    visuals.widgets.open.bg_fill = Color32::from_rgb(66, 50, 38);
    visuals.widgets.open.bg_stroke = Stroke::new(1.2, palette::COPPER_BRIGHT);
    visuals.widgets.open.fg_stroke = Stroke::new(1.2, palette::CREAM_TEXT);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(7.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(10);
    style.spacing.button_padding = egui::vec2(7.0, 3.5);
    style.spacing.slider_width = 140.0;
    ctx.set_style_of(egui::Theme::Dark, style);
}

/// Frame helper for sleek gunmetal panels trimmed with brushed copper.
pub fn copper_panel_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(23, 28, 34, 245))
        .stroke(Stroke::new(1.4, palette::COPPER_MID))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(10, 8))
}

/// Top bar frame with subtle bottom copper divider strip.
pub fn top_bar_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(20, 24, 30, 248))
        .stroke(Stroke::new(1.2, palette::COPPER_DIM))
        .inner_margin(egui::Margin::symmetric(10, 5))
}

/// Aged-parchment frame for the centered 1936 telegraph-dispatch event popup.
pub fn telegraph_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(palette::PARCHMENT_BG)
        .stroke(Stroke::new(1.5, palette::PARCHMENT_EDGE))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(egui::Margin::same(14))
}

/// Draws a vintage brass-and-copper circular World Tension dial gauge.
pub fn draw_tension_gauge(ui: &mut egui::Ui, tension: u8, label: &str) {
    let size = egui::vec2(38.0, 38.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    let r = 16.5;

    // Outer brass bezel & dark dial face.
    painter.circle_filled(center, r + 1.5, palette::PANEL_BG_DARK);
    painter.circle_stroke(center, r + 1.2, Stroke::new(1.6, palette::COPPER_BRIGHT));
    painter.circle_stroke(center, r - 2.0, Stroke::new(1.0, palette::COPPER_DIM));

    // Arc sweep representing 0..=100% tension (-225deg to +45deg).
    let frac = (f32::from(tension) / 100.0).clamp(0.0, 1.0);
    let arc_color = if tension >= 60 {
        palette::ALERT_CRIMSON
    } else if tension >= 25 {
        palette::STR_AMBER
    } else {
        palette::ORG_GREEN
    };
    let start_ang = -std::f32::consts::PI * 1.25;
    let total_sweep = std::f32::consts::PI * 1.5;
    let segs = 20;
    let filled_segs = (frac * segs as f32).round() as i32;
    for i in 0..segs {
        let a0 = start_ang + total_sweep * (i as f32 / segs as f32);
        let a1 = start_ang + total_sweep * ((i + 1) as f32 / segs as f32);
        let p0 = center + egui::vec2(a0.cos(), a0.sin()) * (r - 3.6);
        let p1 = center + egui::vec2(a1.cos(), a1.sin()) * (r - 3.6);
        let c = if i < filled_segs {
            arc_color
        } else {
            Color32::from_rgb(44, 46, 52)
        };
        painter.line_segment([p0, p1], Stroke::new(2.6, c));
    }

    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        format!("{tension}%"),
        egui::FontId::monospace(8.5),
        palette::CREAM_TEXT,
    );
    resp.on_hover_text(format!("{label}: {tension}%"));
}

/// Draws crisp geometric NATO tactical unit symbols inside a counter box (zero tofu glyphs).
pub fn draw_nato_symbol(painter: &egui::Painter, rect: egui::Rect, code: &str, fg: Color32) {
    let stroke = Stroke::new(1.15, fg);
    let inner = rect.shrink2(egui::vec2(2.0, 1.5));
    match code {
        "INF" => {
            // Infantry crossed bandoliers (X).
            painter.line_segment([inner.left_top(), inner.right_bottom()], stroke);
            painter.line_segment([inner.right_top(), inner.left_bottom()], stroke);
        }
        "MOT" => {
            // Motorized infantry: X plus two small wheels underneath.
            let upper = egui::Rect::from_min_max(
                inner.left_top(),
                egui::pos2(inner.right(), inner.bottom() - 2.5),
            );
            painter.line_segment([upper.left_top(), upper.right_bottom()], stroke);
            painter.line_segment([upper.right_top(), upper.left_bottom()], stroke);
            painter.circle_stroke(
                egui::pos2(inner.left() + 3.0, inner.bottom() - 1.0),
                1.4,
                stroke,
            );
            painter.circle_stroke(
                egui::pos2(inner.right() - 3.0, inner.bottom() - 1.0),
                1.4,
                stroke,
            );
        }
        "ARM" => {
            // Armor: classic NATO tank-track oval.
            painter.rect_stroke(
                inner.shrink2(egui::vec2(1.5, 1.8)),
                CornerRadius::same(5),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        "HVY" => {
            // Heavy Armor: double-bold tank-track oval with center bar.
            let ov = inner.shrink2(egui::vec2(1.0, 1.4));
            painter.rect_stroke(
                ov,
                CornerRadius::same(5),
                Stroke::new(1.5, fg),
                egui::StrokeKind::Middle,
            );
            painter.line_segment(
                [
                    egui::pos2(ov.center().x, ov.top()),
                    egui::pos2(ov.center().x, ov.bottom()),
                ],
                stroke,
            );
        }
        "MEC" => {
            // Mechanized infantry: X inside tank-track oval.
            let ov = inner.shrink2(egui::vec2(1.0, 1.5));
            painter.rect_stroke(ov, CornerRadius::same(5), stroke, egui::StrokeKind::Middle);
            painter.line_segment([inner.left_top(), inner.right_bottom()], stroke);
            painter.line_segment([inner.right_top(), inner.left_bottom()], stroke);
        }
        _ => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                code,
                egui::FontId::monospace(8.5),
                fg,
            );
        }
    }
}

/// Draws a sleek thin copper-trimmed progress bar without garish bright default fills.
pub fn copper_progress_bar(ui: &mut egui::Ui, frac: f32, fill: Color32, text: &str) {
    let clamped = frac.clamp(0.0, 1.0);
    let desired = egui::vec2(ui.available_width().max(80.0), 15.0);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, palette::PANEL_BG_DARK);
    if clamped > 0.0 {
        let bar =
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * clamped, rect.height()));
        painter.rect_filled(bar, 2.0, fill);
    }
    painter.rect_stroke(
        rect,
        2.0,
        Stroke::new(1.0, palette::COPPER_DIM),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(10.5),
        palette::CREAM_TEXT,
    );
}
