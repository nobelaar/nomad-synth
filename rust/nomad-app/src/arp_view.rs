//! Arpeggiator row of a synth: ARP, mode, octaves, division, gate and latch. It only
//! reads the mirror (`arp_snapshot`) and sends `Command::Arp`.

use egui::Slider;
use nomad_core::arp::{ArpMode, ArpSetting};
use nomad_runtime::Command;
use nomad_runtime::mirror::ArpSnapshot;

use crate::help::reg;
use crate::model::{AppModel, InstrumentView};
use crate::seq_view::{DIVS, div_index, flat};
use crate::theme::GREEN;
use crate::widgets::knob::claim_wheel;
use crate::widgets::selector::selector;

const OCTAVES: [&str; 4] = ["1", "2", "3", "4"];

pub fn mode_label(m: ArpMode) -> &'static str {
    match m {
        ArpMode::Up => "UP",
        ArpMode::Down => "DOWN",
        ArpMode::UpDown => "U-D",
        ArpMode::Random => "RND",
        ArpMode::AsPlayed => "ORD",
    }
}

pub fn arp_view_ui(ui: &mut egui::Ui, inst: &InstrumentView, model: &mut AppModel) {
    let id = inst.id;
    let mut a = ArpSnapshot::default();
    inst.shared.arp_snapshot(&mut a);
    let mut send = Vec::new();
    let mut set = |s: ArpSetting| send.push(Command::Arp { id, setting: s });
    ui.horizontal_wrapped(|ui| {
        if reg(flat(ui, "ARP", a.enabled, GREEN), "arp_toggle").clicked() {
            set(ArpSetting::Enabled(!a.enabled));
        }
        let labels = ArpMode::ALL.map(mode_label);
        let r = ui.scope(|ui| selector(ui, &labels, usize::from(a.mode).min(labels.len() - 1)));
        reg(r.response, "arp_mode");
        if let Some(i) = r.inner {
            set(ArpSetting::Mode(ArpMode::ALL[i]));
        }
        ui.add_space(12.0);
        ui.label("OCT");
        let cur = usize::from(a.octaves.clamp(1, 4)) - 1;
        let r = ui.scope(|ui| selector(ui, &OCTAVES, cur));
        reg(r.response, "arp_oct");
        if let Some(i) = r.inner {
            set(ArpSetting::Octaves(i as u8 + 1));
        }
        let labels = DIVS.map(|d| d.1);
        let r = ui.scope(|ui| selector(ui, &labels, div_index(a.division)));
        reg(r.response, "arp_div");
        if let Some(i) = r.inner {
            set(ArpSetting::Division(DIVS[i].0));
        }
        ui.add_space(12.0);
        let gate_label = reg(ui.label("GATE"), "arp_gate");
        let mut gate = (a.gate * 100.0).round();
        let r = ui
            .add(Slider::new(&mut gate, 5.0..=100.0).show_value(false))
            .labelled_by(gate_label.id);
        if r.hovered() {
            claim_wheel(ui);
        }
        if reg(r, "arp_gate").changed() {
            set(ArpSetting::Gate(gate / 100.0));
        }
        ui.add_space(12.0);
        if reg(flat(ui, "LATCH", a.latch, GREEN), "arp_latch").clicked() {
            set(ArpSetting::Latch(!a.latch));
        }
    });
    for c in send {
        model.send(c);
    }
}
