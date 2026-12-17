use truce::prelude::*;
use truce_gui::{IntoLayoutEditor, layout::dropdown};
use truce_gui_types::layout::{GridLayout, knob, widgets};

#[derive(ParamEnum)]
pub enum ArpOrder {
    Up,
    Down,
    #[name = "Up/Down"]
    UpDown,
    #[name = "Down/Up"]
    DownUp,
    #[name = "Up & Down"]
    UpAndDown,
    #[name = "Down & Up"]
    DownAndUp,
    Random,
    #[name = "Chord Repeat"]
    ChordRepeat,
}

#[derive(ParamEnum)]
pub enum ArpRate {
    #[name = "1/1"]
    Whole,
    #[name = "1/2"]
    Half,
    #[name = "1/4"]
    Quarter,
    #[name = "1/8"]
    Eighth,
    #[name = "1/16"]
    Sixteenth,
    #[name = "1/32"]
    ThirtySecond,
    #[name = "1/64"]
    SixtyFourth,
}

impl ArpRate {
    /// Length of one arpeggiator step, in quarter notes (host tempo is
    /// always quarter notes per minute, whatever the time signature).
    fn beats_per_step(self) -> f64 {
        match self {
            ArpRate::Whole => 4.0,
            ArpRate::Half => 2.0,
            ArpRate::Quarter => 1.0,
            ArpRate::Eighth => 0.5,
            ArpRate::Sixteenth => 0.25,
            ArpRate::ThirtySecond => 0.125,
            ArpRate::SixtyFourth => 0.0625,
        }
    }
}

#[derive(Params)]
pub struct HarpyxParams {
    #[param(name = "Rate", default = 3)]
    pub rate: EnumParam<ArpRate>,

    #[param(name = "Order")]
    pub order: EnumParam<ArpOrder>,

    #[param(
        name = "Velocity",
        unit = "%",
        range = "linear(0.0, 1.0)",
        default = 1.0,
        smooth = "none"
    )]
    pub velocity: FloatParam,

    #[param(
        name = "Note Length",
        unit = "%",
        range = "linear(0.01, 1.0)",
        default = 0.5,
        smooth = "none"
    )]
    pub note_length: FloatParam,

    #[param(name = "Repeats", range = "discrete(0, 16)", default = 0)]
    pub repeats: IntParam,

    #[param(name = "Delta", range = "discrete(-24, 24)", default = 0)]
    pub delta: IntParam,

    #[param(name = "Offsets", range = "discrete(0, 8)", default = 0)]
    pub offsets: IntParam,
}

use HarpyxParamsParamId as P;

#[derive(Default)]
pub struct Harpyx {}

const NUM_NOTES: usize = 128;

pub struct HarpyxDspState {
    /// Velocity of each key the player is holding (0 = not held).
    held: [u8; NUM_NOTES],
    /// Notes the arp cycles through: held keys plus their offset copies,
    /// sorted by pitch, one entry per pitch. Rebuilt from `held`, so a
    /// Delta/Offsets change can never leave stale entries behind.
    note_vels: Vec<(u8, u8)>,
    /// Notes this plugin has turned on and not yet turned off.
    sounding: [bool; NUM_NOTES],
    any_sounding: bool,
    /// Set by `reset` when notes were still on; released at the next block.
    flush_pending: bool,
    sample_rate: f64,
    rng: u32,
    abs_arp_pos: usize,
    repeat: u32,
    /// Samples elapsed since the last step boundary.
    time: usize,
    current_note: Option<usize>,
}

impl Default for HarpyxDspState {
    fn default() -> Self {
        HarpyxDspState {
            held: [0; NUM_NOTES],
            note_vels: Vec::with_capacity(NUM_NOTES),
            sounding: [false; NUM_NOTES],
            any_sounding: false,
            flush_pending: false,
            sample_rate: 44100.0,
            rng: 0x1234_5678,
            abs_arp_pos: 0,
            repeat: 0,
            time: 0,
            current_note: None,
        }
    }
}

/// Settings read once per block.
struct BlockSettings {
    order: ArpOrder,
    /// 0.0..=1.0 factor applied to incoming velocities.
    velocity: f32,
    repeats: u32,
    delta: i32,
    offsets: i32,
}

impl HarpyxDspState {
    fn next_random(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    fn rebuild_notes(&mut self, delta: i32, offsets: i32) {
        let mut table = [0u8; NUM_NOTES];
        for (key, &vel) in self.held.iter().enumerate() {
            if vel == 0 {
                continue;
            }
            for k in 0..=offsets {
                let note = key as i32 + delta * k;
                if (0..NUM_NOTES as i32).contains(&note) {
                    let slot = &mut table[note as usize];
                    *slot = (*slot).max(vel);
                }
            }
        }
        self.note_vels.clear();
        for (note, &vel) in table.iter().enumerate() {
            if vel > 0 {
                self.note_vels.push((note as u8, vel));
            }
        }
        if self.note_vels.is_empty() {
            self.abs_arp_pos = 0;
            self.repeat = 0;
        }
    }

    fn note_on(&mut self, out: &mut EventList, offset: usize, note: u8, velocity: u8) {
        // A MIDI NoteOn with velocity 0 means NoteOff, so Velocity 0%
        // mutes the arp instead of sending one.
        if velocity == 0 {
            return;
        }
        out.push(Event::new(
            offset as u32,
            EventBody::NoteOn {
                group: 0,
                channel: 0,
                note,
                velocity,
            },
        ));
        self.sounding[note as usize] = true;
        self.any_sounding = true;
    }

    fn release_all(&mut self, out: &mut EventList, offset: usize) {
        if !self.any_sounding {
            return;
        }
        for (note, sounding) in self.sounding.iter_mut().enumerate() {
            if *sounding {
                out.push(Event::new(
                    offset as u32,
                    EventBody::NoteOff {
                        group: 0,
                        channel: 0,
                        note: note as u8,
                        velocity: 0,
                    },
                ));
                *sounding = false;
            }
        }
        self.any_sounding = false;
    }

    fn absolute_arpeggio_length(&self, order: ArpOrder) -> usize {
        let len = self.note_vels.len();
        let abs_len = match order {
            ArpOrder::Up | ArpOrder::Down | ArpOrder::Random => len,
            ArpOrder::UpDown | ArpOrder::DownUp => (len * 2).saturating_sub(2),
            ArpOrder::UpAndDown | ArpOrder::DownAndUp => len * 2,
            ArpOrder::ChordRepeat => 1,
        };
        abs_len.max(1)
    }

    /// Index into `note_vels` for the current arp position.
    fn pick_note(&mut self, order: ArpOrder, abs_len: usize) -> usize {
        let len = self.note_vels.len();
        let pos = self.abs_arp_pos;
        if len <= 1 {
            return 0;
        }
        let idx = match order {
            ArpOrder::Up => pos,
            ArpOrder::Down => len - 1 - pos,
            ArpOrder::UpDown => {
                if pos < len {
                    pos
                } else {
                    abs_len - pos
                }
            }
            ArpOrder::DownUp => {
                if pos < len {
                    len - 1 - pos
                } else {
                    pos - len + 1
                }
            }
            ArpOrder::UpAndDown => {
                if pos < len {
                    pos
                } else {
                    abs_len - 1 - pos
                }
            }
            ArpOrder::DownAndUp => {
                if pos < len {
                    len - 1 - pos
                } else {
                    pos - len
                }
            }
            ArpOrder::Random => {
                let r = self.next_random() as usize % len;
                // Avoid playing the same note twice in a row.
                if self.current_note == Some(r) {
                    (r + 1) % len
                } else {
                    r
                }
            }
            ArpOrder::ChordRepeat => 0,
        };
        idx.min(len - 1)
    }

    fn scale_velocity(vel: u8, factor: f32) -> u8 {
        (f32::from(vel) * factor).round().clamp(0.0, 127.0) as u8
    }

    /// Start a new arp step at `offset`.
    fn step(&mut self, out: &mut EventList, offset: usize, s: &BlockSettings) {
        // Anything still ringing (e.g. Note Length 100%) ends here.
        self.release_all(out, offset);

        if self.note_vels.is_empty() {
            return;
        }
        if s.repeats > 0 && self.repeat >= s.repeats {
            return;
        }

        if s.order == ArpOrder::ChordRepeat {
            for i in 0..self.note_vels.len() {
                let (note, vel) = self.note_vels[i];
                self.note_on(out, offset, note, Self::scale_velocity(vel, s.velocity));
            }
            if s.repeats > 0 {
                self.repeat += 1;
            }
            return;
        }

        let abs_len = self.absolute_arpeggio_length(s.order);
        // The note list may have shrunk since the last step.
        self.abs_arp_pos %= abs_len;

        let idx = self.pick_note(s.order, abs_len);
        self.current_note = Some(idx);
        let (note, vel) = self.note_vels[idx];
        self.note_on(out, offset, note, Self::scale_velocity(vel, s.velocity));

        self.abs_arp_pos += 1;
        if self.abs_arp_pos >= abs_len {
            self.abs_arp_pos = 0;
            if s.repeats > 0 {
                self.repeat += 1;
            }
        }
    }
}

impl PluginLogic for Harpyx {
    type Params = HarpyxParams;
    type DspState = HarpyxDspState;

    fn bus_layouts() -> Vec<BusLayout> {
        vec![BusLayout::new()]
    }

    fn reset(state: &mut Self::DspState, _params: &Self::Params, config: &AudioConfig) {
        // `reset` can't emit MIDI, so keep the record of sounding notes;
        // `process` turns them off at the start of the next block instead
        // of leaving them hanging in the synth downstream.
        let (rng, sounding, any_sounding) = (state.rng, state.sounding, state.any_sounding);
        *state = HarpyxDspState::default();
        state.rng = rng;
        state.sounding = sounding;
        state.any_sounding = any_sounding;
        state.flush_pending = any_sounding;
        state.sample_rate = config.sample_rate;
    }

    fn process(
        state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer,
        events: &EventList,
        context: &mut ProcessContext,
    ) -> ProcessStatus {
        let out = &mut *context.output_events;
        let num_samples = buffer.num_samples();

        let tempo = if context.transport.tempo.is_finite() && context.transport.tempo > 0.0 {
            context.transport.tempo
        } else {
            120.0
        };
        let sample_rate = if context.sample_rate > 0.0 {
            context.sample_rate
        } else {
            state.sample_rate
        };

        // Samples per step and per gate (the part of the step the note sounds).
        let step_len = (sample_rate * 60.0 / tempo * params.rate.value().beats_per_step())
            .round()
            .max(1.0) as usize;
        let gate_len = ((step_len as f64 * f64::from(params.note_length.value())).round() as usize)
            .clamp(1, step_len);

        let settings = BlockSettings {
            order: params.order.value(),
            velocity: params.velocity.value().clamp(0.0, 1.0),
            repeats: params.repeats.value_i32().max(0) as u32,
            delta: params.delta.value_i32(),
            offsets: params.offsets.value_i32().max(0),
        };

        if state.flush_pending {
            state.release_all(out, 0);
            state.flush_pending = false;
        }

        // Picks up Delta/Offsets changes made since the last block. Only the
        // list of notes to play changes; notes already sounding stay in
        // `sounding` and get their note-off whatever Delta/Offsets became.
        state.rebuild_notes(settings.delta, settings.offsets);

        let mut input = events.iter().peekable();
        let mut i = 0usize;
        loop {
            // Apply incoming notes that land at or before this sample.
            while let Some(event) = input.next_if(|e| e.sample_offset as usize <= i) {
                match event.body {
                    EventBody::NoteOn { note, velocity, .. } if (note as usize) < NUM_NOTES => {
                        state.held[note as usize] = velocity.max(1);
                        state.rebuild_notes(settings.delta, settings.offsets);
                    }
                    EventBody::NoteOff { note, .. } if (note as usize) < NUM_NOTES => {
                        state.held[note as usize] = 0;
                        state.rebuild_notes(settings.delta, settings.offsets);
                        if state.note_vels.is_empty() {
                            state.release_all(out, i);
                        }
                    }
                    // All Sound Off / All Notes Off: many hosts send these on
                    // stop instead of individual note-offs.
                    EventBody::ControlChange { cc: 120 | 123, .. } => {
                        state.held = [0; NUM_NOTES];
                        state.rebuild_notes(settings.delta, settings.offsets);
                        state.release_all(out, i);
                    }
                    _ => {}
                }
            }

            let next_input = input
                .peek()
                .map_or(num_samples, |e| (e.sample_offset as usize).min(num_samples));
            let to_gate = if state.any_sounding {
                gate_len.saturating_sub(state.time)
            } else {
                usize::MAX
            };
            let to_step = step_len.saturating_sub(state.time);
            let boundary = i.saturating_add(to_gate.min(to_step));

            if next_input < boundary {
                if next_input >= num_samples {
                    state.time += num_samples - i;
                    break;
                }
                state.time += next_input - i;
                i = next_input;
                continue;
            }
            if boundary >= num_samples {
                state.time += num_samples - i;
                break;
            }

            state.time += boundary - i;
            i = boundary;

            if state.any_sounding && state.time >= gate_len {
                state.release_all(out, i);
            }
            if state.time >= step_len {
                state.time = 0;
                state.step(out, i, &settings);
            }
        }

        ProcessStatus::Normal
    }

    fn editor(params: Arc<HarpyxParams>) -> Box<dyn Editor> {
        GridLayout::build(vec![widgets(vec![
            dropdown(P::Rate, "Rate").at(0, 0).cols(2),
            dropdown(P::Order, "Order").at(2, 0).cols(3),
            knob(P::Velocity, "Velocity").at(0, 1),
            knob(P::NoteLength, "Note Length").at(1, 1),
            knob(P::Repeats, "Repeats").at(2, 1),
            knob(P::Delta, "Delta").at(3, 1),
            knob(P::Offsets, "Offsets").at(4, 1),
        ])])
        .with_title("hARPyX by tri99er")
        .with_cols(5)
        .into_editor(&params)
    }
}

truce::plugin! {
    logic: Harpyx,
    params: HarpyxParams,
}

// Installs the real-time allocation checker under `--features rt-paranoid`
// (a no-op otherwise). Wrap a driver run in `assert_no_audio_alloc` to
// fail a test if `process` ever allocates. See the audio-testing guide.
truce::enable_rt_paranoid!();
