//! Every example compiles, passes its own tests, formats to itself and
//! compiles to the same bytes again.
use bhram_lang::{compile, format};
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
    assert_eq!(all.len(), 10);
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
