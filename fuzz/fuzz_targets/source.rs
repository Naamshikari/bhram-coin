#![no_main]
//! Any text as a contract: the compiler answers, and what it accepts the
//! verifier accepts. The tests in the text run as well.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|source: &str| {
    if let Ok(c) = bhram_lang::compile(source) {
        bhram_vm::verify(&c.package).unwrap();
        for r in c.test() {
            if let Some((_, why)) = r.failed {
                assert!(!why.contains("internal"), "{why}");
            }
        }
        let tidy = bhram_lang::format(source).unwrap();
        assert_eq!(bhram_lang::compile(&tidy).unwrap().hash, c.hash);
    }
});
