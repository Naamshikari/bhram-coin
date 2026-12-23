//! Memory for hostile bytes is bounded. Alone in its file, so that the peak
//! of the process is its own.
#![cfg(target_os = "linux")]

use bhram_verify2::selfname::{verify_selfname, SelfnameStatement};
use bhram_verify2::{HalvesStatement, verify_spend, verify_tap};

fn peak_kb() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").expect("status");
    let line = s.lines().find(|l| l.starts_with("VmHWM:")).expect("VmHWM");
    line.split_whitespace().nth(1).and_then(|n| n.parse().ok()).expect("number")
}

/// LEB128, in its shortest form.
fn leb(mut n: usize) -> Vec<u8> {
    let mut v = Vec::new();
    while n > 127 {
        v.push(n as u8 | 128);
        n >>= 7;
    }
    v.push(n as u8);
    v
}

#[test]
fn hostile_lists_take_little_memory() {
    let z = [[0u8; 32]; 2];
    let sn = SelfnameStatement { r: z[0], bond_root: z[0], tag: z[0], epoch: 0, context: z[0] };
    let st = HalvesStatement {
        root: z[0],
        tree: 0,
        numbers: z,
        taps: z,
        commitments: z,
        value_in: 0,
        value_out: 0,
        context: z[0],
    };
    // Fields 1 to 9 as short as they can be.
    let mut head = Vec::new();
    for _ in 0..2 {
        head.push(1);
        head.extend([0u8; 32]);
    }
    head.extend([0; 7]);
    let before = peak_kb();
    // Field 10, lists in lists in lists: what costs most per byte.
    for item in [&[0u8][..], &[1, 0], &[1, 1, 0], &[2, 1, 0, 1, 0]] {
        for limit in [174_080usize, 153_600, 209_920] {
            let n = (limit - head.len() - 3) / item.len();
            let mut b = head.clone();
            b.extend(leb(n));
            b.extend(item.repeat(n));
            assert!(verify_spend(&z[0], &z, &z, &b).is_err());
            assert!(verify_selfname(&sn, &b).is_err());
            assert!(verify_tap(&st, &b).is_err());
        }
    }
    // Huge stated lengths.
    for n in [usize::MAX, 1 << 40, 170_000] {
        let mut b = leb(n);
        b.resize(150_000, 1);
        assert!(verify_spend(&z[0], &z, &z, &b).is_err());
        assert!(verify_selfname(&sn, &b).is_err());
        assert!(verify_tap(&st, &b).is_err());
    }
    let grown = peak_kb() - before;
    eprintln!("peak grew by {grown} kB");
    assert!(grown < 40_000, "{grown} kB");
}
