//! Every example compiles, passes its own tests, formats to itself and
//! compiles to the same bytes again.
mod gen;
use bhram_lang::{compile, format, read_arguments, read_value, TEMPLATES};
use bhram_vm::{verify, Package};

fn examples() -> Vec<(String, String)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples");
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(p).unwrap())
        })
        .collect();
    v.sort();
    v
}

#[test]
fn examples_compile_and_pass_their_tests() {
    let all = examples();
    assert_eq!(all.len(), 11);
    let mut bad = Vec::new();
    for (name, source) in all {
        let c = match compile(&source) {
            Ok(c) => c,
            Err(e) => {
                bad.push(format!("{name}: {}", e.show(&source)));
                continue;
            }
        };
        let costs: Vec<String> = c
            .package
            .actions
            .iter()
            .map(|a| format!("{} {}", a.name, a.cost))
            .collect();
        println!("{name}: {} bytes; {}", c.bytes.len(), costs.join(", "));
        let reports = c.test();
        assert!(!reports.is_empty(), "{name} has no tests");
        for r in reports {
            if let Some((pos, why)) = r.failed {
                bad.push(format!("{name}:{}: {}: {why}", pos.line, r.name));
            }
            for (action, cost) in r.costs {
                let stated = match c.package.action(&action) {
                    Some(i) => c.package.actions[usize::from(i)].cost,
                    None => c.package.create.cost,
                };
                assert!(cost <= stated, "{name}.{action}: {cost} > {stated}");
            }
        }
        // Reproducible, canonical, and accepted from the bytes alone.
        assert_eq!(compile(&source).unwrap().bytes, c.bytes);
        let p = Package::from_bytes(&c.bytes).unwrap();
        assert_eq!(p.to_bytes(), c.bytes);
        verify(&p).unwrap();
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// What a person types is what the wallet shows, for every type.
#[test]
fn arguments_read_back_as_they_are_shown() {
    let source = "language 1;
contract T<X> {
  asset G { decimals 2, cap 100.00 }
  enum E { A, B }
  struct S { a: Int, e: E, k: Key, l: List<Amount<G>, 3> }
  create() { keep; }
  holds { right: MintRight<G> }
  action go(a: Bool, b: Int, c: Wide, d: Time, e: Key, f: Hash, g: Bytes<40>,
    h: Amount<BHRAM>, i: Coin<X>, j: S, k: List<S, 2>, l: Amount<G>, m: Coin<BHRAM>)
  { pay(i, e); pay(m, e); keep; }
}";
    let c = compile(source).unwrap_or_else(|e| panic!("{}", e.show(source)));
    let f = &c.package.actions[0].params;
    let mut r = gen::Rng(7);
    for _ in 0..300 {
        let v: Vec<_> = f
            .iter()
            .map(|f| gen::value(&c.package, &f.ty, &mut r))
            .collect();
        let text: Vec<String> = f
            .iter()
            .zip(&v)
            .map(|(f, v)| bhram_lang::show_value(&c.package, &f.ty, v))
            .collect();
        assert_eq!(read_arguments(&c.package, f, &text).unwrap(), v, "{text:?}");
    }
    let bad = |i: usize, s: &str, words: &str| {
        let e = read_value(&c.package, &f[i].ty, s).unwrap_err();
        let all = format!("{} {}", e.message, e.help.unwrap_or_default());
        assert!(all.contains(words), "{s}: {all}");
    };
    bad(1, "-1", "negative");
    bad(1, "1 + 1", "type Int");
    bad(1, "18446744073709551616", "too large");
    bad(1, "1 2", "nothing more");
    bad(3, "1800000000", "ms");
    bad(4, "x\"00\"", "type Key");
    bad(6, &format!("x\"{}\"", "00".repeat(41)), "Bytes<40>");
    // Another asset, or more decimals than there are, is never rounded.
    bad(7, "5.00 G", "1.000000 BHRAM");
    bad(7, "0.0000001 BHRAM", "6 decimals");
    bad(11, "1.001 G", "2 decimals");
    bad(8, "5 X", "amount<X>");
    bad(9, "S(a: 1)", "type S");
    bad(10, "[1, 2, 3]", "type List");
    assert!(read_arguments(&c.package, f, &[]).is_err());
}

#[test]
fn formatting_changes_nothing_but_the_layout() {
    for (name, source) in examples() {
        let once = format(&source).unwrap();
        assert_eq!(
            format(&once).unwrap(),
            once,
            "{name}: formatting twice differs"
        );
        assert_eq!(once, source, "{name} is not formatted");
        // Squeezed onto one line per token, it is still the same program.
        let ugly: String = source
            .lines()
            .map(|l| l.trim_start())
            .collect::<Vec<_>>()
            .join("\n\n\n");
        assert_eq!(compile(&ugly).unwrap().hash, compile(&source).unwrap().hash);
    }
}

/// Found by the fuzzer: these said "internal", as if the compiler had a fault.
#[test]
fn a_test_that_reads_a_closed_contract_is_told_so() {
    let escrow = TEMPLATES.iter().find(|t| t.0 == "escrow").unwrap().1;
    for line in [
        "expect paid(seller) == 0.0 BHRAM;",
        "expect value(pot) == 0.0 BHRAM;",
    ] {
        for (before, after) in [("", line), (line, "")] {
            let source = format!(
                "{escrow}\ntest \"names\" {{ {before}
                 create(key(\"a\"), key(\"b\"), key(\"c\"), now() + 7 days, 5.0 BHRAM);
                 call release() by key(\"a\"); {after} }}"
            );
            let r = compile(&source).unwrap().test();
            let why = &r.last().unwrap().failed.as_ref().unwrap().1;
            assert_eq!(why, "the contract is not open, it has no values");
        }
    }
}

/// Contracts people may have started already: their code, and so its
/// number, stays what it was before the attack on the language.
#[test]
fn finished_contracts_keep_their_number() {
    for (name, number) in [
        (
            "vault",
            "8eea2d052b4e1e3b33e32843aada726cba87eabb7ff053f56e42474397b70519",
        ),
        (
            "loyalty",
            "988176a90cfe8e9108f7f970558b8ab052f65a59872aa44ef43eaf25f4985f07",
        ),
        (
            "safe",
            "79487abc32d27b7195df41e55a11f905964e2e9c1c377432bda693a0d759663d",
        ),
        (
            "savings",
            "29935e6e484277e4a2046299e2edc6b1e4ae09460d541f5ed70c0795843d95a3",
        ),
        (
            "clearing",
            "3544a66d00eb266242b2f42418e666759864ca7b57b89a42b3cc42fcce08cd88",
        ),
    ] {
        let source = TEMPLATES.iter().find(|t| t.0 == name).unwrap().1;
        let c = compile(source).unwrap();
        assert_eq!(bhram_core::hash::to_hex(&c.hash), number, "{name}");
        assert_eq!(bhram_lang::promises(&c.package).unwrap().len(), c.package.claims.len());
    }
}
