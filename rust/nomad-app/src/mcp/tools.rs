//! MCP tools: descriptors and the UI-thread dispatcher (grows task by task).

use std::time::{Duration, Instant};

use nomad_core::arp::{ArpMode, ArpSetting};
use nomad_core::drum_song::{parse_chain, slot_index};
use nomad_core::engine::InstrumentId;
use nomad_core::mirror::DrumSnapshot;
use std::sync::atomic::Ordering::Relaxed;

use nomad_core::engine::Kind;
use nomad_core::params::{DRUM_PARAMS, ParamSpec, SYNTH_PARAMS};
use nomad_runtime::Command;
use serde_json::{Value, json};

use crate::model::InstrumentView;
use crate::presets::{self, Origin, PresetKind};
use crate::synth_layout::{WidgetKind, widget_kind};
use crate::ui::NomadApp;

/// A note-off owed to `target` (the synth that got the note-on) at `due`.
pub struct PendingOff {
    pub due: Instant,
    pub note: u8,
    pub target: Option<InstrumentId>,
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
    })
}

pub fn descriptors() -> Vec<Value> {
    let id = json!({ "type": "integer", "description": "instrument id from get_state" });
    let kind = json!({ "type": "string", "enum": ["synth", "drums"] });
    let slot = json!({ "type": "string", "enum": ["A", "B", "C", "D", "E", "F", "G", "H"] });
    vec![
        tool(
            "get_state",
            "Whole-app snapshot: master, selected/target instrument, telemetry and every instrument.",
            json!({}),
            &[],
        ),
        tool(
            "get_instrument",
            "Full state of one instrument (params and sequence) as a preset JSON.",
            json!({ "id": { "type": "integer", "description": "instrument id from get_state" } }),
            &["id"],
        ),
        tool(
            "list_params",
            "Parameter names with range, default and unit for a kind of instrument. Synths include master_volume (change it with set_master). Drum params are listed for reference only: set_param cannot change them, use load_preset.",
            json!({ "kind": kind }),
            &["kind"],
        ),
        tool(
            "list_presets",
            "Preset names (factory and user) for a kind of instrument.",
            json!({ "kind": kind }),
            &["kind"],
        ),
        tool(
            "load_preset",
            "Load a preset (sound and pattern) by name into an instrument; names from list_presets.",
            json!({ "id": id, "name": { "type": "string" } }),
            &["id", "name"],
        ),
        tool(
            "save_preset",
            "Save an instrument as a user preset; the name is cleaned (letters, digits, space, _ and -; 40 chars). Returns the stored name. Without overwrite: true an existing user preset of that name is never replaced.",
            json!({ "id": id, "name": { "type": "string" }, "overwrite": { "type": "boolean", "default": false } }),
            &["id", "name"],
        ),
        tool("open_spiral", "Open the spiral tab.", json!({}), &[]),
        tool("close_spiral", "Close the spiral tab.", json!({}), &[]),
        tool(
            "add_instrument",
            "Add an instrument; it becomes the selection. Returns its id.",
            json!({ "kind": kind }),
            &["kind"],
        ),
        tool(
            "close_instrument",
            "Close an instrument.",
            json!({ "id": id }),
            &["id"],
        ),
        tool(
            "select_instrument",
            "Select an instrument.",
            json!({ "id": id }),
            &["id"],
        ),
        tool(
            "set_target",
            "Make a synth the target of the keyboard/MIDI notes.",
            json!({ "id": id }),
            &["id"],
        ),
        tool(
            "set_source",
            "Clock source of an instrument: another instrument's id, or null for its own clock.",
            json!({ "id": id, "source": { "type": ["integer", "null"] } }),
            &["id", "source"],
        ),
        tool(
            "set_param",
            "Set a synth parameter (see list_params); the value is clamped to its range.",
            json!({ "id": id, "name": { "type": "string" }, "value": { "type": "number" } }),
            &["id", "name", "value"],
        ),
        tool(
            "set_master",
            "Master volume.",
            json!({ "value": { "type": "number" } }),
            &["value"],
        ),
        tool(
            "set_level",
            "Mix level of an instrument (0..1).",
            json!({ "id": id, "value": { "type": "number" } }),
            &["id", "value"],
        ),
        tool(
            "set_mute",
            "Mute or unmute an instrument.",
            json!({ "id": id, "muted": { "type": "boolean" } }),
            &["id", "muted"],
        ),
        tool(
            "set_bpm",
            "Tempo of an instrument with its own clock.",
            json!({ "id": id, "bpm": { "type": "number" } }),
            &["id", "bpm"],
        ),
        tool(
            "play",
            "Start the clock (no-op if running).",
            json!({ "id": id }),
            &["id"],
        ),
        tool(
            "stop",
            "Stop the clock (no-op if stopped).",
            json!({ "id": id }),
            &["id"],
        ),
        tool(
            "note_on",
            "Play a note on the target synth; it is released after duration_ms. The release is a plain note-off for that MIDI note on that synth, so it can also release the same key if the user is holding it there.",
            json!({
                "note": { "type": "integer", "minimum": 0, "maximum": 127 },
                "velocity": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.8 },
                "duration_ms": { "type": "integer", "minimum": 1, "maximum": 10000, "default": 500 },
            }),
            &["note"],
        ),
        tool(
            "panic",
            "Full stop: silences every voice, stops every instrument's clock and disarms REC. To release just one note, wait for note_on's duration_ms.",
            json!({}),
            &[],
        ),
        tool(
            "drum_trigger",
            "Hit one drum track now.",
            json!({
                "id": id, "track": { "type": "integer", "minimum": 0, "maximum": 5 },
                "velocity": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.8 },
            }),
            &["id", "track"],
        ),
        tool(
            "seq_set_step",
            "Set a synth sequencer step on or off, optionally with its note and velocity.",
            json!({
                "id": id, "step": { "type": "integer", "minimum": 0, "maximum": 15 },
                "on": { "type": "boolean" },
                "note": { "type": "integer", "minimum": 0, "maximum": 127 },
                "vel": { "type": "integer", "minimum": 1, "maximum": 127 },
            }),
            &["id", "step", "on"],
        ),
        tool(
            "seq_clear",
            "Clear a synth sequencer.",
            json!({ "id": id }),
            &["id"],
        ),
        tool(
            "seq_enable",
            "Turn a synth's sequencer on or off (the SEQ button). Steps only play while it is on; get_state shows seq_enabled.",
            json!({ "id": id, "enabled": { "type": "boolean" } }),
            &["id", "enabled"],
        ),
        tool(
            "seq_set",
            "Synth sequencer settings; give at least one of length, gate, division, swing.",
            json!({
                "id": id, "length": { "type": "integer", "minimum": 1, "maximum": 16 },
                "gate": { "type": "number" }, "division": { "type": "number" },
                "swing": { "type": "number" },
            }),
            &["id"],
        ),
        tool(
            "arp_enable",
            "Turn a synth's arpeggiator on or off (the ARP button). Turning it on turns the sequencer off. While on, held keys are arpeggiated in time with the synth's clock (or its own tempo when stopped); get_state shows arp_enabled.",
            json!({ "id": id, "enabled": { "type": "boolean" } }),
            &["id", "enabled"],
        ),
        tool(
            "arp_config",
            "Synth arpeggiator settings; give at least one of mode, octaves, division, gate, latch.",
            json!({
                "id": id,
                "mode": { "type": "string", "enum": ["up", "down", "updown", "random", "asplayed"] },
                "octaves": { "type": "integer", "minimum": 1, "maximum": 4 },
                "division": { "type": "number" }, "gate": { "type": "number" },
                "latch": { "type": "boolean" },
            }),
            &["id"],
        ),
        tool(
            "drum_set_step",
            "Set a drum step level: 0 off, 1 normal, 2 accent. Pattern A by default.",
            json!({
                "id": id, "pattern": slot, "track": { "type": "integer", "minimum": 0, "maximum": 5 },
                "step": { "type": "integer", "minimum": 0, "maximum": 31 },
                "level": { "type": "integer", "minimum": 0, "maximum": 2 },
            }),
            &["id", "track", "step", "level"],
        ),
        tool(
            "drum_clear",
            "Clear a drum pattern (A by default).",
            json!({ "id": id, "pattern": slot }),
            &["id"],
        ),
        tool(
            "drum_pattern",
            "Set a drum pattern's length in 16ths, visual grouping (3 or 4) and per-track \
             loop lengths (0 = the pattern's). Omitted settings stay.",
            json!({
                "id": id, "pattern": slot,
                "length": { "type": "integer", "minimum": 1, "maximum": 32 },
                "group": { "type": "integer", "enum": [3, 4] },
                "track_lengths": {
                    "type": "array", "minItems": 6, "maxItems": 6,
                    "items": { "type": "integer", "minimum": 0, "maximum": 32 },
                },
            }),
            &["id", "pattern"],
        ),
        tool(
            "drum_chain",
            "Order drum patterns into a song, e.g. \"A*3 F B*4\", and switch the chain on or off.",
            json!({ "id": id, "chain": { "type": "string" }, "on": { "type": "boolean" } }),
            &["id"],
        ),
        tool(
            "drum_select",
            "Play a drum pattern: at once when stopped, else when the current one ends \
             (which switches the chain off).",
            json!({ "id": id, "pattern": slot }),
            &["id", "pattern"],
        ),
    ]
}

pub fn call(
    app: &mut NomadApp,
    offs: &mut Vec<PendingOff>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let empty = json!({});
    let args = if args.is_null() { &empty } else { args };
    match name {
        "get_state" => get_state(app),
        "get_instrument" => get_instrument(app, args),
        "list_params" => list_params(args),
        "list_presets" => list_presets(app, args),
        "add_instrument" => add_instrument(app, args),
        "load_preset" => load_preset(app, args),
        "save_preset" => save_preset(app, args),
        "open_spiral" => {
            app.open_spiral();
            Ok(json!({}))
        }
        "close_spiral" => {
            app.close_spiral();
            Ok(json!({}))
        }
        "close_instrument" => {
            let id = arg_id(app, args)?.id;
            app.model.close_instrument(id);
            Ok(json!({}))
        }
        "select_instrument" => {
            let id = arg_id(app, args)?.id;
            app.model.select(id);
            Ok(json!({}))
        }
        "set_target" => {
            let id = synth_id(app, args)?;
            app.model.set_target(id);
            Ok(json!({}))
        }
        "set_source" => set_source(app, args),
        "set_param" => set_param(app, args),
        "set_master" => {
            app.set_master(arg_f64(args, "value")?);
            Ok(json!({}))
        }
        "set_level" => {
            let id = arg_id(app, args)?.id;
            app.model.set_level(id, arg_f64(args, "value")?);
            Ok(json!({}))
        }
        "set_mute" => set_mute(app, args),
        "set_bpm" => {
            let id = arg_id(app, args)?.id;
            let bpm = arg_f64(args, "bpm")?;
            transport(app, id, |m| m.set_bpm(id, bpm))
        }
        "play" | "stop" => {
            let id = arg_id(app, args)?.id;
            let want = name == "play";
            transport(app, id, |m| {
                let running = m
                    .view(id)
                    .is_some_and(|v| v.shared.clock_running.load(Relaxed));
                running == want || m.toggle_play(id)
            })
        }
        "note_on" => note_on(app, offs, args),
        "panic" => {
            app.model.send(Command::Panic);
            offs.clear();
            Ok(json!({}))
        }
        "drum_trigger" => {
            let id = drums_id(app, args)?;
            let track = arg_int(args, "track", 0, 5)?;
            let velocity = opt_f64(args, "velocity", 0.8, 0.0, 1.0)?;
            app.model.send(Command::DrumTrigger {
                id,
                track,
                velocity,
            });
            Ok(json!({}))
        }
        "seq_set_step" => {
            let id = synth_id(app, args)?;
            let step = arg_int(args, "step", 0, 15)?;
            let on = args
                .get("on")
                .and_then(Value::as_bool)
                .ok_or("missing or invalid \"on\": must be true or false")?;
            let note = opt_int(args, "note", 0, 127)?;
            let vel = opt_int(args, "vel", 1, 127)?;
            app.model.send(Command::SeqSetStep {
                id,
                step,
                on,
                note,
                vel,
            });
            Ok(json!({}))
        }
        "seq_clear" => {
            let id = synth_id(app, args)?;
            app.model.send(Command::SeqClear(id));
            Ok(json!({}))
        }
        "seq_enable" => {
            let id = synth_id(app, args)?;
            let enabled = args
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("missing or invalid \"enabled\": must be true or false")?;
            app.model.send(Command::SeqEnabled { id, enabled });
            Ok(json!({}))
        }
        "seq_set" => seq_set(app, args),
        "arp_enable" => {
            let id = synth_id(app, args)?;
            let on = args
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("missing or invalid \"enabled\": must be true or false")?;
            app.model.send(Command::Arp {
                id,
                setting: ArpSetting::Enabled(on),
            });
            Ok(json!({}))
        }
        "arp_config" => arp_config(app, args),
        "drum_set_step" => {
            let id = drums_id(app, args)?;
            let slot = slot_arg(args)?.unwrap_or(0);
            let track = arg_int(args, "track", 0, 5)?;
            let step = arg_int(args, "step", 0, 31)?;
            let level = arg_int(args, "level", 0, 2)?;
            app.model.send(Command::DrumSetStep {
                id,
                slot,
                track,
                step,
                level,
            });
            Ok(json!({}))
        }
        "drum_clear" => {
            let id = drums_id(app, args)?;
            let slot = slot_arg(args)?.unwrap_or(0);
            app.model.send(Command::DrumClear { id, slot });
            Ok(json!({}))
        }
        "drum_pattern" => drum_pattern(app, args),
        "drum_chain" => drum_chain(app, args),
        "drum_select" => {
            let id = drums_id(app, args)?;
            let slot = slot_arg(args)?.ok_or("missing \"pattern\": a letter from A to H")?;
            app.model.send(Command::DrumSelect { id, slot });
            Ok(json!({}))
        }
        _ => Err(format!("unknown tool: {name}")),
    }
}

/// The optional `pattern` letter as a slot index.
fn slot_arg(args: &Value) -> Result<Option<u8>, String> {
    let Some(v) = args.get("pattern").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    v.as_str()
        .and_then(slot_index)
        .map(Some)
        .ok_or_else(|| "invalid \"pattern\": must be a letter from A to H".into())
}

fn drum_pattern(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let id = drums_id(app, args)?;
    let slot = slot_arg(args)?.ok_or("missing \"pattern\": a letter from A to H")?;
    let length = opt_int(args, "length", 1, 32)?;
    let group = opt_int(args, "group", 3, 4)?;
    let tracks = match args.get("track_lengths").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => {
            let bad = "invalid \"track_lengths\": six integers from 0 to 32";
            let list = v.as_array().filter(|a| a.len() == 6).ok_or(bad)?;
            let mut out = [0u8; 6];
            for (o, x) in out.iter_mut().zip(list) {
                *o = x.as_u64().filter(|&n| n <= 32).ok_or(bad)? as u8;
            }
            Some(out)
        }
    };
    let mut now = DrumSnapshot::default();
    arg_id(app, args)?.shared.drum_snapshot(&mut now);
    let p = now.song.patterns[usize::from(slot)];
    app.model.send(Command::DrumShape {
        id,
        slot,
        length: length.unwrap_or(p.length),
        track_len: tracks.unwrap_or(p.track_len),
        group: group.unwrap_or(p.group),
    });
    Ok(json!({}))
}

fn drum_chain(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let id = drums_id(app, args)?;
    // Both are read before anything is sent: a bad call changes nothing.
    let chain = match args.get("chain").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(parse_chain(v.as_str().ok_or("invalid \"chain\": text")?)?),
    };
    let on = match args.get("on").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(v.as_bool().ok_or("invalid \"on\": true or false")?),
    };
    if let Some(chain) = chain {
        app.model.send(Command::DrumChain { id, chain });
    }
    if let Some(on) = on {
        app.model.send(Command::DrumChainOn { id, on });
    }
    Ok(json!({}))
}

/// The live instance named by `args.id`; unknown or closing ones are "no instrument".
pub fn arg_id<'a>(app: &'a NomadApp, args: &Value) -> Result<&'a InstrumentView, String> {
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .ok_or("missing or invalid \"id\": expected an instrument id (integer) from get_state")?;
    u32::try_from(id)
        .ok()
        .and_then(|i| app.model.view(i))
        .filter(|v| !v.shared.closing.load(Relaxed))
        .ok_or_else(|| format!("no instrument with id {id}"))
}

fn arg_kind(args: &Value) -> Result<Kind, String> {
    match args.get("kind").and_then(Value::as_str) {
        Some("synth") => Ok(Kind::Synth),
        Some("drums") => Ok(Kind::Drums),
        _ => Err("missing or invalid \"kind\": must be \"synth\" or \"drums\"".into()),
    }
}

fn kind_str(k: Kind) -> &'static str {
    PresetKind::of(k).as_str()
}

fn get_state(app: &NomadApp) -> Result<Value, String> {
    let m = &app.model;
    let t = &app.telemetry;
    let instruments: Vec<Value> = m
        .instruments()
        .iter()
        .filter(|v| !v.shared.closing.load(Relaxed))
        .map(|v| {
            json!({
                "id": v.id, "kind": kind_str(v.kind), "name": v.name, "source": v.source,
                "bpm": v.shared.clock_bpm.get(), "running": v.shared.eff_running.load(Relaxed),
                "muted": m.muted(v.id), "level": v.shared.level.get(),
                "step": v.shared.step.load(Relaxed),
                "seq_enabled": (v.kind == Kind::Synth).then(|| v.shared.seq_enabled.load(Relaxed)),
                "arp_enabled": (v.kind == Kind::Synth).then(|| v.shared.arp_enabled.load(Relaxed)),
            })
        })
        .collect();
    Ok(json!({
        "master": app.master_value(),
        "selected": m.selected(),
        "target": m.target_synth(),
        "spiral_open": app.spiral.is_some(),
        "telemetry": {
            "peak": f32::from_bits(t.peak.load(Relaxed)),
            "voices": t.voices_total.load(Relaxed),
            "xruns": t.xruns.load(Relaxed),
            "dropped_commands": t.dropped_commands.load(Relaxed),
        },
        "instruments": instruments,
    }))
}

fn get_instrument(app: &NomadApp, args: &Value) -> Result<Value, String> {
    let v = arg_id(app, args)?;
    Ok(presets::capture(v, &v.name))
}

fn specs(list: &[ParamSpec]) -> Value {
    list.iter()
        .map(|s| json!({ "name": s.name, "lo": s.lo, "hi": s.hi, "default": s.default, "unit": s.unit }))
        .collect()
}

fn list_params(args: &Value) -> Result<Value, String> {
    Ok(match arg_kind(args)? {
        Kind::Synth => specs(&SYNTH_PARAMS),
        Kind::Drums => specs(&DRUM_PARAMS),
    })
}

fn list_presets(app: &NomadApp, args: &Value) -> Result<Value, String> {
    let kind = PresetKind::of(arg_kind(args)?);
    Ok(app
        .presets
        .list(kind)
        .into_iter()
        .map(|(name, o)| {
            json!({ "name": name, "origin": if o == Origin::Factory { "factory" } else { "user" } })
        })
        .collect())
}

fn arg_name(args: &Value) -> Result<&str, String> {
    args.get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| "missing or invalid \"name\": expected a non-empty string".into())
}

fn load_preset(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let v = arg_id(app, args)?.clone();
    let name = arg_name(args)?;
    let kind = PresetKind::of(v.kind);
    if app.presets.get(kind, name).is_err() {
        let names: Vec<String> = app.presets.list(kind).into_iter().map(|(n, _)| n).collect();
        return Err(format!(
            "no {} preset named {name:?}; valid names: {}",
            kind.as_str(),
            names.join(", ")
        ));
    }
    // load_preset reports failure only through the status bar.
    let prev = std::mem::take(&mut app.status);
    crate::transport::load_preset(app, &v, name);
    let failed = std::mem::replace(&mut app.status, prev);
    if failed.is_empty() {
        Ok(json!({}))
    } else {
        Err(failed)
    }
}

fn save_preset(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let v = arg_id(app, args)?.clone();
    if !app.presets.can_save() {
        return Err("no preset folder".into());
    }
    let name = arg_name(args)?;
    if presets::slug(name).is_empty() {
        return Err("invalid \"name\": needs at least one letter, digit, space, _ or -".into());
    }
    let overwrite = match args.get("overwrite") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("invalid \"overwrite\": must be true or false".into()),
    };
    let kind = PresetKind::of(v.kind);
    let clean = presets::slug(name).to_lowercase();
    if presets::factory(kind).iter().any(|p| {
        p["name"]
            .as_str()
            .is_some_and(|n| n.to_lowercase() == clean)
    }) {
        return Err("factory preset names are reserved; pick another name".into());
    }
    let slug = presets::slug(name);
    if !overwrite
        && app
            .presets
            .list(kind)
            .iter()
            .any(|(n, o)| *o == Origin::User && *n == slug)
    {
        return Err(format!(
            "a user preset named '{slug}' already exists; pass overwrite: true to replace it"
        ));
    }
    // The store cleans the name to a file-safe slug.
    let stored = app
        .presets
        .save(kind, name, &presets::capture(&v, ""))
        .map_err(|e| format!("could not save preset: {e}"))?;
    app.status = format!("PRESET guardado: {stored}");
    app.preset_names.insert(v.id, stored.clone());
    Ok(json!({ "saved": stored }))
}

fn arg_f64(args: &Value, key: &str) -> Result<f64, String> {
    args.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("missing or invalid \"{key}\": {key} must be a finite number"))
}

/// Id of a live synth; drums get a "not a synth" error.
fn synth_id(app: &NomadApp, args: &Value) -> Result<u32, String> {
    let v = arg_id(app, args)?;
    match v.kind {
        Kind::Synth => Ok(v.id),
        Kind::Drums => Err(format!("instrument {} is drums, not a synth", v.id)),
    }
}

/// Id of a live drum machine; synths get a "not drums" error.
fn drums_id(app: &NomadApp, args: &Value) -> Result<u32, String> {
    let v = arg_id(app, args)?;
    match v.kind {
        Kind::Drums => Ok(v.id),
        Kind::Synth => Err(format!("instrument {} is a synth, not drums", v.id)),
    }
}

fn int_in(args: &Value, key: &str, lo: u8, hi: u8) -> Result<Option<u8>, String> {
    let Some(v) = args.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    v.as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .filter(|n| (lo..=hi).contains(n))
        .map(Some)
        .ok_or_else(|| format!("invalid \"{key}\": must be an integer from {lo} to {hi}"))
}

fn arg_int(args: &Value, key: &str, lo: u8, hi: u8) -> Result<u8, String> {
    int_in(args, key, lo, hi)?
        .ok_or_else(|| format!("missing \"{key}\": an integer from {lo} to {hi}"))
}

fn opt_int(args: &Value, key: &str, lo: u8, hi: u8) -> Result<Option<u8>, String> {
    int_in(args, key, lo, hi)
}

/// Optional number in `lo..=hi`, `default` when absent.
fn opt_f64(args: &Value, key: &str, default: f64, lo: f64, hi: f64) -> Result<f64, String> {
    match args.get(key).filter(|v| !v.is_null()) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|n| (lo..=hi).contains(n))
            .ok_or_else(|| format!("invalid \"{key}\": must be a number from {lo} to {hi}")),
    }
}

fn note_on(app: &mut NomadApp, offs: &mut Vec<PendingOff>, args: &Value) -> Result<Value, String> {
    let note = arg_int(args, "note", 0, 127)?;
    let velocity = opt_f64(args, "velocity", 0.8, 0.0, 1.0)?;
    let ms = opt_f64(args, "duration_ms", 500.0, 1.0, 10000.0)?;
    let target = app
        .model
        .target_synth()
        .ok_or("no synth to play: add a synth first")?;
    app.model.send(Command::NoteOn {
        note,
        velocity: velocity as f32,
    });
    let due = Instant::now() + Duration::from_millis(ms as u64);
    // A retrigger replaces the pending off so the earlier one cannot cut it short.
    offs.retain(|o| !(o.note == note && o.target == Some(target)));
    offs.push(PendingOff {
        due,
        note,
        target: Some(target),
    });
    Ok(json!({}))
}

fn seq_set(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let id = synth_id(app, args)?;
    let length = opt_int(args, "length", 1, 16)?;
    let num = |k: &str| match args.get(k).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(_) => arg_f64(args, k).map(Some),
    };
    let (gate, division, swing) = (num("gate")?, num("division")?, num("swing")?);
    if length.is_none() && gate.is_none() && division.is_none() && swing.is_none() {
        return Err("give at least one of length, gate, division, swing".into());
    }
    if let Some(length) = length {
        app.model.send(Command::SeqLength { id, length });
    }
    if let Some(gate) = gate {
        app.model.send(Command::SeqGate { id, gate });
    }
    if let Some(division) = division {
        app.model.send(Command::SeqDivision { id, division });
    }
    if let Some(swing) = swing {
        app.model.send(Command::SeqSwing { id, swing });
    }
    Ok(json!({}))
}

fn arp_config(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let id = synth_id(app, args)?;
    let present = |k: &str| args.get(k).filter(|v| !v.is_null());
    let mode = match present("mode") {
        None => None,
        Some(v) => Some(match v.as_str() {
            Some("up") => ArpMode::Up,
            Some("down") => ArpMode::Down,
            Some("updown") => ArpMode::UpDown,
            Some("random") => ArpMode::Random,
            Some("asplayed") => ArpMode::AsPlayed,
            _ => return Err("invalid \"mode\": up, down, updown, random or asplayed".into()),
        }),
    };
    let octaves = opt_int(args, "octaves", 1, 4)?;
    let num = |k: &str| present(k).map(|_| arg_f64(args, k)).transpose();
    let (division, gate) = (num("division")?, num("gate")?);
    let latch = match present("latch") {
        None => None,
        Some(v) => Some(
            v.as_bool()
                .ok_or("invalid \"latch\": must be true or false")?,
        ),
    };
    if mode.is_none()
        && octaves.is_none()
        && division.is_none()
        && gate.is_none()
        && latch.is_none()
    {
        return Err("give at least one of mode, octaves, division, gate, latch".into());
    }
    let settings = [
        mode.map(ArpSetting::Mode),
        octaves.map(ArpSetting::Octaves),
        division.map(ArpSetting::Division),
        gate.map(ArpSetting::Gate),
        latch.map(ArpSetting::Latch),
    ];
    for setting in settings.into_iter().flatten() {
        app.model.send(Command::Arp { id, setting });
    }
    Ok(json!({}))
}

fn add_instrument(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let kind = arg_kind(args)?;
    let id = app
        .model
        .add_instrument(kind)
        .ok_or("instance limit reached")?;
    Ok(json!({ "id": id }))
}

fn set_source(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let id = arg_id(app, args)?.id;
    let src = match args.get("source") {
        Some(Value::Null) => None,
        Some(s) => Some(
            s.as_u64()
                .and_then(|s| u32::try_from(s).ok())
                .ok_or("invalid \"source\": expected an instrument id (integer) or null")?,
        ),
        None => return Err("missing \"source\": an instrument id (integer) or null".into()),
    };
    if app.model.set_source(id, src) {
        Ok(json!({}))
    } else {
        Err(format!(
            "invalid clock source for instrument {id}: the source must be another live instrument with its own clock, and an instrument that others follow cannot follow"
        ))
    }
}

fn set_param(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let id = synth_id(app, args)?;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or("missing or invalid \"name\": expected a parameter name (see list_params)")?;
    if name == "master_volume" {
        return Err("master_volume is not an instrument parameter: use set_master".into());
    }
    let Some((p, spec)) = SYNTH_PARAMS
        .iter()
        .enumerate()
        .find(|(_, s)| s.name == name)
    else {
        let valid: Vec<_> = SYNTH_PARAMS
            .iter()
            .map(|s| s.name)
            .filter(|n| *n != "master_volume")
            .collect();
        return Err(format!(
            "unknown parameter \"{name}\"; valid names: {}",
            valid.join(", ")
        ));
    };
    let mut value = spec.clamp(arg_f64(args, "value")?);
    // Same rule as the GUI selector, so what it highlights is what plays.
    if widget_kind(p) == WidgetKind::Selector {
        value = value.round();
    }
    app.model.send(Command::SetParam {
        id,
        param: p as u16,
        value,
    });
    Ok(json!({ "value": value }))
}

fn set_mute(app: &mut NomadApp, args: &Value) -> Result<Value, String> {
    let id = arg_id(app, args)?.id;
    let want = args
        .get("muted")
        .and_then(Value::as_bool)
        .ok_or("missing or invalid \"muted\": must be true or false")?;
    if app.model.muted(id) != want {
        app.model.toggle_mute(id);
    }
    Ok(json!({}))
}

/// Run a transport action; `false` means the instance follows another clock.
fn transport(
    app: &mut NomadApp,
    id: u32,
    f: impl FnOnce(&mut crate::model::AppModel) -> bool,
) -> Result<Value, String> {
    if let Some(m) = app.model.source_of(id) {
        return Err(format!(
            "instrument {id} follows instrument {m}'s clock; control {m} instead"
        ));
    }
    f(&mut app.model);
    Ok(json!({}))
}
