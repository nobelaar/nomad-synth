//! The Machine Drum's top bar: pattern slots, the edited pattern's shape, and the
//! chain that orders patterns into a song.

use egui::{DragValue, RichText, Stroke, Vec2};
use nomad_core::clock::STEPS;
use nomad_core::drum_song::{
    DRUM_STEPS, PATTERNS, Pattern, format_chain, parse_chain, slot_letter,
};
use nomad_core::params::INSTRUMENTS;
use nomad_runtime::Command;

use crate::drums_view::Ctx;
use crate::help::{reg, reg_rect};
use crate::theme::{ACCENT, GREEN, GREY, PLAYHEAD, TROUGH};
use crate::widgets::knob::claim_wheel;

/// What the view remembers about the bar.
pub(crate) struct SongBar {
    /// The pattern the grid shows and edits.
    pub(crate) edit: u8,
    /// The grid follows what plays, until a slot is picked by hand.
    follow: bool,
    pub(crate) page: u8,
    chain_text: String,
    /// Why the typed chain was rejected, and the chain that stayed.
    chain_error: Option<(String, String)>,
}

impl Default for SongBar {
    fn default() -> Self {
        SongBar {
            edit: 0,
            follow: true,
            page: 0,
            chain_text: String::new(),
            chain_error: None,
        }
    }
}

fn has_hits(p: &Pattern) -> bool {
    p.steps.iter().flatten().any(|&x| x > 0)
}

impl Ctx<'_> {
    fn edited(&self) -> Pattern {
        self.snap.song.patterns[usize::from(self.state.bar.edit)]
    }

    /// Before drawing: keep the edited slot and page on what plays.
    pub(crate) fn follow(&mut self, step: i32) {
        let (follow, playing) = (self.state.bar.follow, self.snap.play_slot);
        if follow {
            self.state.bar.edit = playing.min(PATTERNS as u8 - 1);
        }
        let length = usize::from(self.edited().length);
        if length <= STEPS {
            self.state.bar.page = 0;
        } else if follow && let Ok(k) = usize::try_from(step) {
            self.state.bar.page = (k / STEPS) as u8;
        }
    }

    /// Send only what the person changed: the rest of the snapshot may be a frame old.
    fn shape(&mut self, length: Option<u8>, track_len: Option<[u8; 6]>, group: Option<u8>) {
        self.send.push(Command::DrumShape {
            id: self.inst.id,
            slot: self.state.bar.edit,
            length,
            track_len,
            group,
        });
    }

    /// A track's own loop length; `=` follows the pattern.
    pub(crate) fn track_length(&mut self, ui: &mut egui::Ui, t: usize) {
        let p = self.edited();
        let mut n = p.track_len[t].min(p.length);
        let r = ui.add(
            DragValue::new(&mut n)
                .range(0..=p.length)
                // A loop longer than the pattern is kept for when it grows again.
                .clamp_existing_to_range(false)
                .custom_formatter(|n, _| match n as u8 {
                    0 => "=".into(),
                    n => n.to_string(),
                }),
        );
        let name = format!("largo {}", INSTRUMENTS[t]);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, &name));
        if r.hovered() {
            claim_wheel(ui);
        }
        if reg(r, "drum_track_length").changed() {
            let mut lens = p.track_len;
            lens[t] = n;
            self.shape(None, Some(lens), None);
        }
    }

    fn slot_button(&mut self, ui: &mut egui::Ui, slot: u8) {
        let letter = slot_letter(slot).to_string();
        let playing = slot == self.snap.play_slot;
        let color = if playing { TROUGH } else { GREY };
        let fill = if playing { GREEN } else { TROUGH };
        let border = if slot == self.state.bar.edit {
            PLAYHEAD
        } else if self.snap.queued == Some(slot) {
            ACCENT
        } else {
            fill
        };
        let r = ui.add(
            egui::Button::new(RichText::new(&letter).color(color))
                .fill(fill)
                .stroke(Stroke::new(2.0, border))
                .min_size(Vec2::new(24.0, 20.0)),
        );
        let name = format!("patrón {letter}");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if reg(r, "drum_slots").clicked() {
            self.state.bar.edit = slot;
            self.state.bar.follow = false;
            if !ui.input(|i| i.modifiers.shift) {
                self.send.push(Command::DrumSelect {
                    id: self.inst.id,
                    slot,
                });
            }
        }
    }

    fn pattern_row(&mut self, ui: &mut egui::Ui) {
        ui.label("PATRÓN");
        for slot in 0..PATTERNS as u8 {
            self.slot_button(ui, slot);
        }
        ui.add_space(8.0);
        let p = self.edited();
        let label = ui.label("LARGO");
        let mut length = p.length;
        let r = ui
            .add(DragValue::new(&mut length).range(1..=DRUM_STEPS as u8))
            .labelled_by(label.id);
        if r.hovered() {
            claim_wheel(ui);
        }
        if reg(r, "drum_length").changed() {
            self.shape(Some(length), None, None);
        }
        let group = egui::Button::new(format!("GRUPO {}", p.group)).fill(TROUGH);
        if reg(ui.add(group), "drum_group").clicked() {
            self.shape(None, None, Some(if p.group == 4 { 3 } else { 4 }));
        }
        let edit = self.state.bar.edit;
        let free = (0..PATTERNS as u8)
            .find(|&s| s != edit && !has_hits(&self.snap.song.patterns[usize::from(s)]));
        let dup = egui::Button::new("DUPLICAR").fill(TROUGH);
        if reg(ui.add_enabled(free.is_some(), dup), "drum_dup").clicked()
            && let Some(to) = free
        {
            self.send.push(Command::DrumCopy {
                id: self.inst.id,
                from: edit,
                to,
            });
            self.state.bar.edit = to;
            self.state.bar.follow = false;
        }
        if ui.add(egui::Button::new("CLEAR").fill(TROUGH)).clicked() {
            self.send.push(Command::DrumClear {
                id: self.inst.id,
                slot: edit,
            });
        }
    }

    fn chain_row(&mut self, ui: &mut egui::Ui) {
        let mut on = self.snap.song.chain_on;
        if reg(ui.checkbox(&mut on, "CADENA"), "drum_chain").changed() {
            self.send.push(Command::DrumChainOn {
                id: self.inst.id,
                on,
            });
            self.state.bar.follow |= on;
        }
        let current = format_chain(&self.snap.song.chain);
        let id = ui.scope_id().with(("drum-chain", self.inst.id));
        let bar = &mut self.state.bar;
        // A rejected line stays to be fixed, until the chain changes elsewhere.
        if bar.chain_error.as_ref().is_some_and(|(_, c)| *c != current) {
            bar.chain_error = None;
        }
        if !ui.memory(|m| m.has_focus(id)) && bar.chain_error.is_none() {
            bar.chain_text.clone_from(&current);
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut bar.chain_text)
                .id(id)
                .hint_text("A*3 F B*4")
                .desired_width(260.0),
        );
        let r = reg(r, "drum_chain");
        if r.lost_focus() && bar.chain_text == current {
            bar.chain_error = None;
        } else if r.lost_focus() {
            match parse_chain(&bar.chain_text) {
                Ok(chain) => {
                    bar.chain_error = None;
                    self.send.push(Command::DrumChain {
                        id: self.inst.id,
                        chain,
                    });
                }
                Err(e) => bar.chain_error = Some((e, current.clone())),
            }
        }
        if let Some((e, _)) = &bar.chain_error {
            ui.label(RichText::new(e).color(ACCENT));
        }
    }

    fn page_buttons(&mut self, ui: &mut egui::Ui) {
        if usize::from(self.edited().length) <= STEPS {
            return;
        }
        for (page, text) in [(0, "1-16"), (1, "17-32")] {
            let on = self.state.bar.page == page;
            let color = if on { GREEN } else { GREY };
            let b = egui::Button::new(RichText::new(text).color(color)).fill(TROUGH);
            if reg(ui.add(b), "drum_pages").clicked() {
                self.state.bar.page = page;
                self.state.bar.follow = false;
            }
        }
    }

    /// Both rows of the bar; `swing` draws the swing knob beside them.
    pub(crate) fn song_bar(
        &mut self,
        ui: &mut egui::Ui,
        swing: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let top = ui.horizontal(|ui| {
            swing(self, ui);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| self.pattern_row(ui));
                ui.horizontal(|ui| {
                    self.chain_row(ui);
                    self.page_buttons(ui);
                });
            });
        });
        reg_rect(ui.ctx(), top.response.rect, "drum_transport");
    }
}
