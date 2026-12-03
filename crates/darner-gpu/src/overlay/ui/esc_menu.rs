//! Our pause menu (`overlay/esc.rs`), drawn as the game's own pause screen:
//! a dark panel on the left with the list (an icon and a name a row, the
//! chosen row a white bar fading to the right), the right side for what the
//! chosen row does, and the game's prompts at the bottom right. Laid out in
//! the game's 1280 x 720 and scaled to fit the window, so nothing overlaps
//! at any size. Hover chooses, a click does it; the arrows or W/S, Enter or
//! Space, the wheel, and Esc, Backspace or a right click (back) work too.

use egui::{Align2, Color32, FontFamily, FontId, Key, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};

use super::super::esc::{self, Ask};
use super::MenuState;
use super::pc_graphics::{family, heavy};

/// The panel's colour (sampled from the game's pause screen).
const PANEL_TOP: Color32 = Color32::from_rgb(32, 32, 44);
const PANEL_BOTTOM: Color32 = Color32::from_rgb(36, 34, 46);
const TEXT: Color32 = Color32::from_rgb(230, 230, 232);
const INK: Color32 = Color32::from_rgb(32, 32, 44);
const DIM: Color32 = Color32::from_rgb(120, 118, 132);
const PINK: Color32 = Color32::from_rgb(255, 116, 166);
/// The logo's place (esc-menu/tools/make_logo.py takes the same box).
const LOGO: (f32, f32, f32, f32) = (16.0, 24.0, 112.0, 100.0);
/// The panel's right end, and the list (1280 x 720): its left and right
/// end, the first row's middle, the rows' pitch and the bar's height.
const PANEL: f32 = 362.5;
const LIST: (f32, f32) = (21.5, 341.0);
const FIRST: f32 = 117.0;
const PITCH: f32 = 48.0;
const BAR: f32 = 42.5;
/// The rows' text size, and the side of an icon's picture (a cell of
/// `root-icons.kba`: esc-menu/tools/make_icons.py CELL).
const ROW_TEXT: f32 = 17.3;
const ICON: f32 = 26.0;
/// The rows whose icon the game's own menu has, in the picture's order.
const GAME_ICONS: [Icon; 6] = [Icon::Map, Icon::Game, Icon::Store, Icon::Help, Icon::Camera, Icon::Settings];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Icon {
    Resume,
    Map,
    Game,
    Store,
    Help,
    Camera,
    Settings,
    Monitor,
    Back,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    Resume,
    Ask(Ask),
    Settings,
    /// The Settings page at our GRAPHICS tab.
    Graphics,
    Original,
    Nothing,
}

struct Item {
    icon: Icon,
    label: &'static str,
    about: &'static str,
    act: Act,
}

impl Item {
    /// A row the game's own pause screen has and can do (its right side,
    /// under this menu, then fits it).
    fn game_row(&self) -> bool {
        matches!(self.act, Act::Resume | Act::Ask(_)) || self.icon == Icon::Settings
    }
}

/// The rows: the game's (Map .. Settings at the game's own places), then ours.
fn items() -> Vec<Item> {
    let not_yet = "Not available here yet: no game function for it is known. \"Game's pause menu\" (at the bottom) leaves you in the game's own menu, where it is.";
    let mut items = vec![
        Item { icon: Icon::Resume, label: "Resume", about: "Back to the game.", act: Act::Resume },
        // shortcut: no way yet to open the game's map itself (its pause screen's A opens whatever row it last had); a row again once the map's own function is called.
        Item { icon: Icon::Map, label: "Map", about: "Not from this menu yet. \"Game's pause menu\" (at the bottom) has the map.", act: Act::Nothing },
        Item { icon: Icon::Game, label: "Game", about: not_yet, act: Act::Nothing },
        Item { icon: Icon::Store, label: "Store", about: not_yet, act: Act::Nothing },
        Item { icon: Icon::Help, label: "Help", about: not_yet, act: Act::Nothing },
        Item { icon: Icon::Camera, label: "Photo Studio", about: "The game's Photo Studio. Esc there comes back here.", act: Act::Ask(Ask::PhotoStudio) },
        Item { icon: Icon::Settings, label: "Settings", about: "The game's settings, every tab and row, with the mouse; then the GRAPHICS tab.", act: Act::Settings },
        Item { icon: Icon::Monitor, label: "PC Graphics", about: "The game's graphics quality levels, and what the engine runs with.", act: Act::Graphics },
    ];
    items.push(Item {
        icon: Icon::Back,
        label: "Game's pause menu",
        about: "Leaves this menu and shows the game's own pause menu, as it is under this one.",
        act: Act::Original,
    });
    items
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Page {
    #[default]
    Root,
    Settings,
}

#[derive(Clone, Default)]
struct View {
    page: Page,
    selected: usize,
    /// Which opening of the menu this view is of (`esc::openings`).
    opening: u32,
}

/// A row's icon, `h` high, centred on `c`.
fn icon(p: &egui::Painter, fam: &FontFamily, kind: Icon, c: Pos2, h: f32, color: Color32) {
    let s = Stroke::new((h * 0.085).max(1.0), color);
    let u = h / 2.0;
    let at = |x: f32, y: f32| c + vec2(x * u, y * u);
    match kind {
        Icon::Resume => {
            p.add(Shape::convex_polygon(vec![at(-0.6, -0.8), at(0.8, 0.0), at(-0.6, 0.8)], color, Stroke::NONE));
        }
        Icon::Map => {
            for (x0, x1) in [(-0.95, -0.38), (-0.3, 0.3), (0.38, 0.95)] {
                let lift = if x0 < -0.5 || x0 > 0.0 { 0.12 } else { -0.12 };
                p.add(Shape::convex_polygon(
                    vec![at(x0, -0.8 + lift), at(x1, -0.8 - lift), at(x1, 0.8 - lift), at(x0, 0.8 + lift)],
                    color,
                    Stroke::NONE,
                ));
            }
        }
        Icon::Game => {
            p.rect_stroke(Rect::from_min_max(at(-0.75, -0.85), at(0.75, 0.85)), 0.12 * u, s, egui::StrokeKind::Middle);
            for x in [-0.4, -0.13, 0.13, 0.4] {
                p.line_segment([at(x, 0.25), at(x, 0.85)], s);
            }
        }
        Icon::Store => {
            p.add(Shape::closed_line(vec![at(0.0, -0.9), at(0.85, -0.9), at(0.85, 0.0), at(-0.05, 0.9), at(-0.9, 0.05)], s));
            p.circle_filled(at(0.45, -0.5), 0.13 * u, color);
        }
        Icon::Help => {
            p.circle_stroke(c, 0.9 * u, s);
            heavy(p, fam, c + vec2(0.0, 0.04 * u), Align2::CENTER_CENTER, "?", 1.3 * u, color);
        }
        Icon::Camera => {
            p.rect_stroke(Rect::from_min_max(at(-0.95, -0.5), at(0.95, 0.8)), 0.12 * u, s, egui::StrokeKind::Middle);
            p.add(Shape::line(vec![at(-0.4, -0.5), at(-0.25, -0.8), at(0.25, -0.8), at(0.4, -0.5)], s));
            p.circle_stroke(at(0.0, 0.15), 0.35 * u, s);
        }
        Icon::Settings => {
            for (x, y) in [(-0.6, 0.3), (0.0, -0.35), (0.6, 0.3)] {
                p.line_segment([at(x, -0.9), at(x, y - 0.22)], s);
                p.line_segment([at(x, y + 0.22), at(x, 0.9)], s);
                p.circle_stroke(at(x, y), 0.2 * u, s);
            }
        }
        Icon::Monitor => {
            p.rect_stroke(Rect::from_min_max(at(-0.95, -0.8), at(0.95, 0.45)), 0.08 * u, s, egui::StrokeKind::Middle);
            p.line_segment([at(0.0, 0.45), at(0.0, 0.8)], s);
            p.line_segment([at(-0.45, 0.85), at(0.45, 0.85)], s);
        }
        Icon::Back => {
            p.add(Shape::line(vec![at(0.85, 0.75), at(0.85, -0.1), at(-0.75, -0.1)], s));
            p.add(Shape::line(vec![at(-0.35, -0.5), at(-0.8, -0.1), at(-0.35, 0.3)], s));
        }
    }
}

/// The page; false once it closed itself (the menu is then closed already).
pub(crate) fn page(ctx: &egui::Context, state: &mut MenuState) -> bool {
    let id = egui::Id::new("esc menu");
    let mut view: View = ctx.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    if view.opening != esc::openings() {
        view = View { opening: esc::openings(), ..View::default() };
    }
    let mut keep = true;
    match view.page {
        Page::Settings => {
            if !super::esc_settings::page(ctx, state) {
                view.page = Page::Root;
            }
        }
        Page::Root => keep = root(ctx, &mut view),
    }
    ctx.data_mut(|d| d.insert_temp(id, view));
    keep
}

/// For the pictures (`overlay/shots.rs`): the root page with Settings chosen.
#[cfg(all(test, feature = "diagnostics"))]
pub(crate) fn root_for_picture(ctx: &egui::Context) {
    root(ctx, &mut View { opening: esc::openings(), selected: 6, ..View::default() });
}

/// The root page; false once it closed the menu.
fn root(ctx: &egui::Context, view: &mut View) -> bool {
    let items = items();
    view.selected = view.selected.min(items.len() - 1);
    let fam = family(ctx);
    let screen = ctx.content_rect();
    let s = (screen.width() / 1280.0).min(screen.height() / 720.0);
    let origin = screen.center() - vec2(640.0, 360.0) * s;
    let at = |x: f32, y: f32| origin + vec2(x * s, y * s);
    // The game's list face where it is on this machine (pc_graphics::game_face).
    let regular = super::pc_graphics::game_face(ctx, "gta_art_deco_regular").unwrap_or(FontFamily::Proportional);
    let light = |size: f32| FontId::new(size * s, regular.clone());
    let row_y = |i: usize| FIRST + i as f32 * PITCH;
    let mut act = None;

    egui::Area::new(egui::Id::new("esc menu area")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        let p = ui.painter();
        // The right side is left to the game's own pause screen under this
        // one: its blurred frame, chapter and mission panel, and prompts.
        let split = at(PANEL, 0.0).x;
        super::quad_gradient(p, Rect::from_min_max(screen.min, pos2(split, screen.bottom())), PANEL_TOP, PANEL_TOP, PANEL_BOTTOM, PANEL_BOTTOM);
        // The game's logo, where it stands on the game's own pause menu.
        if let Some(t) = super::esc_settings::picture(ctx, "logo") {
            p.image(t.id(), Rect::from_min_max(at(LOGO.0, LOGO.1), at(LOGO.2, LOGO.3)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }

        // Input: keys, wheel, hover, clicks.
        let (up, down, enter, back, x_key, wheel) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::W),
                i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::S),
                i.key_pressed(Key::Enter) || i.key_pressed(Key::Space),
                i.key_pressed(Key::Escape) || i.key_pressed(Key::Backspace),
                i.key_pressed(Key::X),
                i.raw_scroll_delta.y,
            )
        });
        // The press that opened the menu is not one for it.
        let (enter, back, x_key) = if esc::just_opened() { (false, false, false) } else { (enter, back, x_key) };
        let last = items.len() - 1;
        if up || wheel > 0.0 {
            view.selected = view.selected.saturating_sub(1);
        }
        if down || wheel < 0.0 {
            view.selected = (view.selected + 1).min(last);
        }
        let row_at = |q: Pos2| -> Option<usize> {
            let (x, y) = ((q.x - origin.x) / s, (q.y - origin.y) / s);
            (0..items.len()).find(|&i| (LIST.0..LIST.1).contains(&x) && (y - row_y(i)).abs() <= BAR / 2.0)
        };
        if let Some(i) = resp.hover_pos().and_then(row_at)
            && ctx.input(|i| i.pointer.is_moving())
        {
            view.selected = i;
        }
        if resp.clicked()
            && let Some(i) = resp.interact_pointer_pos().and_then(row_at)
        {
            view.selected = i;
            act = Some(items[i].act);
        }
        if enter {
            act = Some(items[view.selected].act);
        }
        if back || resp.secondary_clicked() {
            act = Some(Act::Resume);
        }
        if x_key {
            act = Some(Act::Ask(Ask::PhotoStudio));
        }

        // The rows.
        let icons = super::esc_settings::picture(ctx, "root-icons");
        for (i, item) in items.iter().enumerate() {
            let y = row_y(i);
            let chosen = i == view.selected;
            if chosen {
                super::esc_settings::bar(p, Rect::from_min_max(at(LIST.0, y - BAR / 2.0), at(LIST.1, y + BAR / 2.0)));
            }
            let enabled = item.act != Act::Nothing;
            let color = match (chosen, enabled) {
                (true, true) => INK,
                (true, false) => Color32::from_rgb(110, 108, 120),
                (false, true) => TEXT,
                (false, false) => DIM,
            };
            // The game's own icon where its picture is on this machine, else ours.
            // shortcut: the Store's is half under its notice dot on the game's menu, so ours is drawn; take it from a capture without the dot when one is at hand.
            let cell = GAME_ICONS.iter().position(|k| *k == item.icon).filter(|_| item.icon != Icon::Store);
            match (&icons, cell) {
                (Some(t), Some(n)) => {
                    let uv = Rect::from_min_max(pos2(n as f32 / 6.0, 0.0), pos2((n + 1) as f32 / 6.0, 1.0));
                    p.image(t.id(), Rect::from_center_size(at(42.25, y), vec2(ICON * s, ICON * s)), uv, color);
                }
                _ => icon(p, &fam, item.icon, at(42.25, y), 18.5 * s, color),
            }
            p.text(at(59.0, y), Align2::LEFT_CENTER, item.label, light(ROW_TEXT), color);
            // Ours after the game's six: a hairline sets them apart.
            if item.icon == Icon::Settings {
                p.line_segment([at(LIST.0 + 20.0, y + PITCH / 2.0), at(LIST.1 - 20.0, y + PITCH / 2.0)], Stroke::new(1.0 * s, Color32::from_white_alpha(24)));
            }
        }

        // The right side, only for a row the game's screen knows nothing
        // of (ours, or one not available yet): what it does, on a dark card.
        let item = &items[view.selected];
        if !item.game_row() {
            let about = p.layout(item.about.to_owned(), light(19.0), Color32::from_gray(230), 440.0 * s);
            let h = about.size().y / s;
            p.rect_filled(Rect::from_min_max(at(760.0, 110.0), at(1268.0, 300.0 + h)), 6.0 * s, Color32::from_black_alpha(200));
            p.text(at(1241.0, 146.0), Align2::RIGHT_CENTER, if item.act == Act::Nothing { "NOT AVAILABLE" } else { "SEBASTIANVI" }, light(28.0), Color32::from_gray(230));
            heavy(p, &fam, at(1241.0, 189.0), Align2::RIGHT_CENTER, &item.label.to_uppercase(), 40.0 * s, PINK);
            p.line_segment([at(780.0, 246.0), at(1248.0, 246.0)], Stroke::new(1.5 * s, Color32::from_white_alpha(60)));
            p.galley(at(1225.0, 262.0) - vec2(about.size().x, 0.0), about, Color32::WHITE);
            p.line_segment([at(780.0, 278.0 + h), at(1248.0, 278.0 + h)], Stroke::new(1.5 * s, Color32::from_white_alpha(60)));
        }

        // Prompts, bottom right: the game's own show from under this menu;
        // these are only their click areas (laid out as the game's).
        // From the label's left to the key's right, in 1280 x 720 (measured on
        // the game's pause screen at 2560 x 1440).
        for (from, to, does) in [(1192.0, 1252.0, Act::Resume), (1107.0, 1179.0, item.act), (973.0, 1094.0, Act::Ask(Ask::PhotoStudio))] {
            let hit = Rect::from_min_max(at(from, 680.0), at(to, 703.0));
            if does != Act::Nothing && resp.clicked() && resp.interact_pointer_pos().is_some_and(|q| hit.contains(q)) {
                act = Some(does);
            }
        }
    });

    match act {
        Some(Act::Resume) => esc::close(Some(Ask::Resume)),
        Some(Act::Ask(a)) => esc::close(Some(a)),
        Some(Act::Original) => esc::close(None),
        Some(Act::Settings) => view.page = Page::Settings,
        Some(Act::Graphics) => {
            super::esc_settings::open_at(ctx, "GRAPHICS");
            view.page = Page::Settings;
        }
        Some(Act::Nothing) | None => return true,
    }
    esc::is_open()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_rows_stand_where_the_game_has_them() {
        let items = items();
        // Map at the game's first row (middle at 165 of 720), Settings at its sixth.
        let map = items.iter().position(|i| i.label == "Map").unwrap();
        let settings = items.iter().position(|i| i.label == "Settings").unwrap();
        assert_eq!(FIRST + map as f32 * PITCH, 165.0);
        assert_eq!(FIRST + settings as f32 * PITCH, 405.0);
        // Every row above the prompts (from 660).
        assert!(FIRST + (items.len() - 1) as f32 * PITCH + BAR / 2.0 < 660.0);
        assert_eq!(items[0].act, Act::Resume);
    }
}
