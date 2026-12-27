//! Colours, fonts and global egui style.
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_gray(18);
pub const SIDEBAR: Color32 = Color32::from_gray(22);
pub const CARD: Color32 = Color32::from_gray(27);
pub const RAISED: Color32 = Color32::from_gray(39);
pub const RAISED_HOVER: Color32 = Color32::from_gray(50);
pub const BORDER: Color32 = Color32::from_gray(43);
pub const GRID_LINE: Color32 = Color32::from_gray(38);
pub const BORDER_STRONG: Color32 = Color32::from_gray(66);
pub const TEXT: Color32 = Color32::from_gray(250);
pub const MUTED: Color32 = Color32::from_gray(163);
pub const FAINT: Color32 = Color32::from_gray(128);

pub const GREEN: Color32 = Color32::from_rgb(34, 197, 94);
pub const WARN: Color32 = Color32::from_rgb(245, 178, 36);
pub const RED: Color32 = Color32::from_rgb(240, 96, 96);

/// Fixed identity colour per account. Checked for colour-blind separation on CARD.
pub const PLAYERS: [Color32; 2] = [
    Color32::from_rgb(0xc9, 0x85, 0x00),
    Color32::from_rgb(0x39, 0x87, 0xe5),
];

pub fn player(i: usize) -> Color32 {
    PLAYERS[i.min(PLAYERS.len() - 1)]
}

pub fn reg(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn icon_fill(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("fill".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Windows' own fonts are read from disk, so none are shipped with the app.
    // If one is missing, egui's built-in font takes over.
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let mut load = |key: &str, file: &str| {
        std::fs::read(format!("{dir}{file}")).is_ok_and(|bytes| {
            fonts.font_data.insert(key.into(), Arc::new(FontData::from_owned(bytes)));
            true
        })
    };
    let found = [
        ("ui-reg", load("ui-reg", "segoeui.ttf")),
        ("ui-semi", load("ui-semi", "seguisb.ttf")),
        ("ui-bold", load("ui-bold", "segoeuib.ttf")),
        ("ui-mono", load("ui-mono", "consola.ttf")),
    ];
    use egui_phosphor::Variant;
    fonts.font_data.insert("ph".into(), Arc::new(Variant::Regular.font_data()));
    fonts.font_data.insert("ph-fill".into(), Arc::new(Variant::Fill.font_data()));

    let base = fonts.families[&FontFamily::Proportional].clone();
    let base_mono = fonts.families[&FontFamily::Monospace].clone();
    let chain = |key: &str, icons: &str, base: &[String]| -> Vec<String> {
        let mut v = Vec::new();
        if found.iter().any(|(k, ok)| *k == key && *ok) {
            v.push(key.to_owned());
        }
        v.push(icons.to_owned());
        v.extend(base.iter().cloned());
        v
    };
    let families = [
        (FontFamily::Proportional, chain("ui-reg", "ph", &base)),
        (FontFamily::Name("semi".into()), chain("ui-semi", "ph", &base)),
        (FontFamily::Name("bold".into()), chain("ui-bold", "ph", &base)),
        (FontFamily::Name("fill".into()), chain("", "ph-fill", &base)),
        (FontFamily::Monospace, chain("ui-mono", "ph", &base_mono)),
    ];
    fonts.families.extend(families);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0_f32, BORDER);
        v.extreme_bg_color = BG;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
        v.widgets.inactive.corner_radius = 8.into();
        v.widgets.hovered.corner_radius = 8.into();
        v.widgets.active.corner_radius = 8.into();
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = Color32::from_gray(80);
        v.selection.stroke = Stroke::new(1.0_f32, TEXT);
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        s.interaction.selectable_labels = false;
    });
}
