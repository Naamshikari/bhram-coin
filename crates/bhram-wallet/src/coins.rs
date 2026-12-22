//! Which notes pay for a payment. Pure arithmetic: the same input always
//! gives the same choice, and value in always equals value out plus fee.
use crate::amount;
use crate::error::{Result, WalletError};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Coin<Id> { pub value: u64, pub id: Id }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice<Id> { pub inputs: Vec<Coin<Id>>, pub change: u64, pub fee: u64 }

/// Fee for a transaction with this many inputs, with or without a change
/// output. Must not shrink as inputs grow.
pub trait FeeRule { fn fee(&self, inputs: usize, change: bool) -> Result<u64>; }
impl<F: Fn(usize, bool) -> Result<u64>> FeeRule for F {
    fn fee(&self, inputs: usize, change: bool) -> Result<u64> { self(inputs, change) }
}

fn sum<Id>(coins: &[Coin<Id>]) -> Result<u64> {
    coins.iter().try_fold(0u64, |a, c| a.checked_add(c.value))
        .ok_or(WalletError::BadNode("more money than can exist".into()))
}

/// Settle a fixed set of notes: change if it is worth an output, otherwise
/// the sliver joins the fee. None if the set is too small.
fn settle(total: u64, amount: u64, n: usize, fees: &impl FeeRule) -> Result<Option<(u64, u64)>> {
    let bare = fees.fee(n, false)?;
    let Some(over) = total.checked_sub(amount).and_then(|r| r.checked_sub(bare)) else {
        return Ok(None);
    };
    let extra = fees.fee(n, true)?.saturating_sub(bare);
    let fee_with = bare.checked_add(extra).ok_or(WalletError::Internal("fee"))?;
    Ok(Some(match over.checked_sub(extra) {
        Some(change) if change > 0 => (change, fee_with),
        _ => (0, bare.checked_add(over).ok_or(WalletError::Internal("fee"))?),
    }))
}

/// Notes for sending `amount` (0: only the fee has to be covered). Prefers one exact note, then as few notes as
/// possible, ending with the smallest one that completes the sum.
pub fn choose<Id: Clone + Ord>(mut coins: Vec<Coin<Id>>, amount: u64, max_inputs: usize,
    fees: &impl FeeRule) -> Result<Choice<Id>> {
    coins.retain(|c| c.value > 0);
    coins.sort_by(|a, b| b.cmp(a));
    coins.dedup_by(|a, b| a.id == b.id);
    let total = sum(&coins)?;

    let exact = fees.fee(1, false)?.checked_add(amount).ok_or(WalletError::BadAmount("too large"))?;
    if let Some(c) = coins.iter().find(|c| c.value == exact) {
        return Ok(Choice { inputs: vec![c.clone()], change: 0, fee: fees.fee(1, false)? });
    }

    let mut picked: Vec<Coin<Id>> = Vec::new();
    for (i, c) in coins.iter().enumerate() {
        if picked.len() >= max_inputs { break; }
        let base = sum(&picked)?;
        let n = picked.len().saturating_add(1);
        let fits = |c: &Coin<Id>| -> Result<Option<(u64, u64)>> {
            settle(base.checked_add(c.value).ok_or(WalletError::Internal("sum"))?, amount, n, fees)
        };
        if fits(c)?.is_some() {
            // Smallest remaining note that still completes it.
            let rest = coins.get(i..).unwrap_or(&[]);
            let mut last = (c, fits(c)?);
            for r in rest {
                match fits(r)? { some @ Some(_) => last = (r, some), None => break }
            }
            if let (c, Some((change, fee))) = last {
                picked.push(c.clone());
                return Ok(Choice { inputs: picked, change, fee });
            }
        }
        picked.push(c.clone());
    }

    let max = max_sendable(&coins, max_inputs, fees)?;
    let fee_now = fees.fee(coins.len().clamp(1, max_inputs.max(1)), false)?;
    if total >= amount.saturating_add(fee_now) && coins.len() > max_inputs {
        return Err(WalletError::TooManyNotes { max: amount::format(max) });
    }
    Err(WalletError::Insufficient { available: amount::format(total),
        needed: amount::format(amount.saturating_add(fee_now)) })
}

/// The most that one payment can send.
pub fn max_sendable<Id: Clone + Ord>(coins: &[Coin<Id>], max_inputs: usize,
    fees: &impl FeeRule) -> Result<u64> {
    let mut c: Vec<Coin<Id>> = coins.iter().filter(|c| c.value > 0).cloned().collect();
    c.sort_by(|a, b| b.cmp(a));
    c.dedup_by(|a, b| a.id == b.id);
    c.truncate(max_inputs);
    let mut best = 0u64;
    // A tiny note can cost more to spend than it is worth.
    for n in 1..=c.len() {
        let s = sum(c.get(..n).unwrap_or(&[]))?;
        best = best.max(s.saturating_sub(fees.fee(n, false)?));
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn coins(v: &[u64]) -> Vec<Coin<u32>> {
        v.iter().enumerate().map(|(i, v)| Coin { value: *v, id: i as u32 }).collect()
    }
    fn flat(n: usize, c: bool) -> Result<u64> { Ok(10 + 3 * n as u64 + if c { 5 } else { 0 }) }

    #[test]
    fn plain_cases() {
        let c = choose(coins(&[100, 63, 50]), 50, 16, &flat).unwrap();
        assert_eq!((c.inputs.len(), c.inputs[0].value, c.change, c.fee), (1, 63, 0, 13));
        let c = choose(coins(&[500, 100, 90]), 60, 16, &flat).unwrap();
        assert_eq!((c.inputs[0].value, c.change, c.fee), (90, 12, 18));
        // 66 - 50 - 13 = 3, not worth an output that costs 5: it joins the fee.
        let c = choose(coins(&[66]), 50, 16, &flat).unwrap();
        assert_eq!((c.change, c.fee), (0, 16));
        assert!(matches!(choose(coins(&[20, 20]), 50, 16, &flat), Err(WalletError::Insufficient { .. })));
        assert!(matches!(choose(coins(&[30; 10]), 100, 2, &flat), Err(WalletError::TooManyNotes { .. })));
        let c = choose(coins(&[100]), 0, 16, &flat).unwrap();
        assert_eq!((c.inputs.len(), c.change, c.fee), (1, 82, 18));
        assert!(choose(coins(&[]), 1, 16, &flat).is_err());
    }

    #[test]
    fn the_same_note_listed_twice_counts_once() {
        let twice = vec![Coin { value: 40, id: 1 }, Coin { value: 40, id: 1 }];
        assert!(choose(twice, 50, 16, &flat).is_err());
    }

    #[test]
    fn thousands_of_notes_stay_fast() {
        let v: Vec<u64> = (1..20_000).collect();
        let t = std::time::Instant::now();
        let c = choose(coins(&v), 100_000, 16, &flat).unwrap();
        assert!(c.inputs.len() <= 6 && t.elapsed().as_millis() < 1500, "{:?}", t.elapsed());
    }

    proptest! {
        #[test]
        fn value_is_conserved(v in prop::collection::vec(0u64..5_000, 0..60), amount in 0u64..30_000,
            max in 1usize..20) {
            let all = coins(&v);
            match choose(all.clone(), amount, max, &flat) {
                Ok(c) => {
                    let total: u64 = c.inputs.iter().map(|c| c.value).sum();
                    prop_assert_eq!(total, amount + c.change + c.fee);
                    prop_assert!(c.fee >= flat(c.inputs.len(), c.change > 0).unwrap());
                    // Never more than one change output's worth over the rule.
                    prop_assert!(c.fee <= flat(c.inputs.len(), true).unwrap());
                    prop_assert!(c.inputs.len() <= max);
                    let ids: std::collections::BTreeSet<_> = c.inputs.iter().map(|c| c.id).collect();
                    prop_assert_eq!(ids.len(), c.inputs.len());
                    prop_assert!(c.inputs.iter().all(|i| all.contains(i)));
                }
                // A refusal must be true.
                Err(_) => prop_assert!(max_sendable(&all, max, &flat).unwrap() < amount.max(1)),
            }
        }

        #[test]
        fn the_offered_maximum_can_be_sent(v in prop::collection::vec(1u64..5_000, 1..60), max in 1usize..20) {
            let all = coins(&v);
            let m = max_sendable(&all, max, &flat).unwrap();
            if m > 0 { prop_assert!(choose(all, m, max, &flat).is_ok()); }
        }

        #[test]
        fn huge_values_do_not_wrap(v in prop::collection::vec(any::<u64>(), 1..8), amount in any::<u64>()) {
            let _ = choose(coins(&v), amount, 16, &flat);
        }
    }
}
