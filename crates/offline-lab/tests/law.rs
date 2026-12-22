//! The table of docs/INVENTION-OFFLINE.md, section 2, computed.
use offline_lab::law::*;
use offline_lab::today;

/// Echoes needed: rows are circle sizes, columns no deposit, 3 and 5 times.
fn row(n: u32, s: u32, lost: u32) -> [u32; 3] {
    [0, 3, 5].map(|deposit| {
        let t = if deposit == 0 {
            Terms::NOTE_ONLY
        } else {
            Terms { deposit, lost }
        };
        needed(n, t.m(), s).unwrap_or(0)
    })
}

#[test]
fn m_counts_the_note_itself() {
    assert_eq!(Terms::NOTE_ONLY.m(), 1);
    // One of the locked notes is always lost: 3 times pays 3, 5 pays 5.
    assert_eq!(Terms::deposit(3).m(), 3);
    assert_eq!(Terms::deposit(5).m(), 5);
    // If nothing is lost, everything locked can pay.
    let all = |deposit| Terms { deposit, lost: 0 }.m();
    assert_eq!([all(0), all(3), all(5)], [1, 4, 6]);
}

#[test]
fn the_table_in_the_document() {
    println!("echoes needed (own included)     | one note always lost | nothing lost");
    for s in [1, 2] {
        for n in [1, 5, 7, 12, 20, 60] {
            println!(
                "s = {s}, circle of {n:>2}: {:?} | {:?}",
                row(n, s, 1),
                row(n, s, 0)
            );
        }
    }
    let want = [
        (1, 1, [1, 1, 1]),
        (5, 1, [4, 3, 1]),
        (7, 1, [5, 3, 3]),
        (12, 1, [7, 4, 3]),
        (20, 1, [11, 6, 5]),
        (60, 1, [31, 16, 11]),
        (7, 2, [5, 4, 3]),
        (12, 2, [8, 5, 4]),
        (20, 2, [12, 7, 6]),
        (60, 2, [32, 17, 12]),
    ];
    for (n, s, w) in want {
        assert_eq!(row(n, s, 1), w, "circle of {n}, {s} liars");
    }
    // The coordinator's check: with everything locked paying, m = 1, 4, 6.
    assert_eq!(row(12, 1, 0), [7, 4, 3]);
    assert_eq!(needed(7, 1, 2), Some(5));
}

/// Claim 3: the law holds exactly when `m` notes are enough for the most
/// copies that can be made to look good.
#[test]
fn the_law_is_exactly_the_bound() {
    for n in 1..=40 {
        for m in 1..=8 {
            for s in 0..n {
                for a in s + 1..=n {
                    assert_eq!(holds(n, m, a, s), most_copies(n, a, s) <= m);
                }
            }
        }
    }
}

/// Correction to docs/OFFLINE.md: "break-even is k = 4 with a chip and
/// k = 6 without" forgets the thief's own names among the harmed.
#[test]
fn today_copying_pays_from_three_and_five_victims() {
    // Nobody of the gang asks for compensation: 4 victims even, 5 gain.
    assert_eq!(today::gain(today::CHIP, 4, 0), 0);
    assert_eq!(today::gain(today::PLAIN, 6, 0), 0);
    assert_eq!(today::pays_from(today::CHIP, 0), 5);
    assert_eq!(today::pays_from(today::PLAIN, 0), 7);
    // With thirty names of their own.
    assert_eq!(today::pays_from(today::CHIP, 30), 3);
    assert_eq!(today::pays_from(today::PLAIN, 30), 5);
    println!("own names | chip pays from | plain pays from");
    for names in [0, 1, 2, 5, 10, 30, 1_000] {
        println!(
            "{names:>9} | {:>14} | {:>15}",
            today::pays_from(today::CHIP, names),
            today::pays_from(today::PLAIN, names)
        );
    }
}
