//! The echo law and what is locked.

/// Money locked with one note, counted in notes.
///
/// The note itself is always locked. A deposit of `deposit` notes comes on
/// top. When two payments of the note are proven, `lost` of the locked
/// notes go to nobody (insurance, fire); the rest can pay people.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    pub deposit: u32,
    pub lost: u32,
}
impl Terms {
    /// No deposit: nothing but the note.
    pub const NOTE_ONLY: Self = Self {
        deposit: 0,
        lost: 0,
    };
    /// A deposit of which one note is always lost, so that a copier is
    /// poorer and not just even.
    pub const fn deposit(deposit: u32) -> Self {
        Self { deposit, lost: 1 }
    }
    pub fn locked(&self) -> u32 {
        1 + self.deposit
    }
    /// `m` of the law: copies the chain pays in full. It counts the note
    /// itself, so it is 1 without a deposit, never 0.
    pub fn m(&self) -> u32 {
        self.locked() - self.lost
    }
}

/// `a (m + 1) > n + m s`: `n` shops in the circle, `a` signed echoes the
/// payee holds, `s` of them possibly liars.
pub fn holds(n: u32, m: u32, a: u32, s: u32) -> bool {
    holds_mixed(n, m, a, s, 0)
}
/// The same when `codes` of the `a` echoes are only short codes, which the
/// payee cannot show to anybody. A liar who sent a code can deny it and
/// give his echo to a rival, so up to `min(s, codes)` echoes change sides.
/// Found by the worker of bhram-offline on 22 Dec; with codes alone it is
/// `(a - s)(m + 1) > n`.
pub fn holds_mixed(n: u32, m: u32, a: u32, s: u32, codes: u32) -> bool {
    a > s && a * (m + 1) > n + m * s + s.min(codes)
}
/// The payee's decision. `own`: he is in the circle himself, and knows
/// that he does not lie. `s` counts liars among the others.
pub fn covered(n: u32, m: u32, own: bool, others: u32, s: u32) -> bool {
    holds(n, m, u32::from(own) + others, s.min(others))
}
/// Fewest echoes, his own included, for a payee inside the circle.
pub fn needed(n: u32, m: u32, s: u32) -> Option<u32> {
    (1..=n).find(|a| covered(n, m, true, a - 1, s))
}
/// Most payees who can each hold `a` echoes of one note if `s` shops lie
/// to everybody (Claim 3).
pub fn most_copies(n: u32, a: u32, s: u32) -> u32 {
    (n - s) / (a - s)
}
/// Shops that must have said "not echoed by me" before unspent money may
/// go back, or before a restored phone may use an old note.
pub fn clear(n: u32, m: u32, s: u32) -> u32 {
    let fewest = n / (m + 1) + 1;
    n - fewest + 1 + s
}

/// Without a deposit: if a payee with `a` signed echoes is not paid, at
/// least this many of the shops that signed for him have echoed somebody
/// else, too, and the chain has both signatures. A rival's echoes come
/// from the `n - a` shops outside, so his own count fell that far.
pub fn proven_liars(n: u32, a: u32) -> u32 {
    (2 * a).saturating_sub(n)
}

/// Most payees of one note who can each hold `a` signed echoes when `p`
/// shops of the circle lie to everybody (Claim 9). An honest shop echoes
/// once, so every payee needs `a - p` honest shops of his own. A payee in
/// the circle is one of them himself, so even when the liars alone reach
/// `a` there are no more such payees than honest shops. `None`: no bound,
/// for payees outside the circle when `p >= a`.
pub fn most_payees(n: u32, a: u32, p: u32, member: bool) -> Option<u32> {
    match (p < a, member) {
        (true, _) => Some((n - p) / (a - p)),
        (false, true) => Some(n - p),
        (false, false) => None,
    }
}
/// The fewest liars who can sell a note twice to payees who each hold
/// `a` echoes: `2a - n`. With fewer, Claim 2 leaves one payee.
pub fn liars_for_a_copy(n: u32, a: u32) -> u32 {
    (2 * a).saturating_sub(n)
}
/// Claim 9: how much may be locked for one circle at a time, in units of
/// one shop's bond, so that the bonds of the proven liars pay every payee
/// in the circle who held `a` signed echoes, whatever the number of liars:
/// the smallest `p / (k(p) - 1)`. Infinite if all `n` are asked for.
pub fn safe_lock(n: u32, a: u32) -> f64 {
    (1..n)
        .filter_map(|p| {
            let k = most_payees(n, a, p, true)?;
            (k > 1).then(|| f64::from(p) / f64::from(k - 1))
        })
        .fold(f64::INFINITY, f64::min)
}
/// Chance that a circle of `n`, drawn from `all` shops of which `bad` are
/// the thief's, holds at least `p` of his.
pub fn drawn(all: u32, bad: u32, n: u32, p: u32) -> f64 {
    let choose = |n: u32, k: u32| -> f64 {
        if k > n {
            return 0.0;
        }
        (0..k)
            .map(|i| f64::from(n - i) / f64::from(k - i))
            .product()
    };
    (p..=n)
        .map(|x| choose(bad, x) * choose(all - bad, n - x) / choose(all, n))
        .sum()
}
