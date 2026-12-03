//! Pictures of the ESC menu's pages for review, without the game: drawn by the painter on
//! the card and read back (`DARNER_OVERLAY_SHOTS=<folder>`: written there as PNG; unset,
//! only drawn). Diagnostics builds (the PNG writer is the frame saver's). From ReVIctory's
//! `overlay/shots.rs`.

use egui::{Pos2, Rect, vec2};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::paint::Painter;
use crate::host::{Host, transition};

/// One egui pass: a context and what it builds.
type Pass<'a> = (&'a egui::Context, &'a mut dyn FnMut(&egui::Context));

/// Draws the passes, in turn, on a `width` x `height` target and reads it
/// back as RGB.
pub(super) fn render(host: &Host, (width, height): (u32, u32), passes: &mut [Pass<'_>]) -> Vec<u8> {
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let target = {
        let mut resource = None;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        // SAFETY: a plain creation.
        unsafe {
            host.device
                .CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    None,
                    &mut resource,
                )
                .unwrap();
        }
        resource.unwrap()
    };
    let list = host.new_list().unwrap();
    let pitch = (width * 4).next_multiple_of(256);
    let read = host.read_back_buffer(u64::from(pitch) * u64::from(height)).unwrap();
    let mut painters = Vec::new();
    // SAFETY: an open list, live resources.
    unsafe { list.list.ClearRenderTargetView(host.rtv(Some(&target), None), &[0.0, 0.0, 0.0, 1.0], None) };
    for (ctx, build) in passes.iter_mut() {
        let mut painter = Painter::new(&host.device).unwrap();
        let ppp = super::pixels_per_point(height);
        let points = vec2(width as f32 / ppp, height as f32 / ppp);
        let mut set = Vec::new();
        let mut output = None;
        // The first passes of egui measure; animations have no time.
        for i in 0..3 {
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, points)),
                time: Some(f64::from(i) * 0.5),
                ..Default::default()
            };
            raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
            let mut out = ctx.run(raw, |ctx| build(ctx));
            set.append(&mut out.textures_delta.set);
            output = Some(out);
        }
        let output = output.unwrap();
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        painter.set_textures(host, &list, &egui::TexturesDelta { set, free: Vec::new() });
        painter.paint(host, 0, &list, &target, format, (width, height), ppp, &primitives).unwrap();
        painters.push(painter);
    }
    // SAFETY: as above.
    unsafe {
        list.list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&read),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: pitch },
                },
            },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&target),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        list.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
    }
    list.close();
    host.execute(&[&list]);
    drop(painters);
    let mut mapped = std::ptr::null_mut();
    // SAFETY: a read-back buffer the card has finished writing.
    unsafe {
        host.device.GetDeviceRemovedReason().unwrap();
        read.Map(0, None, Some(&mut mapped)).unwrap();
        let rows = std::slice::from_raw_parts(mapped.cast::<u8>(), (pitch * height) as usize);
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height as usize {
            for p in rows[y * pitch as usize..][..width as usize * 4].chunks_exact(4) {
                rgb.extend_from_slice(&p[..3]);
            }
        }
        read.Unmap(0, None);
        rgb
    }
}

/// The root page and each tab of the Settings page as this machine's files give them, at
/// the user's 1440p.
#[test]
fn the_pages_are_drawn_and_written() {
    let Some(host) = crate::host::host() else {
        eprintln!("skipping the ESC menu's pictures: no D3D12 device");
        return;
    };
    let folder = std::env::var_os("DARNER_OVERLAY_SHOTS").map(std::path::PathBuf::from);
    let size = (2560u32, 1440u32);
    let tabs = super::ui::esc_settings::tab_count();
    for page in 0..=tabs {
        let ctx = egui::Context::default();
        let mut state = super::ui::MenuState;
        let mut draw = |ctx: &egui::Context| {
            if page == 0 {
                super::ui::esc_menu::root_for_picture(ctx);
            } else {
                super::ui::esc_settings::tab_for_picture(ctx, &mut state, page - 1);
            }
        };
        let rgb = render(host, size, &mut [(&ctx, &mut draw)]);
        assert!(rgb.iter().any(|&b| b > 200), "page {page} is drawn");
        if let Some(folder) = &folder {
            std::fs::create_dir_all(folder).unwrap();
            let path = folder.join(format!("esc-page-{page}.png"));
            std::fs::write(&path, crate::capture::png(size.0, size.1, &rgb)).unwrap();
            eprintln!("written {}", path.display());
        }
    }
}
