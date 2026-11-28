use egui::{Event, Modifiers, PointerButton, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nomad_app::arp_view::*;
use nomad_app::help::help_for;
use nomad_app::model::{AppModel, initial_views};
use nomad_app::theme;
use nomad_core::arp::ArpMode;
use nomad_core::engine::{Engine, InstrumentId};
use nomad_runtime::mirror::ArpSnapshot;
use nomad_runtime::{AudioCore, create};

const SR: f64 = 48000.0;
const SYNTH: InstrumentId = 1;

struct S {
    model: AppModel,
    core: AudioCore,
}

fn harness() -> Harness<'static, S> {
    let e = Engine::new(SR, 8);
    let views = initial_views(&e);
    let (core, ctl) = create(e, SR);
    let model = AppModel::new(ctl, SR, views);
    let mut h = Harness::builder()
        .with_size(Vec2::new(900.0, 80.0))
        .build_ui_state(
            |ui, s: &mut S| {
                theme::apply(ui.ctx());
                let inst = s.model.view(SYNTH).cloned().unwrap();
                arp_view_ui(ui, &inst, &mut s.model);
            },
            S { model, core },
        );
    step(&mut h);
    h
}

fn step(h: &mut Harness<'static, S>) {
    let mut out = vec![0.0f32; 512];
    h.state_mut().core.render_stereo(&mut out, 1);
    h.run_steps(3);
}

fn snap(h: &Harness<'static, S>) -> ArpSnapshot {
    let mut a = ArpSnapshot::default();
    h.state()
        .model
        .view(SYNTH)
        .unwrap()
        .shared
        .arp_snapshot(&mut a);
    a
}

fn click(h: &mut Harness<'static, S>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(2);
    step(h);
}

#[test]
fn mode_labels_follow_the_mode_order() {
    assert_eq!(
        ArpMode::ALL.map(mode_label),
        ["UP", "DOWN", "U-D", "RND", "ORD"]
    );
}

#[test]
fn arp_button_toggles() {
    let mut h = harness();
    assert!(!snap(&h).enabled);
    click(&mut h, "ARP");
    assert!(snap(&h).enabled);
    click(&mut h, "ARP");
    assert!(!snap(&h).enabled);
}

#[test]
fn mode_octaves_division_and_latch_send_their_commands() {
    let mut h = harness();
    click(&mut h, "DOWN");
    assert_eq!(snap(&h).mode, ArpMode::Down.index());
    click(&mut h, "ORD");
    assert_eq!(snap(&h).mode, ArpMode::AsPlayed.index());
    click(&mut h, "3");
    assert_eq!(snap(&h).octaves, 3);
    click(&mut h, "1/2");
    assert_eq!(snap(&h).division, 2.0);
    click(&mut h, "LATCH");
    assert!(snap(&h).latch);
    click(&mut h, "LATCH");
    assert!(!snap(&h).latch);
}

#[test]
fn gate_slider_sends_gate() {
    let mut h = harness();
    let slider = h
        .query_all_by_label("GATE")
        .map(|n| n.rect())
        .max_by(|a, b| a.width().total_cmp(&b.width()))
        .unwrap();
    let pos = egui::pos2(slider.max.x - 2.0, slider.center().y);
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
    h.step();
    step(&mut h);
    assert!(snap(&h).gate > 0.9, "{}", snap(&h).gate);
}

#[test]
fn every_arp_help_key_has_text() {
    for k in [
        "arp_toggle",
        "arp_mode",
        "arp_oct",
        "arp_div",
        "arp_gate",
        "arp_latch",
    ] {
        assert!(help_for(k).is_some(), "{k}");
    }
}
