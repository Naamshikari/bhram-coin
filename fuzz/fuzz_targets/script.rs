#![no_main]
//! Any program text: no crash, no hang, and no coin made or lost.
use bhram_script::{check_program, run, HostInputs};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|source: &str| {
    let Ok(program) = check_program(source) else {
        return;
    };
    let host = HostInputs {
        block_time_ms: 1_800_000_000_000,
        block_height: 9,
        note_id: [1; 32],
        note_micro: 1_000,
        signers: vec!["a".into()],
        secret_hash: None,
    };
    if let Ok(out) = run(&program, &host) {
        let sent: u64 = out.transfers.iter().map(|t| t.1).sum();
        assert_eq!(sent + out.burned, host.note_micro);
    }
});
