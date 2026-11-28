//! Everyday controls, shortcut hints, and first-use guidance.
use super::*;
use crate::{
    coords::CAMERA_ZOOM_MIN,
    keybindings::{
        BINDING_CLEAR, BINDING_ERASE_SELECTION, BINDING_FLIP_STAMP, BINDING_JUMP,
        BINDING_RANDOMIZE, BINDING_RESET_CAMERA, BINDING_RESET_TO_START, BINDING_ROTATE_STAMP,
        BINDING_RUN_PAUSE, BINDING_STEP, BINDING_TOGGLE_BOUNDARY_MODE, BINDING_TOGGLE_DIAGNOSTICS,
        BINDING_TOGGLE_GRID, BINDING_TOGGLE_HELP, BINDING_TOGGLE_PALETTE, BINDING_TOOL_DRAW,
        BINDING_TOOL_ERASE, BINDING_TOOL_SELECT, BINDING_TOOL_STAMP, CAPS_COPY, CAPS_OPEN,
        CAPS_REDO, CAPS_SAVE, CAPS_UNDO, KeyBinding, shortcut_label,
    },
    shared::MainCamera,
};
use bevy::{
    a11y::AccessibilityNode,
    text::{FontFeatureTag, Justify},
};

#[derive(Component)]
pub(super) struct Tooltip(pub String);
#[derive(Component)]
pub(super) struct WideLabel;
#[derive(Component, Default)]
pub(super) struct TallLabel {
    pub always_show: bool,
}
#[derive(Component)]
pub(super) struct ZoomLabel;
#[derive(Component)]
pub(super) struct FeedbackOverlay;
#[derive(Component)]
pub(super) struct FeedbackText;

pub(super) fn numeric_font(size: f32) -> TextFont {
    TextFont {
        font: UI_FONT.into(),
        font_size: FontSize::Px(size),
        font_features: [FontFeatureTag::TABULAR_FIGURES].into(),
        ..default()
    }
}
/// The shortcut hint shown for the hovered or keyboard-focused control.
#[derive(Component, Default)]
pub(super) struct Overlay {
    target: Option<Entity>,
    elapsed: f32,
}
/// Seconds the pointer rests on a control before its hint shows. The hint
/// appears within the frames that keep coming after the pointer stops.
const HINT_DELAY: f32 = 0.45;
const _: () = assert!(HINT_DELAY < crate::frame_pacing::SETTLE.as_secs_f32());
#[derive(Component)]
pub(super) struct OverlayText;

pub(super) fn pattern_hint(name: &str) -> String {
    format!("Select {name} · click the board to place")
}

/// The tooltip for a control: what it does, and its shortcut as Help names it.
pub(super) fn hint(action: Action) -> String {
    let key = |binding: KeyBinding| shortcut_label(binding.caps);
    let undo = shortcut_label(CAPS_UNDO);
    match action {
        Action::Play => format!("Play / pause · {}", key(BINDING_RUN_PAUSE)),
        Action::ResetToStart => format!(
            "Back to the board this run started from · {} · undo with {undo}",
            key(BINDING_RESET_TO_START)
        ),
        Action::Step => format!("Step one generation · {}", key(BINDING_STEP)),
        Action::Jump => format!(
            "The generation · click to jump forward to another · {}",
            key(BINDING_JUMP)
        ),
        Action::JumpBy => "Run this many generations at full speed, then pause".into(),
        Action::JumpTo => "Run at full speed until this generation, then pause".into(),
        Action::Undo => format!("Undo the last edit · {undo}"),
        Action::Redo => format!("Redo the last edit · {}", shortcut_label(CAPS_REDO)),
        Action::Grid => format!("Show / hide the grid · {}", key(BINDING_TOGGLE_GRID)),
        Action::CellAge => {
            "Brighten newborn cells, deepen old ones, and fade where cells died".into()
        }
        Action::FitBoard => format!(
            "Fit the whole board in the canvas · {}",
            key(BINDING_RESET_CAMERA)
        ),
        Action::ZoomIn => "Zoom in · or scroll over the canvas · middle-drag to pan".into(),
        Action::ZoomOut => "Zoom out · or scroll over the canvas · middle-drag to pan".into(),
        Action::SpeedAdjust(step) if step < 0 => {
            "Decrease speed by 1 gen/s · ∞ steps back to 40".into()
        }
        Action::SpeedAdjust(_) => "Increase speed by 1 gen/s, up to 40".into(),
        Action::MaxSpeed => {
            "∞ · run as fast as possible · click again to return to the set speed".into()
        }
        Action::Help => format!("Controls and tips · {}", key(BINDING_TOGGLE_HELP)),
        Action::Diagnostics => format!(
            "Simulation diagnostics · {}",
            key(BINDING_TOGGLE_DIAGNOSTICS)
        ),
        Action::Rotate => format!("Rotate stamp 90° clockwise · {}", key(BINDING_ROTATE_STAMP)),
        Action::Flip => format!("Flip stamp horizontally · {}", key(BINDING_FLIP_STAMP)),
        Action::Randomize => format!(
            "Randomize using the density and seed in Settings · {}",
            key(BINDING_RANDOMIZE)
        ),
        Action::Clear => format!(
            "Clear the board · {} · undo with {undo}",
            key(BINDING_CLEAR)
        ),
        Action::Edges(crate::board::BoundaryMode::Wrap) => format!(
            "Cells leaving one edge come back on the opposite edge · {} switches",
            key(BINDING_TOGGLE_BOUNDARY_MODE)
        ),
        Action::Edges(crate::board::BoundaryMode::Fixed) => format!(
            "Cells beyond the edges count as dead · {} switches",
            key(BINDING_TOGGLE_BOUNDARY_MODE)
        ),
        Action::Unbounded => format!(
            "No edges: the board grows as far as the pattern does · {} switches",
            key(BINDING_TOGGLE_BOUNDARY_MODE)
        ),
        Action::Tool(EditTool::Draw) => format!(
            "Draw · {} · paint cells with the left mouse button",
            key(BINDING_TOOL_DRAW)
        ),
        Action::Tool(EditTool::Erase) => format!(
            "Erase · {} · clear cells; right-drag also erases",
            key(BINDING_TOOL_ERASE)
        ),
        Action::Tool(EditTool::Stamp) => format!(
            "Stamp · {} · pick a pattern and place it on the board · {} hides the palette",
            key(BINDING_TOOL_STAMP),
            key(BINDING_TOGGLE_PALETTE)
        ),
        Action::Tool(EditTool::Select) => format!(
            "Select · {} · drag a rectangle · {} clears it, {} copies it as RLE",
            key(BINDING_TOOL_SELECT),
            key(BINDING_ERASE_SELECTION),
            shortcut_label(CAPS_COPY)
        ),
        // The web build has no workspace files.
        Action::Import if crate::shared::WEB_BUILD => "Add an RLE pattern to your library".into(),
        Action::Import => "Add an RLE pattern to your library, or open a workspace file".into(),
        Action::Export if crate::shared::WEB_BUILD => {
            "Copy the board as RLE, or download an image or a GIF".into()
        }
        Action::Export => {
            "Copy the board as RLE, or save an image, a GIF, or a workspace file".into()
        }
        Action::Settings => {
            "Board size, rule, randomization, theme, grid, cell age, and edges".into()
        }
        Action::More => "Grid, cell age, import, export, settings, and help".into(),
        Action::ApplyRandomize => {
            "Use this density and optional seed for future randomizations".into()
        }
        Action::RandomizeNow => {
            format!("Apply the density and seed, then replace the board · undo with {undo}")
        }
        Action::FillCanvas => {
            "Size the board to fill the canvas, and follow the window's size".into()
        }
        Action::PauseWhenSettled => {
            "Pause when the board stops changing, or starts repeating with a period up to 128"
                .into()
        }
        Action::RulePreset(_) => format!("Switch the board to this rule · undo with {undo}"),
        Action::Theme(_) if crate::shared::WEB_BUILD => {
            "Switch the colours of the board and interface".into()
        }
        Action::Theme(_) => {
            "Switch the colours of the board and interface · saved automatically".into()
        }
        Action::ApplyRule => "Use the rulestring above, written in B/S notation".into(),
        Action::EditRule => "The board's rule · click to change it in Settings".into(),
        Action::ToggleEdges => format!(
            "Switch between wrapping, fixed, and unbounded edges · {}",
            key(BINDING_TOGGLE_BOUNDARY_MODE)
        ),
        Action::ExportRle => "Copy the live cells to the clipboard as RLE".into(),
        Action::CancelRecording => "Stop recording the GIF, and save nothing".into(),
        Action::SaveGifPeriod => {
            "Record until the board comes back to this generation, for a GIF that loops without a jump"
                .into()
        }
        Action::SaveGif => {
            "Record this many generations of the selection, or else the board, as a GIF".into()
        }
        Action::SaveImage => {
            "Save the selection, or else the board, as a PNG in the theme's colours".into()
        }
        Action::SaveWorkspace => format!(
            "Save the board, generation, rule, edges, speed, and imported patterns · {}",
            shortcut_label(CAPS_SAVE)
        ),
        Action::OpenWorkspace => format!(
            "Choose a workspace file to replace this one · asks first · {}",
            shortcut_label(CAPS_OPEN)
        ),
        Action::OpenRle => "Load an .rle file into the fields above, to preview and import".into(),
        Action::ConfirmOpenWorkspace => {
            "Replace this workspace with the chosen file · clears undo".into()
        }
        Action::CancelOpenWorkspace => "Keep the current workspace · Escape also cancels".into(),
        Action::CloseDialog => "Close this dialog · Escape".into(),
        _ => String::new(),
    }
}

pub(super) fn navigate(
    event: On<Activate>,
    actions: Query<&Action>,
    view: Res<crate::canvas_view::CanvasView>,
    mut sim: ResMut<Simulation>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<MainCamera>>,
) {
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if let Ok((mut transform, mut projection)) = cameras.single_mut() {
        match action {
            Action::FitBoard => view.fit_camera(&mut sim, &mut transform, &mut projection),
            Action::ZoomIn | Action::ZoomOut => {
                if let Projection::Orthographic(ortho) = &mut *projection {
                    let factor = if *action == Action::ZoomIn {
                        1.0 / 1.25
                    } else {
                        1.25
                    };
                    ortho.scale = (ortho.scale * factor).clamp(CAMERA_ZOOM_MIN, sim.zoom_max());
                }
            }
            _ => {}
        }
    }
}

/// The plane zooms out far enough to round down to nothing.
fn zoom_label(percent: f32) -> String {
    if percent < 1.0 {
        "<1%".to_owned()
    } else {
        format!("{percent:.0}%")
    }
}

/// The fastest fixed rate. Past it is only ∞, maximum speed.
pub(super) const MAX_FIXED_RATE: f32 = 40.0;

/// Steps the rate by 1 gen/s within 1–40. ∞ has its own toggle, so only
/// stepping down leaves it, to the fastest fixed rate.
pub(super) fn step_speed(app: &mut GolApp, step: i8) {
    if app.is_max_speed() {
        if step < 0 {
            app.set_tick_rate_ms(rate_to_ms(MAX_FIXED_RATE));
        }
        return;
    }
    let rate = (fixed_rate(app) * 10.0).round() / 10.0;
    app.set_tick_rate_ms(rate_to_ms(rate + f32::from(step)));
}

/// ∞ on or off. Off returns to the fixed rate set before, which ∞ keeps.
pub(super) fn toggle_max_speed(app: &mut GolApp) {
    if app.is_max_speed() {
        app.set_tick_rate_ms(app.tick_rate_ms());
    } else {
        app.set_max_speed();
    }
}

pub(super) fn rate_to_ms(rate: f32) -> u64 {
    (1000.0 / rate.clamp(1.0, MAX_FIXED_RATE)).round() as u64
}

pub(super) fn fixed_rate(app: &GolApp) -> f32 {
    1000.0 / app.tick_rate_ms() as f32
}

pub(super) fn overlays(commands: &mut Commands) {
    commands
        .spawn((
            NativeRoot,
            Overlay::default(),
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                padding: UiRect::all(px(12)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(8)),
                width: px(OVERLAY_WIDTH),
                ..default()
            },
            ThemedBackground(Token::Panel),
            ThemedBorder(Token::Line),
            GlobalZIndex(100),
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn((OverlayText, label("", 13.0, Token::Muted)));
        });
}

const OVERLAY_WIDTH: f32 = 280.0;

type OverlayNode<'a> = (
    &'a mut Node,
    Option<&'a mut Overlay>,
    Has<WideLabel>,
    Option<&'a TallLabel>,
);

type TooltipNode<'a> = (
    Entity,
    &'a Tooltip,
    &'a Hovered,
    &'a ComputedNode,
    &'a UiGlobalTransform,
    &'a mut AccessibilityNode,
    Has<toolbar::MenuItem>,
);

pub(super) fn sync_overlays(
    view: ViewState,
    menu: Res<toolbar::WorkspaceMenu>,
    windows: Query<&Window, With<PrimaryWindow>>,
    time: Res<Time>,
    mut hints: Query<TooltipNode>,
    mut nodes: Query<OverlayNode>,
    mut texts: Query<&mut Text, With<OverlayText>>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let mut hovered = None;
    let mut focused = None;
    for (entity, tooltip, hover, computed, transform, mut accessible, menu_item) in &mut hints {
        if tooltip.0.is_empty() {
            continue;
        }
        accessible.set_description(tooltip.0.clone());
        // Menu items are labelled, and a hint would cover the open menu.
        if menu.open || (menu.collapsed && menu_item) {
            continue;
        }
        // Layout works in physical pixels; the overlay is placed in logical ones.
        let scale = computed.inverse_scale_factor();
        let rect = Rect::from_center_size(transform.translation * scale, computed.size() * scale);
        if hover.get() {
            hovered = Some((entity, tooltip.0.clone(), rect));
        }
        // Clicking a control also focuses it, so only keyboard focus counts.
        if view.focus_visible.0 && view.focus.get() == Some(entity) {
            focused = Some((entity, tooltip.0.clone(), rect));
        }
    }
    let candidate = hovered.or(focused);
    for (mut node, overlay, wide, tall) in &mut nodes {
        if wide {
            set_if_neq!(
                node.display,
                if window.width() < 850.0 {
                    Display::None
                } else {
                    Display::Flex
                }
            );
        }
        if let Some(tall) = tall {
            set_if_neq!(
                node.display,
                if window.height() < 560.0 && !tall.always_show {
                    Display::None
                } else {
                    Display::Flex
                }
            );
        }
        let Some(mut overlay) = overlay else {
            continue;
        };
        let next = candidate.as_ref().map(|c| c.0);
        // The frame a hover starts may follow a long idle wait, which must not
        // count towards the delay.
        if overlay.target != next {
            overlay.target = next;
            overlay.elapsed = 0.0;
        } else {
            overlay.elapsed += time.delta_secs();
        }
        let keyboard = view.focus_visible.0 && view.focus.get() == next;
        let show = candidate.is_some() && (overlay.elapsed >= HINT_DELAY || keyboard);
        let rect = candidate.as_ref().map_or(Rect::default(), |c| c.2);
        let left = rect
            .min
            .x
            .min(window.width() - OVERLAY_WIDTH - 8.0)
            .max(8.0);
        // Open away from the nearest window edge, anchored to the control so
        // the hint never depends on its own height.
        let (top, bottom) = if rect.center().y < window.height() / 2.0 {
            (px(rect.max.y + 8.0), Val::Auto)
        } else {
            (Val::Auto, px(window.height() - rect.min.y + 8.0))
        };
        set_if_neq!(
            node.display,
            if show && view.mode.dialog.is_none() {
                Display::Flex
            } else {
                Display::None
            }
        );
        set_if_neq!(node.left, px(left));
        set_if_neq!(node.top, top);
        set_if_neq!(node.bottom, bottom);
        if let Some((_, text, _)) = &candidate {
            for mut label in &mut texts {
                set_if_neq!(label.0, text.clone());
            }
        }
    }
}

type FooterNode<'a> = (
    &'a mut Node,
    Has<Sidebar>,
    Option<&'a Readout>,
    Option<&'a Action>,
    Has<toolbar::ToolbarButton>,
    Has<sparkline::Sparkline>,
);

/// Grows a readout to the widest it has been, so its neighbours stay put as
/// digits come and go, without reserving room for numbers it never shows.
/// Holds the width it starts from, and returns to when the board jumps.
#[derive(Component)]
pub(super) struct KeepWidest(pub Val);

pub(super) fn keep_widest(mut nodes: Query<(&mut Node, &ComputedNode), With<KeepWidest>>) {
    for (mut node, computed) in &mut nodes {
        let width = computed.size().x * computed.inverse_scale_factor();
        let widest = match node.min_width {
            Val::Px(widest) => widest,
            _ => 0.0,
        };
        if width > widest + 0.5 {
            node.min_width = px(width.ceil());
        }
    }
}

/// A word and its number, kept close together.
pub(super) fn readout_group() -> impl Bundle {
    Node {
        align_items: AlignItems::Center,
        column_gap: px(5),
        flex_shrink: 0.0,
        ..default()
    }
}

/// A status bar number with tabular digits. Counts are right-aligned so the
/// word after them stays put; trailing readouts are left-aligned.
pub(super) fn number(kind: Readout, size: f32, color: Token) -> impl Bundle {
    let justify = match kind {
        Readout::Change | Readout::Pointer => Justify::Left,
        _ => Justify::Right,
    };
    // Room for the largest board's far corner from the start, so the pointer
    // readout neither wraps nor pushes its neighbours as coordinates grow.
    let min_width = if kind == Readout::Pointer {
        px(96)
    } else {
        Val::Auto
    };
    (
        Text::default(),
        numeric_font(size),
        ThemedText(color),
        Pickable::IGNORE,
        // No `LineBreak::NoWrap`: it lays text out unbounded, which ignores
        // `justify`. Not shrinking is what keeps these on one line.
        TextLayout {
            justify,
            ..default()
        },
        Node {
            min_width,
            flex_shrink: 0.0,
            ..default()
        },
        kind,
        KeepWidest(min_width),
    )
}

/// The UI font has no arrows, so the change is signed: +12, −12, or ±0.
fn change_text(change: Option<isize>) -> String {
    match change {
        None => String::new(),
        Some(0) => "±0".to_owned(),
        Some(change) if change > 0 => format!("+{change}"),
        Some(change) => format!("−{}", change.unsigned_abs()),
    }
}

/// The step of hyperspeed as a power of two, as in ×2¹⁶.
fn hyper_text(power: u8) -> String {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    let exponent: String = power
        .to_string()
        .bytes()
        .map(|digit| DIGITS[usize::from(digit - b'0')])
        .collect();
    format!("×2{exponent}")
}

/// The population and its change, whose tooltip says how the board settled.
#[derive(Component)]
pub(super) struct PopulationReadout;

const POPULATION_HINT: &str =
    "Live cells, their change over the latest generation, and a line of the last 256";

type StatusText<'a> = (
    &'a mut Text,
    &'a mut ThemedText,
    &'a Readout,
    &'a mut Node,
    Option<&'a KeepWidest>,
);

/// What the board looked like last frame, to tell a jump from a tick.
type BoardShape = (usize, Option<(usize, usize)>, usize);

pub(super) fn sync_status(
    sim: Res<Simulation>,
    hovered: Res<crate::render_plugin::HoveredCell>,
    mut texts: Query<StatusText>,
    mut pills: Query<(&mut ThemedBackground, &mut ThemedBorder), With<StatusPill>>,
    mut population: Query<&mut Tooltip, With<PopulationReadout>>,
    mut last: Local<Option<BoardShape>>,
) {
    let running = sim.app.is_running();
    let settled = sim.app.settled();
    for mut tooltip in &mut population {
        let hint = settled.map_or_else(
            || POPULATION_HINT.to_owned(),
            |settled| format!("Board {settled}"),
        );
        if tooltip.0 != hint {
            tooltip.0 = hint;
        }
    }
    for (mut background, mut border) in &mut pills {
        background.set_if_neq(ThemedBackground(if running {
            Token::Accent
        } else {
            Token::Surface
        }));
        border.set_if_neq(ThemedBorder(if running {
            Token::Accent
        } else {
            Token::Line
        }));
    }
    let size = sim.app.board.size();
    let live = sim.app.board.live_cells_count();
    // A cleared or resized board, or a generation counter that went back,
    // makes the readouts start over at their own widths. Each then grows to
    // its current number again; ordinary ticks still never shrink them.
    let jumped = last.is_some_and(|(epoch, last_size, count)| {
        sim.app.epoch < epoch || last_size != size || (live == 0 && count != 0)
    });
    *last = Some((sim.app.epoch, size, live));
    for (mut text, mut color, readout, mut node, keep) in &mut texts {
        if jumped && let Some(keep) = keep {
            set_if_neq!(node.min_width, keep.0);
        }
        let value = match readout {
            Readout::Status => {
                color.set_if_neq(ThemedText(if running {
                    Token::OnAccent
                } else {
                    Token::Muted
                }));
                // A jump on a tree holds the counter still until it lands, and
                // hyperspeed moves it a power of two at a time.
                match (running, sim.app.jump_target(), sim.app.hyperspeed()) {
                    (true, Some(_), _) => "Jumping".to_owned(),
                    (true, None, Some(power)) => format!("Running {}", hyper_text(power)),
                    (true, None, None) => "Running".to_owned(),
                    (false, ..) => "Paused".to_owned(),
                }
            }
            Readout::Generation => sim.app.epoch.to_string(),
            Readout::Population => live.to_string(),
            Readout::Change => {
                color.set_if_neq(ThemedText(if settled.is_some() {
                    Token::Ink
                } else {
                    Token::Muted
                }));
                settled.map_or_else(
                    || change_text(sim.app.population_change()),
                    crate::settle::Settled::label,
                )
            }
            Readout::Pointer => hovered
                .0
                .map(|cell| {
                    let (col, row) = crate::coords::shown_cell(cell, size);
                    format!("({col}, {row})")
                })
                .unwrap_or_default(),
            // The edges button says the board is unbounded, and there's no size to add.
            Readout::Board => size
                .map(|(cols, rows)| format!("{cols} × {rows} cells"))
                .unwrap_or_default(),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
}

/// − 100% + in one box, like the speed field: the steps share its border and
/// background, and show a border of their own only for keyboard focus.
pub(super) fn zoom_stepper(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Node {
                align_items: AlignItems::Center,
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(7)),
                flex_shrink: 0.0,
                ..default()
            },
            ThemedBackground(Token::Field),
            ThemedBorder(Token::Line),
            accessibility::named_node(accesskit::Role::Group, "Zoom"),
        ))
        .with_children(|p| {
            for (name, text, action) in [
                ("Zoom out", "−", Action::ZoomOut),
                ("Zoom in", "+", Action::ZoomIn),
            ] {
                if action == Action::ZoomIn {
                    p.spawn((
                        ZoomLabel,
                        Text::new("100%"),
                        numeric_font(13.0),
                        ThemedText(Token::Ink),
                        TextLayout {
                            justify: Justify::Center,
                            ..default()
                        },
                        Tooltip("Zoom relative to Fit board (100%) · V fits the board".into()),
                        Hovered::default(),
                        Node {
                            min_width: px(48),
                            flex_shrink: 0.0,
                            ..default()
                        },
                    ));
                }
                let step = button(p, text, action);
                p.commands().entity(step).insert((
                    Name::new(name),
                    Node {
                        padding: UiRect::axes(px(10), px(9)),
                        border_radius: if action == Action::ZoomOut {
                            BorderRadius::left(px(6))
                        } else {
                            BorderRadius::right(px(6))
                        },
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        flex_shrink: 0.0,
                        ..default()
                    },
                ));
            }
        });
}

/// From these widths the status bar has room for the edges button, then the
/// population line, then the board size too, even with seven-digit counts on a
/// 2048 × 2048 board.
const EDGES_BUTTON_MIN_WIDTH: f32 = 850.0;
const SPARKLINE_MIN_WIDTH: f32 = 900.0;
const BOARD_READOUT_MIN_WIDTH: f32 = 1010.0;

pub(super) fn sync_footer(
    windows: Query<&Window, With<PrimaryWindow>>,
    view: Res<crate::canvas_view::CanvasView>,
    cameras: Query<&Projection, With<MainCamera>>,
    mut nodes: Query<FooterNode>,
    mut zoom: Query<&mut Text, With<ZoomLabel>>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    for (mut node, sidebar, readout, action, toolbar_button, sparkline) in &mut nodes {
        if sidebar {
            set_if_neq!(node.bottom, px(STATUS_BAR_HEIGHT + 16.0));
        }
        if matches!(readout, Some(Readout::Board)) {
            set_if_neq!(
                node.display,
                if window.width() >= BOARD_READOUT_MIN_WIDTH {
                    Display::Flex
                } else {
                    Display::None
                }
            );
        }
        if sparkline {
            set_if_neq!(
                node.display,
                if window.width() >= SPARKLINE_MIN_WIDTH {
                    Display::Flex
                } else {
                    Display::None
                }
            );
        }
        if matches!(action, Some(Action::ToggleEdges)) {
            set_if_neq!(
                node.display,
                if window.width() >= EDGES_BUTTON_MIN_WIDTH {
                    Display::Flex
                } else {
                    Display::None
                }
            );
        }
        if let Some(action) = action
            && !toolbar_button
            && !matches!(
                action,
                Action::Pattern(_) | Action::SpeedAdjust(_) | Action::ZoomIn | Action::ZoomOut
            )
        {
            set_if_neq!(
                node.padding,
                UiRect::axes(px(if window.width() < 850.0 { 8.0 } else { 12.0 }), px(9))
            );
            if *action == Action::Play {
                set_if_neq!(
                    node.min_width,
                    px(if window.width() < 850.0 { 64.0 } else { 72.0 })
                );
            }
        }
    }
    if let Ok(Projection::Orthographic(ortho)) = cameras.single()
        && let Ok(mut text) = zoom.single_mut()
    {
        let value = zoom_label(view.fit_scale / ortho.scale * 100.0);
        if text.0 != value {
            text.0 = value;
        }
    }
}

pub(super) fn feedback_overlay(commands: &mut Commands) {
    commands
        .spawn((
            NativeRoot,
            FeedbackOverlay,
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                padding: UiRect::all(px(12)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            ThemedBackground(Token::Panel),
            ThemedBorder(Token::Line),
            GlobalZIndex(20),
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn((
                FeedbackText,
                label("", 14.0, Token::Ink),
                accessibility::feedback_node(),
            ));
        });
}

pub(super) fn sync_feedback(
    time: Res<Time>,
    sim: Res<Simulation>,
    mut feedback: ResMut<EditFeedback>,
    view: ViewState,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut nodes: Query<&mut Node, With<FeedbackOverlay>>,
    mut texts: Query<&mut Text, With<FeedbackText>>,
) {
    feedback.remaining = (feedback.remaining - time.delta_secs()).max(0.0);
    let Ok(window) = windows.single() else {
        return;
    };
    let canvas = canvas_rect(window.size());
    // Beside an open palette, which floats over this corner of the canvas.
    let left = 12.0
        + if sim.app.palette_shown() {
            palette_rect(window.size()).max.x
        } else {
            canvas.min.x
        };
    for mut node in &mut nodes {
        set_if_neq!(
            node.display,
            if feedback.remaining > 0.0 && view.mode.dialog.is_none() {
                Display::Flex
            } else {
                Display::None
            }
        );
        set_if_neq!(node.left, px(left));
        set_if_neq!(node.bottom, px(window.height() - canvas.max.y + 8.0));
        set_if_neq!(node.max_width, px((canvas.max.x - left - 12.0).max(0.0)));
    }
    for mut text in &mut texts {
        let value = if feedback.remaining > 0.0 {
            feedback.message.as_ref()
        } else {
            ""
        };
        if text.0 != value {
            text.0 = value.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_labels_never_read_as_nothing() {
        assert_eq!(super::zoom_label(300.0), "300%");
        assert_eq!(super::zoom_label(1.0), "1%");
        assert_eq!(super::zoom_label(0.04), "<1%");
    }

    #[test]
    fn readout_widths_start_over_when_the_board_jumps_but_not_when_it_ticks() {
        let mut world = World::new();
        let mut app = GolApp::new(16, 16);
        app.randomize_board();
        world.insert_resource(Simulation::new(app));
        world.init_resource::<crate::render_plugin::HoveredCell>();
        let spawn = |world: &mut World, kind, base| {
            world
                .spawn((
                    Text::default(),
                    ThemedText(Token::Ink),
                    kind,
                    Node {
                        min_width: px(120),
                        ..default()
                    },
                    KeepWidest(base),
                ))
                .id()
        };
        let generation = spawn(&mut world, Readout::Generation, Val::Auto);
        let pointer = spawn(&mut world, Readout::Pointer, px(96));
        // A registered system remembers last frame, unlike `run_system_once`.
        let system = world.register_system(sync_status);
        let sync = |world: &mut World| {
            world.run_system(system).unwrap();
            let width = |entity| world.get::<Node>(entity).unwrap().min_width;
            (width(generation), width(pointer))
        };
        let grown = (px(120), px(120));
        assert_eq!(sync(&mut world), grown);
        world.resource_mut::<Simulation>().app.increment_epoch();
        assert_eq!(sync(&mut world), grown, "a generation is a tick");
        world.resource_mut::<Simulation>().app.clear_board();
        assert_eq!(sync(&mut world), (Val::Auto, px(96)));

        // Growing again, then resetting the counter, starts over too.
        for entity in [generation, pointer] {
            world.get_mut::<Node>(entity).unwrap().min_width = px(120);
        }
        assert_eq!(sync(&mut world), grown);
        world.resource_mut::<Simulation>().app.reset_epoch();
        assert_eq!(sync(&mut world), (Val::Auto, px(96)));
    }

    #[test]
    fn the_population_readout_says_how_the_board_settled() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let mut app = GolApp::new(16, 16);
        for col in 4..7 {
            app.populate_board(col, 4);
        }
        world.insert_resource(Simulation::new(app));
        world.init_resource::<crate::render_plugin::HoveredCell>();
        let change = world
            .spawn((Text::default(), ThemedText(Token::Muted), Readout::Change))
            .id();
        let group = world
            .spawn((PopulationReadout, Tooltip(String::new())))
            .id();
        let sync = |world: &mut World| {
            world.run_system_once(sync_status).unwrap();
            (
                world.get::<Text>(change).unwrap().0.clone(),
                *world.get::<ThemedText>(change).unwrap() == ThemedText(Token::Ink),
                world.get::<Tooltip>(group).unwrap().0.clone(),
            )
        };

        world.resource_mut::<Simulation>().app.increment_epoch();
        assert_eq!(
            sync(&mut world),
            ("±0".to_owned(), false, POPULATION_HINT.to_owned())
        );

        world.resource_mut::<Simulation>().app.increment_epoch();
        assert_eq!(
            sync(&mut world),
            (
                "period\u{a0}2".to_owned(),
                true,
                "Board repeating every 2 generations since generation 0".to_owned()
            )
        );

        // An edit returns to the ordinary readout.
        world.resource_mut::<Simulation>().app.populate_board(1, 1);
        assert_eq!(
            sync(&mut world),
            (String::new(), false, POPULATION_HINT.to_owned())
        );
    }

    #[test]
    fn an_edit_notice_shows_until_it_fades() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        world.insert_resource(Simulation::new(GolApp::new(8, 8)));
        world.init_resource::<EditFeedback>();
        world.init_resource::<Time>();
        world.init_resource::<NativeUi>();
        world.insert_resource(GridOverlay { enabled: false });
        world.init_resource::<CellAge>();
        world.init_resource::<crate::shared::BoardSettings>();
        world.init_resource::<InputFocus>();
        world.init_resource::<InputFocusVisible>();
        world.init_resource::<Theme>();
        world.init_resource::<crate::native_ui_plugin::dialogs::Drafts>();
        world.spawn((Window::default(), PrimaryWindow));
        let notice = world.spawn((FeedbackOverlay, Node::default())).id();
        let shown = |world: &mut World| {
            world.run_system_once(sync_feedback).unwrap();
            world.get::<Node>(notice).unwrap().display != Display::None
        };
        assert!(!shown(&mut world));
        world
            .resource_mut::<EditFeedback>()
            .show("Board randomized · U to undo");
        assert!(shown(&mut world));
        world.resource_mut::<EditFeedback>().remaining = 0.0;
        assert!(!shown(&mut world));
    }

    #[test]
    fn fit_button_restores_camera_center_and_zoom() {
        let mut world = World::new();
        let mut view = crate::canvas_view::CanvasView::default();
        view.fit_scale = 2.5;
        world.insert_resource(view);
        world.insert_resource(Simulation::new(GolApp::new(8, 8)));
        world.add_observer(navigate);
        let camera = world.spawn((Camera2d, crate::shared::MainCamera)).id();
        world.get_mut::<Transform>(camera).unwrap().translation = Vec3::new(90.0, -40.0, 10.0);
        let fit = world.spawn(Action::FitBoard).id();
        world.trigger(Activate { entity: fit });
        assert_eq!(
            world.get::<Transform>(camera).unwrap().translation,
            Vec3::new(0.0, 0.0, 10.0)
        );
        let Projection::Orthographic(projection) = world.get::<Projection>(camera).unwrap() else {
            panic!("expected an orthographic camera");
        };
        assert_eq!(projection.scale, 2.5);
    }
    #[test]
    fn fixed_rates_map_to_simulation_limits_and_monotonic_rates() {
        assert_eq!(rate_to_ms(1.0), GolApp::tick_rate_bounds().1);
        assert_eq!(rate_to_ms(40.0), GolApp::tick_rate_bounds().0);
        for rate in 1..40 {
            assert!(rate_to_ms(rate as f32) >= rate_to_ms(rate as f32 + 1.0));
        }
    }

    #[test]
    fn a_step_of_hyperspeed_reads_as_a_power_of_two() {
        assert_eq!(hyper_text(0), "×2⁰");
        assert_eq!(hyper_text(16), "×2¹⁶");
        assert_eq!(hyper_text(59), "×2⁵⁹");
    }

    #[test]
    fn population_change_reads_as_a_signed_count_and_readouts_only_grow() {
        assert_eq!(change_text(None), "");
        assert_eq!(change_text(Some(0)), "±0");
        assert_eq!(change_text(Some(12)), "+12");
        assert_eq!(change_text(Some(-7)), "−7");

        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let readout = world
            .spawn((
                Node::default(),
                ComputedNode::default(),
                KeepWidest(Val::Auto),
            ))
            .id();
        let measure = |world: &mut World, width: f32| {
            world.get_mut::<ComputedNode>(readout).unwrap().size.x = width;
            world.run_system_once(keep_widest).unwrap();
            world.get::<Node>(readout).unwrap().min_width
        };
        assert_eq!(measure(&mut world, 30.2), px(31));
        // Fewer digits keep the widest size, so neighbours do not move back.
        assert_eq!(measure(&mut world, 20.0), px(31));
        assert_eq!(measure(&mut world, 40.0), px(40));
    }

    #[test]
    fn infinity_has_its_own_toggle_and_the_chevrons_stay_within_the_fixed_rates() {
        let mut app = GolApp::new(8, 8);
        app.set_tick_rate_ms(rate_to_ms(MAX_FIXED_RATE));
        step_speed(&mut app, 1);
        assert!(!app.is_max_speed());
        assert_eq!(fixed_rate(&app), MAX_FIXED_RATE);
        // Toggling ∞ off returns to the rate set before it.
        app.set_tick_rate_ms(100);
        toggle_max_speed(&mut app);
        assert!(app.is_max_speed());
        toggle_max_speed(&mut app);
        assert!(!app.is_max_speed());
        assert_eq!(app.tick_rate_ms(), 100);
        // Stepping down from ∞ returns to the fastest rate.
        toggle_max_speed(&mut app);
        step_speed(&mut app, 1);
        assert!(app.is_max_speed());
        step_speed(&mut app, -1);
        assert!(!app.is_max_speed());
        assert_eq!(fixed_rate(&app), MAX_FIXED_RATE);

        // The + and - keys still go through ∞, which has no key of its own.
        app.speed_up();
        assert!(app.is_max_speed());
        app.slow_down();
        assert_eq!(fixed_rate(&app), MAX_FIXED_RATE);
    }
}
