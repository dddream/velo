use crate::config::ThemeMode;
use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_base: Color32,
    pub bg_sidebar: Color32,
    pub bg_toolbar: Color32,
    pub bg_elevated: Color32,
    pub bg_input: Color32,
    pub row_alt: Color32,
    pub row_hover: Color32,
    pub row_selected: Color32,
    pub row_selected_unfocused: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub size_bar: Color32,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::VeloDark => Self {
                bg_base: Color32::from_rgb(16, 18, 23),
                bg_sidebar: Color32::from_rgb(21, 24, 31),
                bg_toolbar: Color32::from_rgb(23, 26, 34),
                bg_elevated: Color32::from_rgb(31, 35, 46),
                bg_input: Color32::from_rgb(13, 15, 20),
                row_alt: Color32::from_rgb(19, 22, 28),
                row_hover: Color32::from_rgb(33, 38, 49),
                row_selected: Color32::from_rgb(37, 70, 118),
                row_selected_unfocused: Color32::from_rgb(34, 41, 54),
                accent: Color32::from_rgb(96, 168, 255),
                accent_soft: Color32::from_rgba_unmultiplied(96, 168, 255, 34),
                text_primary: Color32::from_rgb(235, 239, 246),
                text_secondary: Color32::from_rgb(166, 176, 194),
                text_muted: Color32::from_rgb(110, 120, 138),
                border: Color32::from_rgb(44, 50, 64),
                border_subtle: Color32::from_rgb(32, 36, 47),
                danger: Color32::from_rgb(244, 106, 106),
                success: Color32::from_rgb(84, 204, 134),
                warning: Color32::from_rgb(242, 186, 82),
                size_bar: Color32::from_rgba_unmultiplied(96, 168, 255, 44),
            },
            ThemeMode::CatppuccinMocha => Self {
                bg_base: Color32::from_rgb(30, 30, 46),       // Base
                bg_sidebar: Color32::from_rgb(24, 24, 37),    // Mantle
                bg_toolbar: Color32::from_rgb(24, 24, 37),    // Mantle
                bg_elevated: Color32::from_rgb(49, 50, 68),   // Surface0
                bg_input: Color32::from_rgb(17, 17, 27),      // Crust
                row_alt: Color32::from_rgb(33, 33, 50),
                row_hover: Color32::from_rgb(49, 50, 68),     // Surface0
                row_selected: Color32::from_rgb(69, 71, 90),  // Surface1
                row_selected_unfocused: Color32::from_rgb(49, 50, 68),
                accent: Color32::from_rgb(180, 190, 254),     // Lavender
                accent_soft: Color32::from_rgba_unmultiplied(180, 190, 254, 36),
                text_primary: Color32::from_rgb(205, 214, 244), // Text
                text_secondary: Color32::from_rgb(166, 173, 200), // Subtext0
                text_muted: Color32::from_rgb(108, 112, 134), // Overlay0
                border: Color32::from_rgb(69, 71, 90),
                border_subtle: Color32::from_rgb(49, 50, 68),
                danger: Color32::from_rgb(243, 139, 168),     // Red
                success: Color32::from_rgb(166, 227, 161),    // Green
                warning: Color32::from_rgb(249, 226, 175),    // Yellow
                size_bar: Color32::from_rgba_unmultiplied(203, 166, 247, 46), // Mauve tint
            },
            ThemeMode::TokyoNight => Self {
                bg_base: Color32::from_rgb(26, 27, 38),
                bg_sidebar: Color32::from_rgb(22, 22, 30),
                bg_toolbar: Color32::from_rgb(22, 22, 30),
                bg_elevated: Color32::from_rgb(36, 40, 59),
                bg_input: Color32::from_rgb(19, 20, 28),
                row_alt: Color32::from_rgb(29, 31, 44),
                row_hover: Color32::from_rgb(41, 46, 66),
                row_selected: Color32::from_rgb(46, 60, 100),
                row_selected_unfocused: Color32::from_rgb(36, 42, 64),
                accent: Color32::from_rgb(122, 162, 247),
                accent_soft: Color32::from_rgba_unmultiplied(122, 162, 247, 36),
                text_primary: Color32::from_rgb(192, 202, 245),
                text_secondary: Color32::from_rgb(154, 165, 206),
                text_muted: Color32::from_rgb(86, 95, 137),
                border: Color32::from_rgb(59, 66, 97),
                border_subtle: Color32::from_rgb(41, 46, 66),
                danger: Color32::from_rgb(247, 118, 142),
                success: Color32::from_rgb(158, 206, 106),
                warning: Color32::from_rgb(224, 175, 104),
                size_bar: Color32::from_rgba_unmultiplied(125, 207, 255, 44),
            },
            ThemeMode::Nord => Self {
                bg_base: Color32::from_rgb(46, 52, 64),       // Nord0
                bg_sidebar: Color32::from_rgb(40, 46, 57),
                bg_toolbar: Color32::from_rgb(42, 48, 60),
                bg_elevated: Color32::from_rgb(59, 66, 82),   // Nord1
                bg_input: Color32::from_rgb(36, 41, 51),
                row_alt: Color32::from_rgb(50, 56, 69),
                row_hover: Color32::from_rgb(67, 76, 94),     // Nord2
                row_selected: Color32::from_rgb(76, 86, 106), // Nord3
                row_selected_unfocused: Color32::from_rgb(59, 66, 82),
                accent: Color32::from_rgb(136, 192, 208),     // Nord8 Frost
                accent_soft: Color32::from_rgba_unmultiplied(136, 192, 208, 36),
                text_primary: Color32::from_rgb(236, 239, 244),
                text_secondary: Color32::from_rgb(216, 222, 233),
                text_muted: Color32::from_rgb(130, 142, 162),
                border: Color32::from_rgb(76, 86, 106),
                border_subtle: Color32::from_rgb(59, 66, 82),
                danger: Color32::from_rgb(191, 97, 106),
                success: Color32::from_rgb(163, 190, 140),
                warning: Color32::from_rgb(235, 203, 139),
                size_bar: Color32::from_rgba_unmultiplied(136, 192, 208, 48),
            },
            ThemeMode::OneDark => Self {
                bg_base: Color32::from_rgb(40, 44, 52),
                bg_sidebar: Color32::from_rgb(33, 37, 43),
                bg_toolbar: Color32::from_rgb(33, 37, 43),
                bg_elevated: Color32::from_rgb(48, 53, 63),
                bg_input: Color32::from_rgb(27, 30, 36),
                row_alt: Color32::from_rgb(43, 47, 56),
                row_hover: Color32::from_rgb(53, 59, 70),
                row_selected: Color32::from_rgb(62, 68, 81),
                row_selected_unfocused: Color32::from_rgb(50, 55, 66),
                accent: Color32::from_rgb(97, 175, 239),
                accent_soft: Color32::from_rgba_unmultiplied(97, 175, 239, 34),
                text_primary: Color32::from_rgb(220, 224, 232),
                text_secondary: Color32::from_rgb(171, 178, 191),
                text_muted: Color32::from_rgb(108, 116, 130),
                border: Color32::from_rgb(62, 68, 81),
                border_subtle: Color32::from_rgb(48, 53, 63),
                danger: Color32::from_rgb(224, 108, 117),
                success: Color32::from_rgb(152, 195, 121),
                warning: Color32::from_rgb(229, 192, 123),
                size_bar: Color32::from_rgba_unmultiplied(97, 175, 239, 44),
            },
            ThemeMode::CleanLight => Self {
                bg_base: Color32::from_rgb(255, 255, 255),
                bg_sidebar: Color32::from_rgb(245, 247, 251),
                bg_toolbar: Color32::from_rgb(248, 249, 252),
                bg_elevated: Color32::from_rgb(255, 255, 255),
                bg_input: Color32::from_rgb(242, 244, 248),
                row_alt: Color32::from_rgb(250, 251, 253),
                row_hover: Color32::from_rgb(236, 242, 251),
                row_selected: Color32::from_rgb(212, 231, 255),
                row_selected_unfocused: Color32::from_rgb(228, 233, 242),
                accent: Color32::from_rgb(28, 106, 224),
                accent_soft: Color32::from_rgba_unmultiplied(28, 106, 224, 26),
                text_primary: Color32::from_rgb(24, 29, 38),
                text_secondary: Color32::from_rgb(76, 86, 104),
                text_muted: Color32::from_rgb(132, 142, 160),
                border: Color32::from_rgb(216, 222, 233),
                border_subtle: Color32::from_rgb(232, 236, 244),
                danger: Color32::from_rgb(214, 52, 52),
                success: Color32::from_rgb(26, 146, 82),
                warning: Color32::from_rgb(196, 126, 14),
                size_bar: Color32::from_rgba_unmultiplied(28, 106, 224, 34),
            },
        }
    }

    /// 3 preview dots used on theme cards in Settings.
    pub fn swatch(self) -> [Color32; 3] {
        [self.bg_base, self.accent, self.success]
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    let pal = Palette::for_mode(mode);
    let mut visuals = if mode.is_dark() {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = pal.bg_base;
    visuals.window_fill = pal.bg_elevated;
    visuals.extreme_bg_color = pal.bg_input;
    visuals.faint_bg_color = pal.row_alt;
    visuals.override_text_color = Some(pal.text_primary);
    visuals.selection.bg_fill = pal.row_selected;
    visuals.selection.stroke = Stroke::new(1.0_f32, pal.accent);
    visuals.window_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = pal.bg_toolbar;
    visuals.widgets.noninteractive.weak_bg_fill = pal.bg_toolbar;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);

    visuals.widgets.inactive.bg_fill = pal.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = pal.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = pal.row_hover;
    visuals.widgets.hovered.weak_bg_fill = pal.row_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = pal.accent_soft;
    visuals.widgets.active.weak_bg_fill = pal.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.widgets.open.bg_fill = pal.bg_elevated;
    visuals.widgets.open.weak_bg_fill = pal.row_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, pal.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);

    let egui_theme = if mode.is_dark() {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui_theme);
    ctx.set_visuals_of(egui_theme, visuals.clone());
    ctx.set_visuals(visuals);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if mode.is_dark() {
        egui::SystemTheme::Dark
    } else {
        egui::SystemTheme::Light
    }));

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(9.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(14);
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.interaction.tooltip_delay = 0.30;
    ctx.set_style(style);
}
