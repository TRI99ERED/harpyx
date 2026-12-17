//! Drives `Harpyx::process` block by block and checks the MIDI it emits.

use harpyx::{ArpOrder, ArpRate, Harpyx, HarpyxDspState, HarpyxParams};
use truce::prelude::*;

const SR: f64 = 48_000.0;
const BLOCK: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Out {
    On(u8, u8),
    Off(u8),
}

/// Runs `blocks` blocks at 120 BPM 4/4. `input` holds (absolute sample, event).
fn run(
    params: &HarpyxParams,
    state: &mut HarpyxDspState,
    input: &[(usize, EventBody)],
    blocks: usize,
    transport: TransportInfo,
) -> Vec<(usize, Out)> {
    let mut result = Vec::new();
    for b in 0..blocks {
        let start = b * BLOCK;
        let mut events = EventList::default();
        for (at, body) in input {
            if (start..start + BLOCK).contains(at) {
                events.push(Event::new((at - start) as u32, *body));
            }
        }
        let mut out = EventList::default();
        let inputs: [&[f32]; 0] = [];
        let mut outputs: [&mut [f32]; 0] = [];
        let mut buffer = AudioBuffer::from_slices_checked(&inputs, &mut outputs, BLOCK);
        let mut ctx = ProcessContext::new(&transport, SR, BLOCK, &mut out);
        Harpyx::process(state, params, &mut buffer, &events, &mut ctx);
        let mut evs: Vec<_> = out.iter().cloned().collect();
        evs.sort_by_key(|e| e.sample_offset);
        for e in evs {
            let at = start + e.sample_offset as usize;
            match e.body {
                EventBody::NoteOn { note, velocity, .. } => result.push((at, Out::On(note, velocity))),
                EventBody::NoteOff { note, .. } => result.push((at, Out::Off(note))),
                _ => {}
            }
        }
    }
    result
}

fn host() -> TransportInfo {
    TransportInfo {
        playing: true,
        tempo: 120.0,
        time_sig_num: 4,
        time_sig_den: 4,
        ..TransportInfo::default()
    }
}

fn on(note: u8, velocity: u8) -> EventBody {
    EventBody::NoteOn { group: 0, channel: 0, note, velocity }
}

fn off(note: u8) -> EventBody {
    EventBody::NoteOff { group: 0, channel: 0, note, velocity: 0 }
}

fn fresh() -> (HarpyxParams, HarpyxDspState) {
    let params = HarpyxParams::default();
    let mut state = HarpyxDspState::default();
    Harpyx::reset(&mut state, &params, &AudioConfig::new(SR, BLOCK));
    (params, state)
}

fn note_ons(out: &[(usize, Out)]) -> Vec<(usize, u8)> {
    out.iter()
        .filter_map(|&(t, o)| match o {
            Out::On(n, _) => Some((t, n)),
            Out::Off(_) => None,
        })
        .collect()
}

/// Every NoteOn must be closed before the same note starts again or by the end.
fn assert_balanced(out: &[(usize, Out)]) {
    let mut open = [false; 128];
    for &(t, o) in out {
        match o {
            Out::On(n, _) => {
                assert!(!open[n as usize], "note {n} re-triggered at {t} while still on");
                open[n as usize] = true;
            }
            Out::Off(n) => open[n as usize] = false,
        }
    }
    assert!(open.iter().all(|o| !o), "stuck notes at end: {out:?}");
}

#[test]
fn default_eighths_sorted_up_with_half_gate() {
    let (params, mut state) = fresh();
    // Keys pressed out of pitch order.
    let input = [(0, on(67, 100)), (0, on(60, 100)), (0, on(64, 100)), (100_000, off(60)), (100_000, off(64)), (100_000, off(67))];
    let out = run(&params, &mut state, &input, 220, host());

    let ons = note_ons(&out);
    let notes: Vec<u8> = ons.iter().map(|&(_, n)| n).collect();
    assert_eq!(&notes[..6], &[60, 64, 67, 60, 64, 67], "Up must follow pitch order");
    // 1/8 at 120 BPM, 48 kHz = 12000 samples.
    for w in ons.windows(2) {
        assert_eq!(w[1].0 - w[0].0, 12_000);
    }
    // 50% note length: the first note-off comes 6000 samples after its note-on.
    let first_off = out.iter().find(|(_, o)| matches!(o, Out::Off(_))).unwrap().0;
    assert_eq!(first_off - ons[0].0, 6_000);
    // Velocity 100% keeps the input velocity.
    assert!(out.iter().all(|(_, o)| !matches!(o, Out::On(_, v) if *v != 100)));
    assert_balanced(&out);
}

#[test]
fn rate_sixteenth_is_shorter_than_eighth() {
    let (params, mut state) = fresh();
    params.rate.set_value(ArpRate::Sixteenth);
    let input = [(0, on(60, 100)), (0, on(64, 100))];
    let ons = note_ons(&run(&params, &mut state, &input, 100, host()));
    assert_eq!(ons[1].0 - ons[0].0, 6_000);
}

#[test]
fn all_orders_cycle_correctly() {
    let cases = [
        (ArpOrder::Up, vec![60, 64, 67, 60, 64, 67]),
        (ArpOrder::Down, vec![67, 64, 60, 67, 64, 60]),
        (ArpOrder::UpDown, vec![60, 64, 67, 64, 60, 64]),
        (ArpOrder::DownUp, vec![67, 64, 60, 64, 67, 64]),
        (ArpOrder::UpAndDown, vec![60, 64, 67, 67, 64, 60]),
        (ArpOrder::DownAndUp, vec![67, 64, 60, 60, 64, 67]),
    ];
    for (order, expected) in cases {
        let (params, mut state) = fresh();
        params.order.set_value(order);
        let input = [(0, on(60, 90)), (0, on(64, 90)), (0, on(67, 90))];
        let out = run(&params, &mut state, &input, 160, host());
        let notes: Vec<u8> = note_ons(&out).iter().map(|&(_, n)| n).collect();
        assert_eq!(&notes[..6], &expected[..]);
    }
}

#[test]
fn random_stays_in_range_and_never_repeats() {
    let (params, mut state) = fresh();
    params.order.set_value(ArpOrder::Random);
    params.rate.set_value(ArpRate::SixtyFourth);
    let input = [(0, on(60, 90)), (0, on(64, 90)), (0, on(67, 90)), (20_000, on(72, 90))];
    let out = run(&params, &mut state, &input, 400, host());
    let notes: Vec<u8> = note_ons(&out).iter().map(|&(_, n)| n).collect();
    assert!(notes.len() > 50);
    assert!(notes.iter().all(|n| [60, 64, 67, 72].contains(n)));
    assert!(notes.windows(2).all(|w| w[0] != w[1]));
    assert!(notes.contains(&72));
}

#[test]
fn single_note_random_does_not_panic() {
    let (params, mut state) = fresh();
    params.order.set_value(ArpOrder::Random);
    let out = run(&params, &mut state, &[(0, on(60, 90))], 100, host());
    assert!(note_ons(&out).iter().all(|&(_, n)| n == 60));
}

#[test]
fn chord_repeat_releases_and_counts_once_per_chord() {
    let (params, mut state) = fresh();
    params.order.set_value(ArpOrder::ChordRepeat);
    params.repeats.set_value(2);
    let input = [(0, on(60, 90)), (0, on(64, 90)), (0, on(67, 90))];
    let out = run(&params, &mut state, &input, 200, host());
    // Two chords of three notes, all released.
    assert_eq!(note_ons(&out).len(), 6);
    assert_balanced(&out);
}

#[test]
fn repeats_limit_still_releases_last_note() {
    let (params, mut state) = fresh();
    params.repeats.set_value(1);
    let input = [(0, on(60, 90)), (0, on(64, 90))];
    let out = run(&params, &mut state, &input, 200, host());
    assert_eq!(note_ons(&out).len(), 2);
    assert_balanced(&out);
}

#[test]
fn releasing_keys_mid_arp_neither_panics_nor_hangs() {
    let (params, mut state) = fresh();
    params.order.set_value(ArpOrder::UpAndDown);
    let input = [
        (0, on(60, 90)), (0, on(62, 90)), (0, on(64, 90)), (0, on(65, 90)), (0, on(67, 90)),
        (50_000, off(67)), (50_000, off(65)), (50_000, off(64)),
        (80_000, off(60)), (80_000, off(62)),
    ];
    let out = run(&params, &mut state, &input, 250, host());
    assert!(note_ons(&out).iter().filter(|&&(t, _)| t > 50_000).all(|&(_, n)| n == 60 || n == 62));
    assert!(note_ons(&out).iter().all(|&(t, _)| t < 80_000));
    // The last sounding note is cut at the moment the last key goes up.
    assert_balanced(&out);
}

#[test]
fn negative_delta_and_offsets_with_range_clipping() {
    let (params, mut state) = fresh();
    params.delta.set_value(-12);
    params.offsets.set_value(8);
    // 30 - 12*k: only 30, 18, 6 are valid MIDI notes; no u8 overflow.
    let input = [(0, on(30, 90)), (100_000, off(30))];
    let out = run(&params, &mut state, &input, 220, host());
    let notes: Vec<u8> = note_ons(&out).iter().map(|&(_, n)| n).collect();
    assert_eq!(&notes[..3], &[6, 18, 30]);
    assert_balanced(&out);
}

#[test]
fn offsets_with_zero_delta_do_not_duplicate() {
    let (params, mut state) = fresh();
    params.offsets.set_value(4);
    let input = [(0, on(60, 90)), (0, on(64, 90))];
    let out = run(&params, &mut state, &input, 100, host());
    let notes: Vec<u8> = note_ons(&out).iter().map(|&(_, n)| n).collect();
    assert_eq!(&notes[..4], &[60, 64, 60, 64]);
}

#[test]
fn changing_offsets_while_held_leaves_nothing_behind() {
    let (params, mut state) = fresh();
    params.delta.set_value(12);
    params.offsets.set_value(2);
    let input = [(0, on(48, 90))];
    run(&params, &mut state, &input, 60, host());
    params.offsets.set_value(0);
    let out = run(&params, &mut state, &[(0, off(48))], 200, host());
    assert!(note_ons(&out).is_empty(), "arp kept running after release: {out:?}");
    assert_balanced(&out);
}

#[test]
fn velocity_is_scaled_and_note_length_100_is_legato() {
    let (params, mut state) = fresh();
    params.velocity.set_value(0.5);
    params.note_length.set_value(1.0);
    let input = [(0, on(60, 100)), (0, on(64, 127))];
    let out = run(&params, &mut state, &input, 100, host());
    let vels: Vec<u8> = out.iter().filter_map(|(_, o)| match o { Out::On(_, v) => Some(*v), _ => None }).collect();
    assert_eq!(&vels[..2], &[50, 64]);
    assert_balanced(&out[..out.len() - 1]);
}

#[test]
fn missing_transport_and_tempo_changes_do_not_panic() {
    let (params, mut state) = fresh();
    let input = [(0, on(60, 90)), (0, on(64, 90))];
    // VST3 with no process context: everything zero.
    run(&params, &mut state, &input, 50, TransportInfo::default());
    // Slow then very fast tempo: `time` is now past the new step length.
    let mut fast = host();
    fast.tempo = 999.0;
    params.rate.set_value(ArpRate::Whole);
    run(&params, &mut state, &[], 50, host());
    params.rate.set_value(ArpRate::SixtyFourth);
    let out = run(&params, &mut state, &[], 50, fast);
    assert!(!note_ons(&out).is_empty());
}

/// Transport stopped (no tempo from host), with Delta/Offsets twisted
/// mid-note and keys going up and down: the leak the C++ version had.
#[test]
fn stopped_playhead_param_twiddling_never_leaks() {
    let (params, mut state) = fresh();
    let stopped = TransportInfo { playing: false, ..TransportInfo::default() };
    params.rate.set_value(ArpRate::Sixteenth);
    params.note_length.set_value(1.0);
    let mut all = Vec::new();
    let settings = [(7, 3), (-5, 8), (0, 2), (12, 0), (-24, 1), (24, 8)];
    for (round, &(delta, offsets)) in settings.iter().enumerate() {
        let key = 40 + round as u8 * 3;
        all.extend(run(&params, &mut state, &[(10, on(key, 100)), (300, on(key + 4, 80))], 7, stopped));
        params.delta.set_value(delta);
        params.offsets.set_value(offsets);
        all.extend(run(&params, &mut state, &[], 9, stopped));
        all.extend(run(&params, &mut state, &[(0, off(key)), (5, off(key + 4))], 3, stopped));
    }
    assert!(!note_ons(&all).is_empty());
    assert_balanced(&all);
}

#[test]
fn all_notes_off_cc_stops_the_arp() {
    let (params, mut state) = fresh();
    let cc = EventBody::ControlChange { group: 0, channel: 0, cc: 123, value: 0 };
    let input = [(0, on(60, 90)), (0, on(64, 90)), (30_000, cc)];
    let out = run(&params, &mut state, &input, 200, host());
    assert!(note_ons(&out).iter().all(|&(t, _)| t < 30_000));
    assert_balanced(&out);
}

#[test]
fn reset_with_sounding_note_flushes_it_next_block() {
    let (params, mut state) = fresh();
    params.note_length.set_value(1.0);
    let mut out = run(&params, &mut state, &[(0, on(60, 90))], 30, host());
    Harpyx::reset(&mut state, &params, &AudioConfig::new(SR, BLOCK));
    out.extend(run(&params, &mut state, &[], 1, host()));
    assert_balanced(&out);
}

#[test]
fn zero_velocity_mutes_without_hanging() {
    let (params, mut state) = fresh();
    params.velocity.set_value(0.0);
    let input = [(0, on(60, 127)), (0, on(64, 127)), (50_000, off(60)), (50_000, off(64))];
    let out = run(&params, &mut state, &input, 150, host());
    assert!(out.is_empty(), "expected silence at 0% velocity: {out:?}");
}

#[test]
fn percent_params_display_as_percent() {
    use truce::params::Params;
    let params = HarpyxParams::default();
    let id = |name: &str| {
        params.param_infos().into_iter().find(|i| i.name == name).unwrap().id
    };
    assert_eq!(params.format_value(id("Velocity"), 1.0).as_deref(), Some("100%"));
    assert_eq!(params.format_value(id("Velocity"), 0.0).as_deref(), Some("0%"));
    assert_eq!(params.format_value(id("Note Length"), 0.5).as_deref(), Some("50%"));
}
