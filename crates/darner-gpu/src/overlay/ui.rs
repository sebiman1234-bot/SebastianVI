//! The overlay's pages: the ESC menu's root ([`esc_menu`]) and its Settings page
//! ([`esc_settings`]), as in ReVIctory (whose F1 menu, HUD and console are not here).

use egui::epaint::Mesh;
use egui::{Color32, Rect};

pub(crate) mod esc_menu;
pub(crate) mod esc_settings;
pub(crate) mod pc_graphics;

/// What ReVIctory's pages keep between frames for its F1 menu: nothing here (kept so the
/// pages' signatures stay those of their source).
#[derive(Default)]
pub(crate) struct MenuState;

fn quad_gradient(painter: &egui::Painter, rect: Rect, tl: Color32, tr: Color32, br: Color32, bl: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), tl);
    mesh.colored_vertex(rect.right_top(), tr);
    mesh.colored_vertex(rect.right_bottom(), br);
    mesh.colored_vertex(rect.left_bottom(), bl);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// The menu; false once it closed itself.
pub(crate) fn menu(ctx: &egui::Context, state: &mut MenuState) -> bool {
    esc_menu::page(ctx, state)
}
