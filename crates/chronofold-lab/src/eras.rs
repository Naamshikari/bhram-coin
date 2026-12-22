//! Pruning spent markers by eras.
//!
//! A note created in era b may be spent by the normal path in eras b and b+1:
//! validators check its marker against the live sets of the current and the
//! previous era. Older notes come back by revival: the spend carries one
//! non-membership witness for every frozen era from b on, checked against that
//! era's root. Validators keep two eras; frozen eras live only in archives.

use crate::rng::Rng;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    /// Current and previous era kept (the design).
    Two,
    /// Only the current era kept: wrong on purpose, must be caught.
    One,
}

#[derive(Clone, Debug)]
pub struct EraConfig {
    pub window: Window,
    pub eras: u32,
    pub new_notes_per_era: u32,
    /// Chance per era that a live note's owner spends it.
    pub p_spend: f64,
    /// Share of owners who are dormant and never refresh.
    pub dormant: f64,
    /// Double-spend attempts per era (each picks a spent note).
    pub attacks: u32,
}

#[derive(Clone, Debug, Default)]
pub struct EraStats {
    pub accepted_double_spends: u32,
    pub rejected_attacks: u32,
    pub spends: u64,
    pub refreshes: u64,
    pub revivals: u64,
    pub revival_witnesses_max: u32,
    pub revival_witnesses_mean: f64,
    /// Largest number of markers validators held at once.
    pub live_max: usize,
    pub markers_ever: u64,
}

struct Note {
    marker: u64,
    birth: u32,
    spent: bool,
    dormant: bool,
}

pub fn run(cfg: &EraConfig, seed: u64) -> EraStats {
    let mut rng = Rng::new(seed);
    let mut st = EraStats::default();
    let mut notes: Vec<Note> = Vec::new();
    // archive[e] = markers inserted in era e (kept forever by archives only)
    let mut archive: Vec<HashSet<u64>> = Vec::new();
    let mut next_marker: u64 = 1;
    let mut witness_total: u64 = 0;
    for e in 0..cfg.eras {
        archive.push(HashSet::new());
        for _ in 0..cfg.new_notes_per_era {
            let dormant = rng.chance(cfg.dormant);
            notes.push(Note {
                marker: next_marker,
                birth: e,
                spent: false,
                dormant,
            });
            next_marker += 1;
        }
        let live_now = archive[e as usize].len()
            + if e > 0 {
                archive[e as usize - 1].len()
            } else {
                0
            };
        st.live_max = st.live_max.max(live_now);
        let count = notes.len();
        for i in 0..count {
            if notes[i].spent {
                continue;
            }
            let wants_spend = rng.chance(if notes[i].dormant {
                cfg.p_spend * 0.05
            } else {
                cfg.p_spend
            });
            let must_refresh = !notes[i].dormant && notes[i].birth + 1 == e;
            if !(wants_spend || must_refresh) {
                continue;
            }
            if let Some(w) = try_spend(cfg.window, &archive, e, notes[i].birth, notes[i].marker) {
                archive[e as usize].insert(notes[i].marker);
                notes[i].spent = true;
                st.spends += 1;
                if w > 0 {
                    st.revivals += 1;
                    witness_total += w as u64;
                    st.revival_witnesses_max = st.revival_witnesses_max.max(w);
                }
                if must_refresh && !wants_spend {
                    st.refreshes += 1;
                }
                // Every spend makes a new note (payee or the owner itself).
                let dormant = rng.chance(cfg.dormant);
                notes.push(Note {
                    marker: next_marker,
                    birth: e,
                    spent: false,
                    dormant,
                });
                next_marker += 1;
            }
        }
        // Attacks: spend an already spent note again, by whichever path its age allows.
        let spent: Vec<usize> = (0..notes.len()).filter(|i| notes[*i].spent).collect();
        for _ in 0..cfg.attacks {
            if spent.is_empty() {
                break;
            }
            let i = spent[rng.below(spent.len() as u64) as usize];
            match try_spend(cfg.window, &archive, e, notes[i].birth, notes[i].marker) {
                Some(_) => {
                    st.accepted_double_spends += 1;
                    archive[e as usize].insert(notes[i].marker);
                }
                None => st.rejected_attacks += 1,
            }
        }
        let live_now = archive[e as usize].len()
            + if e > 0 {
                archive[e as usize - 1].len()
            } else {
                0
            };
        st.live_max = st.live_max.max(live_now);
    }
    st.markers_ever = archive.iter().map(|a| a.len() as u64).sum();
    st.revival_witnesses_mean = if st.revivals > 0 {
        witness_total as f64 / st.revivals as f64
    } else {
        0.0
    };
    st
}

/// Returns the number of frozen-era witnesses used, or None if refused.
fn try_spend(
    window: Window,
    archive: &[HashSet<u64>],
    e: u32,
    birth: u32,
    marker: u64,
) -> Option<u32> {
    // The rule: the normal path is open to notes born in this era or the one before.
    let normal_from = e.saturating_sub(1);
    // What validators still hold.
    let held_from = match window {
        Window::Two => e.saturating_sub(1),
        Window::One => e,
    };
    for x in held_from..=e {
        if archive.get(x as usize).is_some_and(|a| a.contains(&marker)) {
            return None;
        }
    }
    if birth >= normal_from {
        return Some(0);
    }
    // Revival: one non-membership witness per frozen era from birth to normal_from - 1.
    let mut w = 0;
    for x in birth..normal_from {
        if archive.get(x as usize).is_some_and(|a| a.contains(&marker)) {
            return None;
        }
        w += 1;
    }
    Some(w)
}
