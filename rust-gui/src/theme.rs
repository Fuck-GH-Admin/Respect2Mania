use eframe::egui::{self, Color32, Stroke};

const SURFACE: Color32 = Color32::from_rgb(24, 21, 29);
pub const SURFACE_CONTAINER: Color32 = Color32::from_rgb(43, 37, 50);
pub const ON_SURFACE: Color32 = Color32::from_rgb(235, 228, 241);
pub const PRIMARY: Color32 = Color32::from_rgb(212, 187, 255);
const ON_PRIMARY: Color32 = Color32::from_rgb(56, 32, 91);
const PRIMARY_CONTAINER: Color32 = Color32::from_rgb(74, 55, 99);
pub const OUTLINE: Color32 = Color32::from_rgb(111, 98, 123);

pub fn apply(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SURFACE_CONTAINER;
    visuals.window_corner_radius = 16.into();
    visuals.menu_corner_radius = 10.into();
    visuals.window_stroke = Stroke::new(1.0_f32, OUTLINE);
    visuals.extreme_bg_color = Color32::from_rgb(17, 14, 22);
    visuals.hyperlink_color = PRIMARY;
    visuals.slider_trailing_fill = true;
    visuals.selection.bg_fill = PRIMARY_CONTAINER;
    visuals.selection.stroke = Stroke::new(1.0_f32, PRIMARY);
    visuals.widgets.noninteractive.fg_stroke.color = ON_SURFACE;
    for (widget, fill) in [
        (&mut visuals.widgets.inactive, SURFACE_CONTAINER),
        (&mut visuals.widgets.hovered, Color32::from_rgb(56, 47, 69)),
        (&mut visuals.widgets.active, PRIMARY_CONTAINER),
        (&mut visuals.widgets.open, SURFACE_CONTAINER),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.fg_stroke.color = ON_SURFACE;
        widget.bg_stroke.color = OUTLINE;
        widget.corner_radius = 8.into();
    }
    visuals.widgets.hovered.bg_stroke.color = PRIMARY;
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    ctx.set_theme(egui::Theme::Dark);
}

pub fn action(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).color(ON_PRIMARY).strong())
        .fill(PRIMARY)
        .corner_radius(16)
        .min_size(egui::vec2(0.0, 30.0))
        .stroke(Stroke::NONE)
}
