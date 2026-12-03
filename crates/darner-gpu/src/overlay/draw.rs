//! The presenter's side of the overlay: runs egui for the frame and records its meshes onto
//! the swap chain's buffer (as ReVIctory's `host/panel.rs` does for its menu).

use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::paint::Painter;
use super::{input, ui};
use crate::host::{Host, HostList, transition};

pub(crate) struct Overlay {
    ctx: Option<egui::Context>,
    painter: Option<Painter>,
    state: ui::MenuState,
    began: Instant,
    failed: bool,
}

impl Overlay {
    pub(crate) fn new() -> Overlay {
        Overlay { ctx: None, painter: None, state: ui::MenuState, began: Instant::now(), failed: false }
    }

    /// The window's messages since the last frame as egui's events, for a screen `points` large.
    fn events(points: egui::Vec2) -> (Vec<egui::Event>, egui::Modifiers) {
        use input::Raw;
        let mut modifiers = egui::Modifiers::default();
        let mut events = Vec::new();
        for (raw, mods) in input::take() {
            modifiers = egui::Modifiers { alt: mods.alt, ctrl: mods.ctrl, shift: mods.shift, mac_cmd: false, command: mods.ctrl };
            let at = |[x, y]: [f32; 2]| egui::pos2(x * points.x, y * points.y);
            events.push(match raw {
                Raw::Moved(p) => egui::Event::PointerMoved(at(p)),
                Raw::Button { at: p, button, pressed } => egui::Event::PointerButton {
                    pos: at(p),
                    button: match button {
                        0 => egui::PointerButton::Primary,
                        1 => egui::PointerButton::Secondary,
                        _ => egui::PointerButton::Middle,
                    },
                    pressed,
                    modifiers,
                },
                Raw::Wheel([x, y]) => egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(x, y), modifiers },
                Raw::Key { vk, pressed, repeat } => {
                    let Some(key) = input::key(vk) else { continue };
                    egui::Event::Key { key, physical_key: None, pressed, repeat, modifiers }
                }
                Raw::Text(text) => egui::Event::Text(text),
                Raw::Gone => egui::Event::PointerGone,
            });
        }
        (events, modifiers)
    }

    /// Records the menu onto `back` (a buffer of the swap chain of that size and format, in
    /// the copy-destination state, and left in it), in `list`, the presenter's list `slot`.
    pub(crate) fn draw(&mut self, host: &Host, slot: usize, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {
        if !super::menu_open() || self.failed {
            return;
        }
        // Not the title's: the frame recorder leaves it out.
        #[cfg(any(feature = "diagnostics", feature = "record"))]
        let _ours = crate::replay::record::unrecorded();
        if self.painter.is_none() {
            match Painter::new(&host.device) {
                Ok(painter) => self.painter = Some(painter),
                Err(e) => {
                    tracing::warn!(error = %e, "overlay: no painter; our menu is not shown");
                    self.failed = true;
                    // The game must not stay paused under a menu nobody sees.
                    super::set_menu(false);
                    return;
                }
            }
        }
        let pixels_per_point = super::pixels_per_point(height);
        let ctx = self.ctx.get_or_insert_with(egui::Context::default);
        let points = egui::vec2(width as f32 / pixels_per_point, height as f32 / pixels_per_point);
        let (events, modifiers) = Self::events(points);
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, points)),
            time: Some(self.began.elapsed().as_secs_f64()),
            modifiers,
            events,
            focused: true,
            max_texture_side: Some(8192),
            ..Default::default()
        };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(pixels_per_point);
        let state = &mut self.state;
        let output = ctx.run(raw, |ctx| {
            ui::menu(ctx, state);
        });
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        let Some(painter) = self.painter.as_mut() else { return };
        painter.set_textures(host, list, &output.textures_delta);
        painter.free_textures(list, &output.textures_delta);
        let l = &list.list;
        // SAFETY: an open list; the buffer is in the copy-destination state and goes back to it.
        unsafe { l.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]) };
        if let Err(e) = painter.paint(host, slot, list, back, format, (width, height), pixels_per_point, &primitives) {
            tracing::warn!(error = %e, "overlay: not drawn; our menu is off for this run");
            self.failed = true;
            super::set_menu(false);
        }
        // SAFETY: as above.
        unsafe { l.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]) };
    }
}
