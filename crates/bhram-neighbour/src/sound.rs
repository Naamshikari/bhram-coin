//! The melody: is the other phone within earshot, and how far? Beside UWB
//! and the compared number a third hint. It warns and never blocks.
//!
//! Both phones play a melody made from the secret of this one exchange,
//! and each hears both. Each measures the time between the two in its own
//! recording; the difference of the two times is the sound's way there
//! and back. No common clock is needed and slow software does no harm.
//!
//! **What it cannot do:** two cheats with microphone, radio and
//! loudspeaker beside the two phones relay the sound itself and both
//! victims look near. A partner may also lie about what he measured. See
//! docs/NEIGHBOUR.md, section 8.
//!
//! Nothing about a loudspeaker or a voice is measured, kept or sent.

use bhram_core::hash::tagged_hash;
use std::f64::consts::TAU;

/// Samples a second, on both phones.
pub const RATE: u32 = 48_000;
const NOTES: u32 = 40;
/// Pitches in a phone's band, 200 Hz apart.
const PITCHES: u64 = 16;
const STEP_HZ: f64 = 200.0;
/// Shortest note, and how many lengths there are, in milliseconds.
const SHORTEST_MS: u64 = 6;
const LENGTHS: u64 = 8;
/// The answer starts this long after the end of the first melody.
pub const PAUSE_MS: u32 = 150;
/// Longest recording that is looked at, about five seconds.
pub const LONGEST: usize = 1 << 18;
/// How well a recording has to fit, 1 is perfect. A strange melody stays
/// below 0.25 in the tests.
const MATCH: f64 = 0.35;
/// The first arrival counts, not the loudest: that may be an echo.
const FIRST: f64 = 0.6;
const ECHO_MS: usize = 25;
const SOUND_M_PER_S: f64 = 343.0;
/// Farther than this is a warning.
pub const NEAR_M: f64 = 2.0;
/// Loudspeaker and microphone of a phone are apart, and air is not always
/// at 20 degrees. More below zero than this does not add up.
const SLACK_M: f64 = 0.5;

/// Who plays: the receiver of the money asks, the giver answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Voice {
    Asks,
    Answers,
}
impl Voice {
    fn other(self) -> Self {
        match self {
            Self::Asks => Self::Answers,
            Self::Answers => Self::Asks,
        }
    }
    fn lowest_hz(self) -> f64 {
        match self {
            Self::Asks => 2_000.0,
            Self::Answers => 5_500.0,
        }
    }
    fn highest_hz(self) -> f64 {
        self.lowest_hz() + STEP_HZ * 15.0
    }
}

fn number(what: &str, key: &[u8; 32], voice: u8, i: u32) -> u64 {
    let [a, b, c, d, e, f, g, h, ..] = tagged_hash(what, &[key, &[voice], &i.to_le_bytes()]);
    u64::from_le_bytes([a, b, c, d, e, f, g, h])
}

/// What the loudspeaker plays, values from -1 to 1. `key`: secret of this
/// exchange, for this use only, never used twice.
pub fn melody(key: &[u8; 32], voice: Voice) -> Vec<f32> {
    let mut out = Vec::new();
    let mut phase = 0.0f64;
    for i in 0..NOTES {
        // The same beat for both, the pitches are each one's own.
        let ms = SHORTEST_MS + number("sound-beat", key, 0, i) % LENGTHS;
        let pitch = number("sound-pitch", key, voice as u8, i) % PITCHES;
        let hz = voice.lowest_hz() + STEP_HZ * pitch as f64;
        let len = ms * u64::from(RATE) / 1_000;
        // One millisecond up and down, so that it does not click.
        let ramp = f64::from(RATE) / 1_000.0;
        for n in 0..len {
            let edge = (n.min(len - n) as f64 / ramp).min(1.0);
            out.push((edge * phase.sin()) as f32);
            phase = (phase + TAU * hz / f64::from(RATE)) % TAU;
        }
    }
    out
}

/// This phone's own recording of both melodies. How many samples after
/// the first melody (asks) came the second (answers)? `None`: one of them
/// was not heard.
pub fn listen(recording: &[f32], key: &[u8; 32], me: Voice) -> Option<f64> {
    if recording.len() > LONGEST || recording.iter().any(|s| !s.is_finite()) {
        return None;
    }
    let find = |v| arrival(recording, &melody(key, v), v);
    let (mine, theirs) = (find(me)?, find(me.other())?);
    Some(match me {
        Voice::Asks => theirs - mine,
        Voice::Answers => mine - theirs,
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Heard {
    /// Within [`NEAR_M`], if both phones are honest and nobody relays.
    Near,
    Farther {
        metres: f64,
    },
    /// The two measurements contradict each other.
    Odd,
    /// By one of the two, or by neither. Often just noise.
    NotHeard,
}
/// `asker` and `answerer`: what [`listen`] said on each phone, exchanged
/// through the sealed session.
pub fn judge(asker: Option<f64>, answerer: Option<f64>) -> Heard {
    let (Some(a), Some(b)) = (asker, answerer) else {
        return Heard::NotHeard;
    };
    let metres = (a - b) / f64::from(RATE) * SOUND_M_PER_S / 2.0;
    if !metres.is_finite() || metres < -SLACK_M {
        Heard::Odd
    } else if metres <= NEAR_M {
        Heard::Near
    } else {
        Heard::Farther { metres }
    }
}

/// Where the melody starts in the recording: every place is compared, by
/// way of the frequencies, which is the quick way to do it.
fn arrival(recording: &[f32], tune: &[f32], voice: Voice) -> Option<f64> {
    let places = recording.len().checked_sub(tune.len())?;
    let size = recording.len().next_power_of_two();
    let load = |s: &[f32]| {
        let mut v: Vec<Wave> = s.iter().map(|x| (f64::from(*x), 0.0)).collect();
        v.resize(size, (0.0, 0.0));
        turn(&mut v, false);
        v
    };
    let (mut heard, tune_waves) = (load(recording), load(tune));
    // Only this voice's band: talk and traffic do not count.
    let hz = |i: usize| i.min(size - i) as f64 * f64::from(RATE) / size as f64;
    for (i, w) in heard.iter_mut().enumerate() {
        if hz(i) < voice.lowest_hz() - STEP_HZ || hz(i) > voice.highest_hz() + STEP_HZ {
            *w = (0.0, 0.0);
        }
    }
    let mut fit: Vec<Wave> = heard
        .iter()
        .zip(&tune_waves)
        .map(|((a, b), (c, d))| (a * c + b * d, b * c - a * d))
        .collect();
    turn(&mut heard, true);
    turn(&mut fit, true);

    let mut before = vec![0.0f64];
    let mut sum = 0.0;
    for (x, _) in &heard {
        sum += x * x;
        before.push(sum);
    }
    let own: f64 = tune.iter().map(|x| f64::from(*x) * f64::from(*x)).sum();
    // Silence fits nothing.
    let floor = sum / size as f64 * tune.len() as f64 * 1e-3 + 1e-12;
    let score = |p: usize| -> f64 {
        let energy = before.get(p + tune.len()).zip(before.get(p));
        let energy = energy.map_or(0.0, |(a, b)| a - b).max(floor);
        fit.get(p).map_or(0.0, |(x, _)| x.abs()) / (energy * own).sqrt()
    };
    let (best, top) = (0..=places)
        .map(|p| (p, score(p)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if top < MATCH {
        return None;
    }
    let echo = ECHO_MS * RATE as usize / 1_000;
    (best.saturating_sub(echo)..=best)
        .find(|p| score(*p) >= FIRST * top)
        .map(|first| peak(&score, first, best))
}
/// Climbs from the first good place to the top of its little hill.
fn peak(score: &impl Fn(usize) -> f64, first: usize, last: usize) -> f64 {
    let mut p = first;
    while p < last && score(p + 1) > score(p) {
        p += 1;
    }
    p as f64
}

type Wave = (f64, f64);
/// Fourier transform in place; the length is a power of two.
fn turn(v: &mut [Wave], back: bool) {
    let n = v.len();
    if n < 2 {
        return;
    }
    let shift = usize::BITS - n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> shift;
        if i < j {
            v.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let circle = if back { TAU } else { -TAU };
        let angle = circle / (2 * half) as f64;
        let steps: Vec<Wave> = (0..half)
            .map(|k| (angle * k as f64).sin_cos())
            .map(|(s, c)| (c, s))
            .collect();
        for block in v.chunks_exact_mut(2 * half) {
            let (low, high) = block.split_at_mut(half);
            for ((a, b), (c, s)) in low.iter_mut().zip(high).zip(&steps) {
                let t = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                *b = (a.0 - t.0, a.1 - t.1);
                *a = (a.0 + t.0, a.1 + t.1);
            }
        }
        half *= 2;
    }
    if back {
        for w in v {
            *w = (w.0 / n as f64, w.1 / n as f64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    /// Sound in a room: what arrives when, how loud.
    struct Room {
        tape: Vec<f32>,
        random: u64,
    }
    impl Room {
        fn new(seed: u64) -> Self {
            Self {
                tape: vec![0.0; 100_000],
                random: seed | 1,
            }
        }
        fn hear(&mut self, s: &[f32], at: f64, loud: f32) -> &mut Self {
            // Between two samples: a mix of both.
            let (whole, part) = (at.floor() as usize, at.fract() as f32);
            for (i, x) in s.iter().enumerate() {
                self.tape[whole + i] += x * loud * (1.0 - part);
                self.tape[whole + i + 1] += x * loud * part;
            }
            self
        }
        fn noise(&mut self, loud: f32) -> &mut Self {
            for x in &mut self.tape {
                self.random ^= self.random << 13;
                self.random ^= self.random >> 7;
                self.random ^= self.random << 17;
                *x += loud * ((self.random % 20_001) as f32 / 10_000.0 - 1.0);
            }
            self
        }
    }
    fn samples(metres: f64) -> f64 {
        metres / SOUND_M_PER_S * f64::from(RATE)
    }
    /// Two honest phones, `metres` apart; what each measures.
    fn pair(metres: f64, noise: f32, loud: f32, seed: u64) -> (Option<f64>, Option<f64>) {
        let (ask, answer) = (melody(&KEY, Voice::Asks), melody(&KEY, Voice::Answers));
        // The answer comes when the software is ready: any time.
        let (start, late) = (3_000.0, 40_000.0 + (seed % 700) as f64);
        let way = samples(metres);
        let mut a = Room::new(seed + 1);
        a.hear(&ask, start, 0.8)
            .hear(&answer, start + late + way, loud);
        // An echo that is louder than the straight way.
        a.hear(&answer, start + late + way + 300.0, loud * 1.2)
            .noise(noise);
        // The other clock starts elsewhere.
        let mut b = Room::new(seed + 2);
        b.hear(&ask, 9_000.0, loud)
            .hear(&answer, 9_000.0 + late - way, 0.8);
        b.hear(&ask, 9_300.0, loud * 1.2).noise(noise);
        (
            listen(&a.tape, &KEY, Voice::Asks),
            listen(&b.tape, &KEY, Voice::Answers),
        )
    }
    fn metres(h: Heard) -> f64 {
        match h {
            Heard::Farther { metres } => metres,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn near_is_near_and_far_is_far() {
        for seed in 0..4 {
            for m in [0.1, 0.5, 1.5] {
                let (a, b) = pair(m, 0.05, 0.2, seed);
                assert_eq!(judge(a, b), Heard::Near, "{m} m, {a:?} {b:?}");
            }
            for m in [3.0, 8.0] {
                let (a, b) = pair(m, 0.05, 0.2, seed);
                let got = metres(judge(a, b));
                assert!((got - m).abs() < 0.4, "{m} m measured as {got}");
            }
        }
    }

    #[test]
    fn noise_alone_or_a_strange_melody_is_not_heard() {
        assert_eq!(pair(0.5, 1.0, 0.004, 1), (None, None));
        assert_eq!(judge(None, Some(1.0)), Heard::NotHeard);
        for strange in 0..12u8 {
            let other = [strange + 20; 32];
            let mut r = Room::new(5);
            r.hear(&melody(&other, Voice::Asks), 3_000.0, 0.5)
                .hear(&melody(&other, Voice::Answers), 40_000.0, 0.5)
                .noise(0.01);
            assert_eq!(listen(&r.tape, &KEY, Voice::Asks), None, "{strange}");
            assert!(listen(&r.tape, &other, Voice::Asks).is_some());
        }
        assert_eq!(listen(&[f32::NAN; 60_000], &KEY, Voice::Asks), None);
        assert_eq!(listen(&[0.0; 60_000], &KEY, Voice::Asks), None);
        assert_eq!(listen(&[0.5; 10], &KEY, Voice::Asks), None);
    }

    #[test]
    fn the_beat_is_shared_and_the_pitches_are_not() {
        let (a, b) = (melody(&KEY, Voice::Asks), melody(&KEY, Voice::Answers));
        assert_eq!(a.len(), b.len());
        assert_ne!(a, b);
        assert_ne!(a.len(), melody(&[8; 32], Voice::Asks).len());
        assert!(a.iter().all(|x| x.abs() <= 1.0));
    }

    #[test]
    fn stored_and_forwarded_sound_is_late() {
        // A relay that needs 20 ms in each direction, at two near victims.
        let (a, b) = pair(0.3 + 0.020 * SOUND_M_PER_S, 0.02, 0.3, 3);
        assert!(metres(judge(a, b)) > 5.0);
    }

    #[test]
    fn a_radio_between_two_cheats_looks_near() {
        // The limit, written down: the sound itself goes by radio in no
        // time, so only the two short ways through air remain.
        let (a, b) = pair(0.3 + 0.3, 0.02, 0.3, 4);
        assert_eq!(judge(a, b), Heard::Near);
    }

    #[test]
    fn a_partner_who_claims_too_much_is_odd() {
        let (a, b) = pair(0.5, 0.02, 0.3, 6);
        assert_eq!(judge(a, b.map(|x| x + samples(4.0))), Heard::Odd);
    }
}
