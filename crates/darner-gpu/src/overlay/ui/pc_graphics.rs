//! What the ESC menu's pages share with ReVIctory's PC GRAPHICS page: the game's own faces
//! (read from the user's machine), the heavy text and the chevron. (The page itself, with
//! ReVIctory's FSR and frame generation rows, is not on this engine.)

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{Align2, Color32, FontData, FontFamily, FontId, Pos2, Stroke, vec2};

/// The game's heavy condensed capitals in [`family`] (`size` in points):
/// spaced a little and drawn twice, a touch apart, to be bold enough.
pub(crate) fn heavy_galley(p: &egui::Painter, family: &FontFamily, text: &str, size: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    let font_id = FontId::new(size, family.clone());
    let format = egui::TextFormat { font_id, extra_letter_spacing: 0.05 * size, color, ..Default::default() };
    p.layout_job(egui::text::LayoutJob::single_section(text.to_owned(), format))
}

/// Draws [`heavy_galley`] text anchored at `pos`.
pub(crate) fn heavy(p: &egui::Painter, family: &FontFamily, pos: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
    let galley = heavy_galley(p, family, text, size, color);
    let at = align.anchor_size(pos, galley.size()).min;
    p.galley(at, galley.clone(), color);
    // The game's own heavy face is bold enough; the stand-in is drawn twice.
    if *family != FontFamily::Name(HEAVY.into()) {
        p.galley(at + vec2(0.035 * size, 0.0), galley, color);
    }
}

/// The game's heavy condensed face (its menus' titles and prompts).
pub(crate) const HEAVY: &str = "gta_art_deco_condensed_heavy";

/// One of the title's own UI faces (named as in [`HEAVY`], ...),
/// from `%LOCALAPPDATA%\revictory\ui-fonts\<name>.ttf`: taken out of the
/// title's font library on this machine, never shipped (docs/asset-policy.md).
/// `None` while it is not there, and until the pass after it was added.
pub(crate) fn game_face(ctx: &egui::Context, name: &str) -> Option<FontFamily> {
    let family = FontFamily::Name(name.into());
    if ctx.fonts(|f| f.definitions().families.contains_key(&family)) {
        return Some(family);
    }
    // Tried once a context (each has its own fonts).
    let tried = egui::Id::new("game faces tried");
    if !ctx.data_mut(|d| d.get_temp_mut_or_default::<std::collections::HashSet<String>>(tried).insert(name.to_owned())) {
        return None;
    }
    let path = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("revictory").join("ui-fonts").join(format!("{name}.ttf"));
    let bytes = std::fs::read(&path).ok()?;
    // Takes effect at the next pass.
    ctx.add_font(FontInsert::new(name, FontData::from_owned(bytes), vec![InsertFontFamily { family, priority: FontPriority::Highest }]));
    tracing::info!(path = %path.display(), "overlay: the game's own face loaded");
    None
}

/// A condensed bold face close to the game's menus: Liberation Sans Narrow
/// Bold (a free font, GPL with the font exception), shipped inside us; egui's
/// own font for the first frame, until it is added.
pub(crate) fn family(ctx: &egui::Context) -> FontFamily {
    if let Some(game) = game_face(ctx, HEAVY) {
        return game;
    }
    let name = FontFamily::Name("pc game".into());
    if ctx.fonts(|f| f.definitions().families.contains_key(&name)) {
        return name;
    }
    // Takes effect at the next pass.
    ctx.add_font(FontInsert::new(
        "pc game",
        FontData::from_static(include_bytes!("LiberationSansNarrow-Bold.ttf")),
        vec![InsertFontFamily { family: name, priority: FontPriority::Highest }],
    ));
    FontFamily::Proportional
}


/// `<` (`left`) or `>` centred on `c`.
pub(super) fn chevron(p: &egui::Painter, c: Pos2, left: bool, h: f32, color: Color32) {
    let w = if left { h * 0.28 } else { -h * 0.28 };
    let stroke = Stroke::new((h * 0.1).max(1.5), color);
    p.line_segment([c + vec2(w, -h * 0.5), c + vec2(-w, 0.0)], stroke);
    p.line_segment([c + vec2(-w, 0.0), c + vec2(w, h * 0.5)], stroke);
}

/// A quality level of the title's settings: its name there, its offset in the settings
/// collection and its highest value (game_scarlett_master.exe 1.0.2.1; ReVIctory's
/// `title_quality::KNOBS`), and what the menu calls it and says of it.
pub(crate) struct Knob {
    pub(crate) name: &'static str,
    pub(crate) offset: usize,
    pub(crate) max: u32,
    pub(crate) label: &'static str,
    pub(crate) about: &'static str,
}

pub(crate) const KNOBS: &[Knob] = &[
    Knob { name: "ambientLightingQuality", offset: 0x44, max: 7, label: "Ambient lighting", about: "Controls ambient sky and bounce fill quality across world geometry." },
    Knob { name: "directionalShadowQuality", offset: 0x50, max: 3, label: "Sun shadows", about: "Controls the cascade resolution of sunlight shadows across the city and terrain. Lowering this saves significant GPU shadow-pass time." },
    Knob { name: "globalIlluminationQuality", offset: 0x58, max: 7, label: "Global illumination", about: "Controls bounce-lighting fidelity across interiors and streets. High GPU cost in dense urban areas." },
    Knob { name: "hairQuality", offset: 0x60, max: 7, label: "Hair", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "lightingQuality", offset: 0x64, max: 7, label: "Lighting", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "localShadowQuality", offset: 0x68, max: 3, label: "Local light shadows", about: "Controls the shadow map tile resolution for headlights, streetlamps, and indoor point/spot lights." },
    Knob { name: "mirrorQuality", offset: 0x6c, max: 7, label: "Mirrors", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "particleQuality", offset: 0x70, max: 7, label: "Particles", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "reflectionQuality", offset: 0x74, max: 7, label: "Reflections", about: "Controls reflection resolution and update fidelity on glass, water, and vehicles." },
    Knob { name: "tessellation", offset: 0x80, max: 7, label: "Tessellation", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "textureQuality", offset: 0x84, max: 7, label: "Textures", about: "Controls streaming mip bias and surface detail resolution. Directly affects VRAM usage and streaming pressure." },
    Knob { name: "volumetricsQuality", offset: 0x88, max: 7, label: "Volumetrics", about: "Controls volumetric fog, clouds, and atmospheric light shafts." },
    Knob { name: "waterQuality", offset: 0x8c, max: 7, label: "Water", about: "Controls ocean and water surface shading and detail." },
    Knob { name: "decalQuality", offset: 0xb0, max: 7, label: "Decals", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "particleLightingQuality", offset: 0x128, max: 7, label: "Particle lighting", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "scatteringVolumeQuality", offset: 0x148, max: 7, label: "Light scattering", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "terrainQuality", offset: 0x16c, max: 7, label: "Terrain", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "terrainShadowQuality", offset: 0x170, max: 7, label: "Terrain shadows", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "treeQuality", offset: 0x178, max: 7, label: "Trees", about: "Controls near-field foliage density, branches, and leaf geometry detail." },
    Knob { name: "imposterQuality", offset: 0x180, max: 7, label: "Far trees", about: "Controls distant tree and foliage billboard quality." },
    Knob { name: "volumetricsLightingQuality", offset: 0x190, max: 7, label: "Volumetric lighting", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "waterLightingQuality", offset: 0x19c, max: 7, label: "Water lighting", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "waterReflectionQuality", offset: 0x1ac, max: 7, label: "Water reflections", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "waterRefractionQuality", offset: 0x1b0, max: 7, label: "Water refraction", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "waterSimulationQuality", offset: 0x1b4, max: 7, label: "Water simulation", about: "Sets this graphics quality level of the game. Applied at once." },
    Knob { name: "waterTessellationQuality", offset: 0x1bc, max: 7, label: "Water tessellation", about: "Sets this graphics quality level of the game. Applied at once." },
];

/// The text of value `v` of a level.
pub(crate) fn knob_value(name: &str, v: u32) -> String {
    match (name, v) {
        ("directionalShadowQuality", 0) => "1536 px".to_owned(),
        ("directionalShadowQuality", 1) => "1280 px".to_owned(),
        ("directionalShadowQuality", 2) => "2048 px".to_owned(),
        ("directionalShadowQuality", 3) => "4096 px".to_owned(),
        ("localShadowQuality", 0) => "384 px".to_owned(),
        ("localShadowQuality", 1 | 2) => format!("512 px ({v})"),
        ("localShadowQuality", 3) => "1024 px".to_owned(),
        _ => format!("Level {v}"),
    }
}
