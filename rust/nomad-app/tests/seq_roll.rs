use nomad_app::seq_roll::*;
use nomad_core::engine::InstrumentId;
use nomad_runtime::Command;
use nomad_runtime::mirror::SeqSnapshot;

const ID: InstrumentId = 1;

/// Empty pattern; `extra` must be NONE (255), not the Default zeros.
fn empty() -> SeqSnapshot {
    SeqSnapshot {
        length: 16,
        extra: [[255; 5]; 16],
        ..SeqSnapshot::default()
    }
}

fn with_step(step: usize, root: u8, extras: &[u8]) -> SeqSnapshot {
    let mut s = empty();
    s.on[step] = 1;
    s.note[step] = root;
    s.vel[step] = 100;
    for (i, &n) in extras.iter().enumerate() {
        s.extra[step][i] = n;
    }
    s
}

#[test]
fn auto_base_empty_is_48() {
    assert_eq!(auto_base(&empty()), 48);
}

#[test]
fn auto_base_centers_on_pattern() {
    assert_eq!(auto_base(&with_step(0, 60, &[])), 48);
    let mut s = with_step(0, 36, &[]);
    s.on[1] = 1;
    s.note[1] = 84;
    let b = auto_base(&s);
    assert!(b.is_multiple_of(12) && (48..=60).contains(&b), "{b}");
}

#[test]
fn roll_base_clamps_at_edges() {
    assert_eq!(roll_base(&with_step(0, 127, &[]), 5), 127 - (ROWS - 1));
    assert_eq!(roll_base(&with_step(0, 0, &[]), -5), 0);
}

#[test]
fn cell_on_empty_step_turns_it_on() {
    let c = cell_command(ID, &empty(), 3, 62, false);
    assert!(matches!(
        c,
        Command::SeqSetStep {
            step: 3,
            on: true,
            note: Some(62),
            vel: Some(100),
            ..
        }
    ));
    let c = cell_command(ID, &empty(), 3, 62, true);
    assert!(matches!(c, Command::SeqSetStep { vel: Some(127), .. }));
}

#[test]
fn cell_on_existing_note_removes_it() {
    let s = with_step(1, 60, &[64]);
    for n in [64, 60] {
        assert!(matches!(
            cell_command(ID, &s, 1, n, false),
            Command::SeqRemoveNote { step: 1, note, .. } if note == n
        ));
    }
}

#[test]
fn cell_on_free_note_adds_it() {
    let s = with_step(1, 60, &[64]);
    assert!(matches!(
        cell_command(ID, &s, 1, 67, false),
        Command::SeqAddNote {
            step: 1,
            note: 67,
            ..
        }
    ));
}

// ---- UI ----

use egui::{Event, Modifiers, PointerButton, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nomad_app::model::{AppModel, initial_views};
use nomad_app::theme;
use nomad_core::engine::Engine;
use nomad_runtime::{AudioCore, create};

const SR: f64 = 48000.0;

struct S {
    model: AppModel,
    core: AudioCore,
    roll: SeqRollState,
    text: String,
}

fn harness() -> Harness<'static, S> {
    let e = Engine::new(SR, 8);
    let views = initial_views(&e);
    let (core, ctl) = create(e, SR);
    let model = AppModel::new(ctl, SR, views);
    let mut h = Harness::builder()
        .with_size(Vec2::new(900.0, 600.0))
        .build_ui_state(
            |ui, s: &mut S| {
                theme::apply(ui.ctx());
                ui.add(egui::TextEdit::singleline(&mut s.text).hint_text("text"));
                if toggle_wanted(ui.ctx()) {
                    s.roll.open = !s.roll.open;
                }
                let inst = s.model.view(1).cloned().unwrap();
                seq_roll_window(ui.ctx(), &mut s.roll, &inst, &mut s.model);
            },
            S {
                model,
                core,
                roll: SeqRollState::default(),
                text: String::new(),
            },
        );
    pump(&mut h);
    h
}

fn pump(h: &mut Harness<'static, S>) {
    let mut out = vec![0.0f32; 512];
    h.state_mut().core.render_stereo(&mut out, 1);
    h.run_steps(3);
}

fn snap(h: &Harness<'static, S>) -> SeqSnapshot {
    let mut s = SeqSnapshot::default();
    h.state().model.view(1).unwrap().shared.seq_snapshot(&mut s);
    s
}

fn click_at(h: &mut Harness<'static, S>, pos: egui::Pos2) {
    h.event(Event::PointerMoved(pos));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    pump(h);
    pump(h); // the core applies the command on its next render
}

fn open(h: &mut Harness<'static, S>) {
    h.key_press(egui::Key::S);
    pump(h);
}

/// Center of the grid cell for (step, note) with the window at its current base.
fn cell_pos(h: &Harness<'static, S>, step: usize, note: u8) -> egui::Pos2 {
    let r = h.get_by_label("seq grid").rect();
    let base = roll_base(&snap(h), h.state().roll.shift);
    let row = f32::from(ROWS - 1 - (note - base));
    egui::pos2(
        r.min.x + 36.0 + 28.0 * (step as f32 + 0.5),
        r.min.y + 16.0 + 14.0 * (row + 0.5),
    )
}

#[test]
fn s_key_toggles_open() {
    let mut h = harness();
    assert!(!h.state().roll.open);
    open(&mut h);
    assert!(h.state().roll.open);
    open(&mut h);
    assert!(!h.state().roll.open);
}

#[test]
fn s_key_ignored_while_typing() {
    let mut h = harness();
    let field = h
        .get_by_role(egui::accesskit::Role::TextInput)
        .rect()
        .center();
    click_at(&mut h, field);
    open(&mut h);
    assert!(!h.state().roll.open);
}

#[test]
fn click_cell_adds_note_then_removes_it() {
    let mut h = harness();
    open(&mut h);
    let p = cell_pos(&h, 3, 60);
    click_at(&mut h, p);
    let s = snap(&h);
    assert_eq!((s.on[3], s.note[3]), (1, 60));
    click_at(&mut h, p);
    assert_eq!(snap(&h).on[3], 0);
}

#[test]
fn click_second_cell_makes_a_chord() {
    let mut h = harness();
    open(&mut h);
    for n in [60, 64] {
        let p = cell_pos(&h, 3, n);
        click_at(&mut h, p);
    }
    let s = snap(&h);
    assert_eq!((s.note[3], s.extra[3][0]), (60, 64));
}

#[test]
fn ruler_click_sets_length() {
    let mut h = harness();
    open(&mut h);
    let r = h.get_by_label("seq grid").rect();
    click_at(
        &mut h,
        egui::pos2(r.min.x + 36.0 + 28.0 * 7.5, r.min.y + 8.0),
    );
    assert_eq!(snap(&h).length, 8);
}

#[test]
fn octave_buttons_shift_range() {
    let mut h = harness();
    open(&mut h);
    h.get_by_label("OCT+").click();
    pump(&mut h);
    assert_eq!(h.state().roll.shift, 1);
    h.get_by_label("OCT-").click();
    h.get_by_label("OCT-").click();
    pump(&mut h);
    assert_eq!(h.state().roll.shift, -1);
}

#[test]
fn window_shows_every_note_when_span_fits() {
    // C2 (36) and A4 (69): 33 semitones apart does not fit, but 40 and 62 do.
    let mut s = with_step(0, 40, &[]);
    s.on[1] = 1;
    s.note[1] = 62;
    let b = auto_base(&s);
    assert!(
        b <= 40 && 62 < b + ROWS,
        "window {b}..{} hides a note",
        b + ROWS
    );
}
