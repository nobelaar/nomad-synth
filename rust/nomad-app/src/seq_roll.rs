//! Sequencer window: a small piano-roll grid. Pure rules first (tested without
//! egui), then the floating window.

use egui::{Color32, Rect, Sense, Stroke, StrokeKind, vec2};
use nomad_core::clock::STEPS;
use nomad_core::engine::InstrumentId;
use nomad_core::sequencer::NONE;
use nomad_runtime::Command;
use nomad_runtime::mirror::SeqSnapshot;

use crate::model::{AppModel, InstrumentView};
use crate::seq_view::{ACCENT_VEL, NORMAL_VEL, note_name, playhead};
use crate::theme::{ACCENT, BG, GREEN, GREY, PLAYHEAD, TROUGH};
use crate::widgets::knob::claim_wheel;

/// Pitch rows shown (two octaves).
pub const ROWS: u8 = 24;
const MAX_BASE: i32 = 127 - (ROWS as i32 - 1);

fn chord(snap: &SeqSnapshot, step: usize) -> impl Iterator<Item = u8> + '_ {
    std::iter::once(snap.note[step]).chain(snap.extra[step].iter().copied().filter(|&n| n != NONE))
}

/// C-aligned lowest row that centers the pattern's notes; C3 when there are none.
pub fn auto_base(snap: &SeqSnapshot) -> u8 {
    let notes = (0..snap.on.len())
        .filter(|&s| snap.on[s] != 0)
        .flat_map(|s| chord(snap, s));
    let (lo, hi) = notes.fold((u8::MAX, u8::MIN), |(lo, hi), n| (lo.min(n), hi.max(n)));
    if lo > hi {
        return 48;
    }
    let (lo, hi) = (i32::from(lo), i32::from(hi));
    let rows = i32::from(ROWS);
    let centered = ((lo + hi) / 2 - 12).div_euclid(12) * 12;
    let from_c = lo / 12 * 12;
    // Centering can cut a note that does fit: then start at the lowest C, or at the
    // lowest note itself when even that cuts the top.
    let base = if lo >= centered && hi < centered + rows {
        centered
    } else if hi < from_c + rows {
        from_c
    } else if hi - lo < rows {
        lo
    } else {
        centered
    };
    base.clamp(0, MAX_BASE) as u8
}

/// `auto_base` moved `shift` octaves, kept inside MIDI range.
pub fn roll_base(snap: &SeqSnapshot, shift: i8) -> u8 {
    (i32::from(auto_base(snap)) + 12 * i32::from(shift)).clamp(0, MAX_BASE) as u8
}

/// Click on a cell: turn the step on with this root, remove the note if the
/// step already has it, or add it to the chord. `accent` only matters when the
/// click turns the step on.
pub fn cell_command(
    id: InstrumentId,
    snap: &SeqSnapshot,
    step: usize,
    note: u8,
    accent: bool,
) -> Command {
    let s = step as u8;
    if snap.on[step] == 0 {
        Command::SeqSetStep {
            id,
            step: s,
            on: true,
            note: Some(note),
            vel: Some(if accent { ACCENT_VEL } else { NORMAL_VEL }),
        }
    } else if chord(snap, step).any(|n| n == note) {
        Command::SeqRemoveNote { id, step: s, note }
    } else {
        Command::SeqAddNote { id, step: s, note }
    }
}

#[derive(Default)]
pub struct SeqRollState {
    pub open: bool,
    /// Octaves the grid is moved from its centered position.
    pub shift: i8,
}

/// `S` pressed with no modifiers while no text field wants the keyboard.
pub fn toggle_wanted(ctx: &egui::Context) -> bool {
    !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| i.key_pressed(egui::Key::S) && i.modifiers.is_none())
}

const CELL: egui::Vec2 = vec2(28.0, 14.0);
const KEYS_W: f32 = 36.0;
const RULER_H: f32 = 16.0;
const BLACK_PC: [u8; 5] = [1, 3, 6, 8, 10];

/// Column and note under `pos`, given the grid's top-left corner and its lowest note.
pub fn cell_at(pos: egui::Pos2, origin: egui::Pos2, base: u8) -> Option<(usize, u8)> {
    let (dx, dy) = (pos.x - origin.x - KEYS_W, pos.y - origin.y);
    if dx < 0.0 || dy < 0.0 {
        return None;
    }
    let (col, row) = ((dx / CELL.x) as usize, (dy / CELL.y) as u8);
    (col < STEPS && row < ROWS).then(|| (col, base + (ROWS - 1 - row)))
}

/// The floating sequencer window for `inst` (nothing when closed).
pub fn seq_roll_window(
    ctx: &egui::Context,
    st: &mut SeqRollState,
    inst: &InstrumentView,
    model: &mut AppModel,
) {
    if !st.open {
        return;
    }
    let id = inst.id;
    let mut snap = SeqSnapshot::default();
    inst.shared.seq_snapshot(&mut snap);
    let pos = playhead(inst, &snap);
    let base = roll_base(&snap, st.shift);
    let mut send = Vec::new();
    let mut open = st.open;
    egui::Window::new("SEQUENCER")
        .open(&mut open)
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("OCT+").clicked() {
                    st.shift += 1;
                }
                if ui.button("OCT-").clicked() {
                    st.shift -= 1;
                }
                ui.label(format!(
                    "{} to {}",
                    note_name(i32::from(base)),
                    note_name(i32::from(base + ROWS - 1))
                ));
                ui.add_space(12.0);
                let label = ui.label("SWING");
                let mut swing = snap.swing;
                let r = ui
                    .add(egui::Slider::new(&mut swing, 0.0..=0.6).show_value(false))
                    .labelled_by(label.id);
                if r.hovered() {
                    claim_wheel(ui);
                }
                if r.changed() {
                    send.push(Command::SeqSwing { id, swing });
                }
            });
            let size = vec2(
                KEYS_W + CELL.x * STEPS as f32,
                RULER_H + CELL.y * f32::from(ROWS),
            );
            let (area, resp) = ui.allocate_exact_size(size, Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "seq grid"));
            let p = ui.painter_at(area);
            let grid = Rect::from_min_max(area.min + vec2(0.0, RULER_H), area.max);
            for c in 0..STEPS {
                let x = grid.min.x + KEYS_W + CELL.x * c as f32;
                let live = c < usize::from(snap.length);
                let col = if live { GREY } else { TROUGH };
                p.text(
                    egui::pos2(x + CELL.x / 2.0, area.min.y + RULER_H / 2.0),
                    egui::Align2::CENTER_CENTER,
                    (c + 1).to_string(),
                    egui::FontId::proportional(9.0),
                    col,
                );
            }
            for r in 0..ROWS {
                let note = base + (ROWS - 1 - r);
                let y = grid.min.y + CELL.y * f32::from(r);
                let black = BLACK_PC.contains(&(note % 12));
                let key = Rect::from_min_size(egui::pos2(grid.min.x, y), vec2(KEYS_W, CELL.y));
                p.rect_filled(key, 0.0, if black { BG } else { Color32::from_gray(0xd8) });
                if note.is_multiple_of(12) {
                    p.text(
                        key.center(),
                        egui::Align2::CENTER_CENTER,
                        note_name(i32::from(note)),
                        egui::FontId::proportional(9.0),
                        BG,
                    );
                }
                for c in 0..STEPS {
                    let cell = Rect::from_min_size(
                        egui::pos2(grid.min.x + KEYS_W + CELL.x * c as f32, y),
                        CELL,
                    );
                    let live = c < usize::from(snap.length);
                    let lit =
                        snap.on[c] != 0 && (snap.note[c] == note || snap.extra[c].contains(&note));
                    let fill = match (lit, live, snap.vel[c] == ACCENT_VEL) {
                        (true, true, true) => ACCENT,
                        (true, true, false) => GREEN,
                        (true, false, _) => GREY,
                        _ if black => BG,
                        _ => TROUGH,
                    };
                    p.rect_filled(cell.shrink(0.5), 0.0, fill);
                }
            }
            if (0..STEPS as i32).contains(&pos) {
                let x = grid.min.x + KEYS_W + CELL.x * pos as f32;
                p.rect_stroke(
                    Rect::from_min_size(egui::pos2(x, area.min.y), vec2(CELL.x, size.y)),
                    0.0,
                    Stroke::new(2.0, PLAYHEAD),
                    StrokeKind::Inside,
                );
            }
            if resp.clicked()
                && let Some(p) = resp.interact_pointer_pos()
            {
                if p.y < grid.min.y {
                    let col = ((p.x - grid.min.x - KEYS_W) / CELL.x).floor();
                    if (0.0..STEPS as f32).contains(&col) {
                        send.push(Command::SeqLength {
                            id,
                            length: col as u8 + 1,
                        });
                    }
                } else if let Some((col, note)) = cell_at(p, grid.min, base) {
                    let accent = ui.input(|i| i.modifiers.shift);
                    send.push(cell_command(id, &snap, col, note, accent));
                }
            }
        });
    st.open = open;
    for c in send {
        model.send(c);
    }
}
