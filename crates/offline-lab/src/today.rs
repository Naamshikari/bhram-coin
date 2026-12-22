//! Today's rule (docs/OFFLINE.md, `convict` and `due` in bhram-offline's
//! module.rs), reduced to its arithmetic. After a proven copy the pot is
//! note + bond - penalty. Everybody who claims to be harmed gets an equal
//! share, at most one note.

/// Bond and penalty in notes.
#[derive(Debug, Clone, Copy)]
pub struct Tier {
    pub bond: i64,
    pub penalty: i64,
}
pub const CHIP: Tier = Tier {
    bond: 3,
    penalty: 2,
};
pub const PLAIN: Tier = Tier {
    bond: 5,
    penalty: 4,
};

/// Gain of the thief in thousandths of a note: `victims` real shops gave
/// goods, `names` of his own ask for compensation as well.
pub fn gain(t: Tier, victims: i64, names: i64) -> i64 {
    const NOTE: i64 = 1_000;
    let claims = victims + names;
    if claims < 2 {
        // One receiver is no copy: he is paid the note, the bond returns.
        return 0;
    }
    let pot = (1 + t.bond - t.penalty) * NOTE;
    let share = (pot / claims).min(NOTE);
    victims * NOTE + names * share - (1 + t.bond) * NOTE
}
/// Fewest real victims at which copying pays.
pub fn pays_from(t: Tier, names: i64) -> i64 {
    (1..).find(|k| gain(t, *k, names) > 0).unwrap_or(i64::MAX)
}
