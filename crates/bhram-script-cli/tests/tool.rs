//! The command from the outside.
use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("bhram-script-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
    fn run(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_bhram-script"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let text =
            String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
        (o.status.code().unwrap(), text)
    }
    fn good(&self, args: &[&str], words: &str) {
        let (code, text) = self.run(args);
        assert!(
            code == 0 && text.contains(words),
            "{args:?}: {code}\n{text}"
        );
    }
    fn bad(&self, args: &[&str], words: &str) {
        let (code, text) = self.run(args);
        assert!(
            code != 0 && text.contains(words),
            "{args:?}: {code}\n{text}"
        );
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn from_a_template_to_a_package() {
    let d = Dir::new("life");
    d.good(&["new"], "escrow");
    for (t, _) in bhram_lang::TEMPLATES {
        d.good(&["new", t], "wrote");
        d.good(&["test", &format!("{t}.bhs")], " 0 failed");
    }
    d.bad(&["new", "escrow"], "exists");
    d.bad(&["new", "nothing"], "no template");
    d.good(
        &["check", "escrow.bhs"],
        "release: paid(seller) == old(value(pot))",
    );
    d.good(&["check", "escrow.bhs"], "can never change");
    d.good(&["cost", "clearing.bhs"], "deposit per entry of `debts`");
    d.good(
        &["run", "escrow.bhs", "the judge decides"],
        "pays 5.000000 BHRAM to bhr1",
    );
    d.bad(&["run", "escrow.bhs", "no such"], "there are");
    // 5 BHRAM are 5,000,000 units, the lowest byte first.
    d.good(
        &["args", "safe.bhs", "deposit", "5.0 BHRAM"],
        "404b4c0000000000",
    );
    d.bad(
        &["args", "safe.bhs", "deposit", "5.0 GOLD"],
        "`more`: expected",
    );
    d.bad(
        &["args", "safe.bhs", "deposit"],
        "1 values are needed, not 0",
    );
    d.bad(&["args", "safe.bhs", "steal"], "there are: create, deposit");
    d.good(&["format", "escrow.bhs", "--check"], "");
    d.good(&["build", "escrow.bhs"], "package ");
    let first = std::fs::read(d.0.join("escrow.pkg")).unwrap();
    d.good(&["build", "escrow.bhs", "again.pkg"], "package ");
    assert_eq!(first, std::fs::read(d.0.join("again.pkg")).unwrap());
    let p = bhram_vm::Package::from_bytes(&first).unwrap();
    bhram_vm::verify(&p).unwrap();
}

#[test]
fn mistakes_are_shown_where_they_are() {
    let d = Dir::new("bad");
    std::fs::write(
        d.0.join("a.bhs"),
        "language 1;\ncontract A {\n    action go() { kep; }\n}\n",
    )
    .unwrap();
    d.bad(&["check", "a.bhs"], "no `create`");
    let src = "language 1;\ncontract A { create() { keep; }\n  action go() { check signd(1); keep; }\n}\ntest \"t\" { create(); call go(); }\n";
    std::fs::write(d.0.join("b.bhs"), src).unwrap();
    d.bad(&["check", "b.bhs"], "did you mean `signed`?");
    d.bad(&["check", "b.bhs"], "3:23");
    let src = src.replace("signd(1)", "1 == 2");
    std::fs::write(d.0.join("c.bhs"), &src).unwrap();
    d.bad(&["test", "c.bhs"], "1 failed");
    d.good(&["format", "c.bhs", "--check"], "");
    std::fs::write(d.0.join("c.bhs"), src.replace("1 == 2", "1==2")).unwrap();
    d.bad(&["format", "c.bhs", "--check"], "not formatted");
    std::fs::write(
        d.0.join("d.bhs"),
        "language 1;\ncontract   A{ create(){keep;}\naction go(){keep;} }",
    )
    .unwrap();
    d.good(&["format", "d.bhs"], "formatted");
    d.good(&["format", "d.bhs", "--check"], "");
    d.bad(&["check", "none.bhs"], "none.bhs");
    d.bad(&["dance"], "check <file>");
    d.bad(&["prove", "d.bhs", "--rounds", "0"], "1 to 16");
}
