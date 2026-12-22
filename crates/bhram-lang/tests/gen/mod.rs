//! Random well-typed programs, and random calls to them.
#![allow(dead_code)]
use bhram_lang::Compiled;
use bhram_vm::*;
use std::collections::BTreeMap;

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len() as u64) as usize]
    }
    /// Mostly small, sometimes at an edge.
    pub fn number(&mut self) -> u64 {
        match self.below(10) {
            0..=6 => self.below(50),
            7 => self.below(1 << 33),
            8 => u64::MAX - self.below(3),
            _ => 1 << self.below(64),
        }
    }
}

pub const KEYS: [[u8; 32]; 3] = [[1; 32], [2; 32], [3; 32]];

/// Types as they are written; the generator only knows these.
const DATA: [&str; 13] = [
    "Int",
    "Wide",
    "Bool",
    "Time",
    "Key",
    "Hash",
    "Amount<BHRAM>",
    "Amount<X>",
    "Amount<G>",
    "List<Int, 4>",
    "P",
    "E",
    "Bytes<40>",
];
const COINS: [&str; 3] = ["Coin<BHRAM>", "Coin<X>", "Coin<G>"];

#[derive(Clone)]
struct Var {
    name: String,
    ty: &'static str,
    mutable: bool,
}

struct Gen<'r> {
    r: &'r mut Rng,
    vars: Vec<Var>,
    /// Local coins not used yet.
    coins: Vec<(String, &'static str)>,
    /// Coin places that always exist: `take` and `put` only.
    places: Vec<(String, &'static str)>,
    n: usize,
    /// Inside an action, where every effect is allowed.
    action: bool,
    loops: u32,
    /// Coins below this place must stay as they are.
    floor: usize,
    promises: bool,
    funcs: Vec<(String, Vec<&'static str>, &'static str)>,
    out: String,
}

const HEAD: &str = r#"
  asset G { decimals 0, cap 1_000_000 }
  enum E { One, Two, Three }
  struct P { a: Int, b: Amount<BHRAM>, l: List<Int, 4>, k: Key }
  terms { t1: Int, t2: Key }
  state { s1: Int, s2: Wide, s3: Amount<X>, s4: List<Int, 4>, s5: P, s6: E, s7: Bool }
  map m1: Int => P;
  map m2: Key => Amount<G>;
  holds { h1: Coin<BHRAM>, h2: Coin<X>, h3: Coin<G>, right: MintRight<G> }
"#;

pub fn program(r: &mut Rng) -> String {
    with_promises(r, false)
}
/// With `promises`, actions promise random things that are often false.
pub fn with_promises(r: &mut Rng, promises: bool) -> String {
    let mut g = Gen {
        r,
        vars: vec![],
        coins: vec![],
        places: vec![],
        n: 0,
        action: false,
        loops: 0,
        floor: 0,
        promises,
        funcs: vec![],
        out: format!("language 1;\nuse std.math;\ncontract Random<X> {{{HEAD}"),
    };
    for _ in 0..g.r.below(4) {
        g.func();
    }
    g.out.push_str(
        "  create(t1: Int, t2: Key, h1: Coin<BHRAM>, h2: Coin<X>) {
    s1 = t1; s2 = wide(t1); s3 = amount<X>(5); s4 = [1, 2];
    s5 = P(a: t1, b: 1.0 BHRAM, l: [], k: t2); s6 = E.Two; s7 = false;
    h3 = mint(right, amount<G>(100));
    keep;
  }\n",
    );
    for i in 0..2 + g.r.below(3) {
        g.act(i);
    }
    g.out.push_str("}\n");
    g.out
}

impl Gen<'_> {
    fn fresh(&mut self) -> String {
        self.n += 1;
        format!("v{}", self.n)
    }
    /// A type a value can be made for here.
    fn data(&mut self) -> &'static str {
        loop {
            let t = *self.r.pick(&DATA);
            if t != "Time" || self.action || !self.of("Time").is_empty() {
                return t;
            }
        }
    }
    fn of(&self, ty: &str) -> Vec<Var> {
        self.vars.iter().filter(|v| v.ty == ty).cloned().collect()
    }

    fn func(&mut self) {
        self.action = false;
        self.vars.clear();
        let ret = if self.r.chance(30) {
            *self.r.pick(&COINS)
        } else {
            self.data()
        };
        let mut params = vec![];
        for _ in 0..self.r.below(3) {
            params.push(*self.r.pick(&DATA));
        }
        if COINS.contains(&ret) {
            // A coin can only come from a coin.
            params.push(ret);
        }
        let name = self.fresh();
        let mut text = vec![];
        self.vars.clear();
        self.coins.clear();
        self.places.clear();
        for p in &params {
            let v = self.fresh();
            text.push(format!("{v}: {p}"));
            if COINS.contains(p) {
                self.coins.push((v, p));
            } else {
                self.vars.push(Var {
                    name: v,
                    ty: p,
                    mutable: false,
                });
            }
        }
        self.out
            .push_str(&format!("  fn {name}({}) -> {ret} {{\n", text.join(", ")));
        // The coin that is returned stays until the end.
        self.floor = self.coins.len();
        for _ in 0..self.r.below(4) {
            self.stmt(2);
        }
        let result = if COINS.contains(&ret) {
            let i = self.coins.iter().rposition(|c| c.1 == ret).unwrap();
            let (keep, _) = self.coins.remove(i);
            // Everything else goes into the one that is returned.
            for (c, t) in std::mem::take(&mut self.coins) {
                if t == ret {
                    self.out.push_str(&format!("    put({keep}, {c});\n"));
                } else {
                    unreachable!("only one kind of coin here");
                }
            }
            keep
        } else {
            self.expr(ret, 2)
        };
        self.out.push_str(&format!("    return {result};\n  }}\n"));
        self.funcs.push((name, params, ret));
    }

    fn act(&mut self, i: u64) {
        self.vars.clear();
        self.coins.clear();
        self.floor = 0;
        self.action = true;
        self.places = [("h1", COINS[0]), ("h2", COINS[1]), ("h3", COINS[2])]
            .map(|(n, t)| (n.to_string(), t))
            .to_vec();
        for (n, ty) in [("t1", "Int"), ("t2", "Key")] {
            self.vars.push(Var {
                name: n.into(),
                ty,
                mutable: false,
            });
        }
        for (n, ty) in [
            ("s1", "Int"),
            ("s2", "Wide"),
            ("s3", "Amount<X>"),
            ("s4", "List<Int, 4>"),
            ("s5", "P"),
            ("s6", "E"),
            ("s7", "Bool"),
        ] {
            self.vars.push(Var {
                name: n.into(),
                ty,
                mutable: true,
            });
        }
        let mut params = vec![];
        for _ in 0..1 + self.r.below(4) {
            let ty = if self.r.chance(35) {
                *self.r.pick(&COINS)
            } else {
                *self.r.pick(&DATA)
            };
            let v = self.fresh();
            params.push(format!("{v}: {ty}"));
            if COINS.contains(&ty) {
                self.coins.push((v, ty));
            } else {
                self.vars.push(Var {
                    name: v,
                    ty,
                    mutable: false,
                });
            }
        }
        self.out
            .push_str(&format!("  action a{i}({})\n", params.join(", ")));
        if self.r.chance(30) {
            let e = self.expr("Bool", 2);
            self.out.push_str(&format!("    needs {e} or true\n"));
        }
        if self.r.chance(50) {
            self.out.push_str(
                "    ensures value(h1) + paid<BHRAM>(t2) >= 0.0 BHRAM and old(s1) == old(s1)\n",
            );
        }
        if self.r.chance(30) {
            self.out
                .push_str("    ensures supply(G) >= value(h3) or old(supply(G)) > supply(G)\n");
        }
        if self.promises {
            // Only names that still mean something at the end.
            let old = std::mem::take(&mut self.vars);
            self.vars = old
                .iter()
                .filter(|v| v.name.starts_with(['s', 't']))
                .cloned()
                .collect();
            let (a, b) = (self.expr("Bool", 2), self.expr("Int", 2));
            let (c, d) = (self.expr("Int", 1), self.expr("Amount<X>", 1));
            self.vars = old;
            self.out.push_str(&format!(
                "    ensures {a}\n    ensures {b} >= old({c})\n    ensures value(h2) >= {d} or s1 == old(s1)\n    ensures value(h1) >= old(value(h1))\n"
            ));
        }
        self.out.push_str("  {\n");
        for _ in 0..1 + self.r.below(9) {
            self.stmt(3);
        }
        self.drop_coins(0);
        if self.r.chance(10) {
            self.out
                .push_str("    pay(h1, t2); pay(h2, t2); burn(h3); retire(right); close;\n  }\n");
        } else {
            self.out.push_str("    keep;\n  }\n");
        }
    }

    fn drop_coins(&mut self, from: usize) {
        while self.coins.len() > from {
            let (c, t) = self.coins.pop().unwrap();
            self.use_coin(&c, t);
        }
    }
    /// Few values of many types, so that equal numbers of different
    /// types meet.
    fn tag(&mut self) -> String {
        match self.r.below(8) {
            0 => self.expr("E", 0),
            1 => self.expr("Bool", 0),
            2 => self.expr("Time", 0),
            3 => format!("wide({})", self.r.below(3)),
            4 => self.expr("Key", 0),
            5 => self.expr("Hash", 0),
            _ => self.r.below(6).to_string(),
        }
    }
    /// One statement that uses the coin up.
    fn use_coin(&mut self, c: &str, t: &'static str) {
        let place = self.places.iter().find(|p| p.1 == t).map(|p| p.0.clone());
        let key = self.expr("Key", 1);
        let s = match (self.r.below(5), place) {
            (0, _) => format!("burn({c});"),
            (1, _) => {
                let v = self.fresh();
                let tag = self.tag();
                format!("let {v} = owe({key}, value({c}), {tag}); settle({v}, {c});")
            }
            (2 | 3, Some(p)) => format!("put({p}, {c});"),
            _ => format!("pay({c}, {key});"),
        };
        self.out.push_str(&format!("    {s}\n"));
    }

    fn stmt(&mut self, depth: u32) {
        let pick = self.r.below(if self.action { 16 } else { 9 });
        match pick {
            0 | 1 => {
                let ty = self.data();
                let e = self.expr(ty, 3);
                let name = self.fresh();
                let mutable = self.r.chance(60);
                let word = if mutable { "var" } else { "let" };
                self.out
                    .push_str(&format!("    {word} {name}: {ty} = {e};\n"));
                self.vars.push(Var { name, ty, mutable });
            }
            2 | 3 => {
                let all: Vec<Var> = self.vars.iter().filter(|v| v.mutable).cloned().collect();
                if all.is_empty() {
                    return;
                }
                let v = self.r.pick(&all).clone();
                let (target, ty) = match (v.ty, self.r.below(3)) {
                    ("P", 0) => (format!("{}.a", v.name), "Int"),
                    ("P", 1) => {
                        let i = self.expr("Int", 1);
                        (format!("{}.l[{i}]", v.name), "Int")
                    }
                    ("List<Int, 4>", 0 | 1) => {
                        let i = self.r.below(3);
                        (format!("{}[{i}]", v.name), "Int")
                    }
                    (t, _) => (v.name.clone(), t),
                };
                let e = self.expr(ty, 3);
                let op = match (ty, self.r.below(4)) {
                    ("Int" | "Wide", 0) => "+=",
                    ("Int" | "Wide", 1) => "-=",
                    _ => "=",
                };
                self.out.push_str(&format!("    {target} {op} {e};\n"));
            }
            4 if depth > 0 => {
                let c = self.expr("Bool", 2);
                self.out.push_str(&format!("    if {c} {{\n"));
                // Perhaps a coin that both sides use up.
                let shared = if self.coins.len() <= self.floor || self.r.chance(50) {
                    None
                } else {
                    self.coins.pop()
                };
                let floor = std::mem::replace(&mut self.floor, self.coins.len());
                for side in 0..2 {
                    let (v, c) = (self.vars.len(), self.coins.len());
                    for _ in 0..self.r.below(3) {
                        self.stmt(depth - 1);
                    }
                    self.restore(v, c);
                    if let Some((n, t)) = &shared {
                        self.end_coin(n, t);
                    }
                    self.out.push_str(if side == 0 {
                        "    } else {\n"
                    } else {
                        "    }\n"
                    });
                }
                self.floor = floor;
            }
            5 if depth > 0 && self.loops < 2 => {
                self.loops += 1;
                let i = self.fresh();
                let list = self.r.chance(40);
                if list {
                    let l = self.expr("List<Int, 4>", 1);
                    if l.starts_with('[') {
                        self.loops -= 1;
                        return;
                    }
                    self.out.push_str(&format!("    for {i} in {l} {{\n"));
                } else {
                    let n = self.expr("Int", 1);
                    self.out
                        .push_str(&format!("    for {i} in {}..{n} max 60 {{\n", self.n % 3));
                }
                let (v, c) = (self.vars.len(), self.coins.len());
                self.vars.push(Var {
                    name: i,
                    ty: "Int",
                    mutable: false,
                });
                let floor = std::mem::replace(&mut self.floor, c);
                for _ in 0..1 + self.r.below(2) {
                    self.stmt(depth - 1);
                }
                self.restore(v, c);
                self.floor = floor;
                self.out.push_str("    }\n");
                self.loops -= 1;
            }
            6 => {
                let ls: Vec<Var> = self
                    .of("List<Int, 4>")
                    .into_iter()
                    .filter(|v| v.mutable)
                    .collect();
                if let Some(l) = ls.first() {
                    let e = self.expr("Int", 1);
                    let what = if self.r.chance(70) { "push" } else { "remove" };
                    self.out
                        .push_str(&format!("    {what}({}, {e});\n", l.name));
                }
            }
            7 => {
                let e = self.expr("Bool", 2);
                self.out
                    .push_str(&format!("    check {e} or true, \"no\";\n"));
            }
            8 | 9 => self.coin_stmt(),
            10 => {
                let k = self.expr("Int", 1);
                let s = match self.r.below(4) {
                    0 => format!("remove(m1, {k});"),
                    1 => format!("if has(m1, {k}) {{ m1[{k}].a += 1; }}"),
                    2 => format!("m1[{k}].l[0] = {};", self.expr("Int", 1)),
                    _ => format!("m1[{k}] = {};", self.expr("P", 2)),
                };
                self.out.push_str(&format!("    {s}\n"));
            }
            11 => {
                let (k, v) = (self.expr("Key", 1), self.expr("Amount<G>", 2));
                self.out.push_str(&format!("    m2[{k}] = {v};\n"));
            }
            12 => {
                let v = self.fresh();
                let n = self.r.below(30);
                self.out
                    .push_str(&format!("    let {v} = mint(right, amount<G>({n}));\n"));
                self.coins.push((v, "Coin<G>"));
            }
            _ => self.coin_stmt(),
        }
    }
    fn end_coin(&mut self, n: &str, t: &'static str) {
        if self.action {
            self.use_coin(n, t);
        } else {
            // Without effects it can only join another coin.
            let other = self.coins.iter().find(|c| c.1 == t).map(|c| c.0.clone());
            match other {
                Some(o) => self.out.push_str(&format!("    put({o}, {n});\n")),
                None => {
                    // Not possible: say so by never running.
                    self.out.push_str(&format!(
                        "    check value({n}) == value({n}); discard({n});\n"
                    ));
                }
            }
        }
    }
    fn restore(&mut self, vars: usize, coins: usize) {
        while self.coins.len() > coins {
            let (c, t) = self.coins.pop().unwrap();
            self.end_coin(&c, t);
        }
        self.vars.truncate(vars);
    }

    fn coin_stmt(&mut self) {
        let mut from = self.coins.clone();
        from.extend(self.places.clone());
        if from.is_empty() {
            return;
        }
        let (c, t) = self.r.pick(&from).clone();
        let v = self.fresh();
        let amount = match self.r.below(4) {
            0 => format!("value({c})"),
            1 => format!("div_down(value({c}), 2)"),
            2 => format!("amount<{}>({})", &t[5..t.len() - 1], self.r.below(20)),
            _ => self.expr(
                ["Amount<BHRAM>", "Amount<X>", "Amount<G>"]
                    [COINS.iter().position(|x| *x == t).unwrap()],
                1,
            ),
        };
        self.out
            .push_str(&format!("    let {v} = take({c}, {amount});\n"));
        self.coins.push((v.clone(), t));
        // Functions that pass a coin on.
        let f = self
            .funcs
            .iter()
            .find(|f| f.2 == t)
            .cloned()
            .filter(|_| self.r.chance(40));
        if let Some((name, params, _)) = f {
            let mut args = vec![];
            for p in &params[..params.len() - 1] {
                args.push(self.expr(p, 1));
            }
            args.push(v);
            let w = self.fresh();
            self.out
                .push_str(&format!("    let {w} = {name}({});\n", args.join(", ")));
            self.coins.pop();
            self.coins.push((w, t));
        }
    }

    fn expr(&mut self, ty: &'static str, depth: u32) -> String {
        let vars = self.of(ty);
        if !vars.is_empty() && (depth == 0 || self.r.chance(35)) {
            return self.r.pick(&vars).name.clone();
        }
        if depth > 0 && self.r.chance(15) {
            let f = self
                .funcs
                .iter()
                .find(|f| {
                    f.2 == ty
                        && !f.1.iter().any(|p| {
                            // Outside actions there is no clock to make a time.
                            COINS.contains(p) || *p == "Time" && !self.action
                        })
                })
                .cloned();
            if let Some((name, params, _)) = f {
                let args: Vec<String> = params.iter().map(|p| self.expr(p, depth - 1)).collect();
                return format!("{name}({})", args.join(", "));
            }
        }
        let d = depth.saturating_sub(1);
        let n = self.r.number();
        let leaf = depth == 0;
        match ty {
            "Int" => match if leaf { 0 } else { self.r.below(17) } {
                1 => format!("({} + {})", self.expr(ty, d), self.expr(ty, d)),
                2 => format!("({} - {})", self.expr(ty, d), self.expr(ty, d)),
                3 => format!("({} * {})", self.expr(ty, d), self.expr(ty, d)),
                4 => format!("div_down({}, {})", self.expr(ty, d), self.expr(ty, d)),
                5 => format!("div_up({}, {})", self.expr(ty, d), self.expr(ty, d)),
                6 => format!("rem({}, {})", self.expr(ty, d), self.expr(ty, d)),
                7 => format!(
                    "mul_div_down({}, {}, {})",
                    self.expr(ty, d),
                    self.expr(ty, d),
                    self.expr(ty, d)
                ),
                8 => format!(
                    "mul_div_up({}, {}, {})",
                    self.expr(ty, d),
                    self.expr("Amount<X>", d),
                    self.expr("Amount<X>", d)
                ),
                9 => format!("shl({}, {})", self.expr(ty, d), self.r.below(70)),
                10 => format!("shr({}, {})", self.expr(ty, d), self.expr(ty, 0)),
                11 => format!("narrow({})", self.expr("Wide", d)),
                12 => format!("units({})", self.expr("Amount<BHRAM>", d)),
                13 => format!("sqrt({})", self.expr("Wide", d)),
                14 => match self.of("P").first() {
                    Some(p) => format!("{}.a", p.name),
                    None => format!("min({}, {})", self.expr(ty, d), self.expr(ty, d)),
                },
                15 => match self.of("List<Int, 4>").first() {
                    Some(l) if self.r.chance(50) => format!("len({})", l.name),
                    Some(l) => format!("{}[{}]", l.name, self.r.below(3)),
                    None => "3".into(),
                },
                16 => match self.of("Bytes<40>").first() {
                    Some(l) => format!("{}[{}]", l.name, self.r.below(3)),
                    None => "4".into(),
                },
                _ => n.to_string(),
            },
            "Wide" => match if leaf { 0 } else { self.r.below(6) } {
                1 => format!("({} + {})", self.expr(ty, d), self.expr(ty, d)),
                2 => format!("({} * {})", self.expr(ty, d), self.expr(ty, d)),
                3 => format!("div_up({}, {})", self.expr(ty, d), self.expr(ty, d)),
                4 => format!("shl({}, {})", self.expr(ty, d), self.r.below(130)),
                5 => format!("({} - {})", self.expr(ty, d), self.expr(ty, d)),
                _ => format!("wide({})", self.expr("Int", d)),
            },
            "Bool" => match if leaf { 0 } else { self.r.below(12) } {
                1 => format!("({} and {})", self.expr(ty, d), self.expr(ty, d)),
                2 => format!("({} or {})", self.expr(ty, d), self.expr(ty, d)),
                3 => format!("(not {})", self.expr(ty, d)),
                4 => format!("({} < {})", self.expr("Int", d), self.expr("Int", d)),
                5 => format!("({} >= {})", self.expr("Wide", d), self.expr("Wide", d)),
                6 => format!("({} == {})", self.expr("P", d), self.expr("P", d)),
                7 => format!("({} != {})", self.expr("E", d), self.expr("E", d)),
                8 if self.action => format!("signed({})", self.expr("Key", d)),
                9 if self.action => format!("after({})", self.expr("Time", d)),
                10 if self.action => format!("has(m1, {})", self.expr("Int", d)),
                11 => format!(
                    "({} > {})",
                    self.expr("Amount<X>", d),
                    self.expr("Amount<X>", d)
                ),
                _ => ["true", "false"][self.r.below(2) as usize].into(),
            },
            "Time" => {
                if self.action && self.r.chance(60) {
                    if self.r.chance(50) {
                        format!("(now() + {})", self.expr("Int", d))
                    } else {
                        "now()".into()
                    }
                } else {
                    // The only other way to make a time is from one.
                    match self.of("Time").first() {
                        Some(v) => v.name.clone(),
                        None => "now()".into(),
                    }
                }
            }
            "Key" => {
                let k = self.r.pick(&KEYS);
                let a = bhram_core::Address(bhram_core::OwnerCommit(*k));
                format!("@{a}")
            }
            "Hash" => {
                if leaf || self.r.chance(50) {
                    format!("sha3(x\"{:02x}\")", self.r.below(256))
                } else {
                    format!("sha3({})", self.expr("Bytes<40>", d))
                }
            }
            "Bytes<40>" => format!("x\"{}\"", "a7".repeat(self.r.below(41) as usize)),
            "Amount<BHRAM>" | "Amount<X>" | "Amount<G>" => {
                let a = &ty[7..ty.len() - 1];
                match if leaf { 0 } else { self.r.below(6) } {
                    1 => format!("({} + {})", self.expr(ty, d), self.expr(ty, d)),
                    2 => format!("({} - {})", self.expr(ty, d), self.expr(ty, d)),
                    3 => format!("({} * {})", self.expr(ty, d), self.expr("Int", d)),
                    4 => format!(
                        "mul_div_down({}, {}, {})",
                        self.expr(ty, d),
                        self.expr("Int", d),
                        self.expr("Int", d)
                    ),
                    5 if self.action => match a {
                        "G" => "supply(G)".into(),
                        a if self.r.chance(50) => {
                            format!("paid<{a}>({})", self.expr("Key", 0))
                        }
                        a => format!("paid<{a}>({}, {})", self.expr("Key", 0), self.tag()),
                    },
                    _ => format!("amount<{a}>({})", self.r.below(60)),
                }
            }
            "List<Int, 4>" => {
                let items: Vec<String> =
                    (0..self.r.below(5)).map(|_| self.expr("Int", d)).collect();
                format!("[{}]", items.join(", "))
            }
            "P" => {
                let (a, b, l, k) = (
                    self.expr("Int", d),
                    self.expr("Amount<BHRAM>", d),
                    self.expr("List<Int, 4>", d),
                    self.expr("Key", 0),
                );
                format!("P(a: {a}, b: {b}, l: {l}, k: {k})")
            }
            _ => ["E.One", "E.Two", "E.Three"][self.r.below(3) as usize].into(),
        }
    }
}

// ---- calling them ----

pub fn value(p: &Package, t: &Type, r: &mut Rng) -> Value {
    match t {
        Type::Bool => Value::Bool(r.chance(50)),
        Type::Int => Value::Int(r.number()),
        Type::Wide => Value::Wide(u128::from(r.number()) << r.below(64)),
        Type::Time => Value::Time(1_000_000 + r.below(100)),
        Type::Key => Value::Key(*r.pick(&KEYS)),
        Type::Hash => Value::Hash([r.below(3) as u8; 32]),
        Type::Bytes(n) => Value::Bytes(vec![7; r.below(u64::from(*n) + 1) as usize]),
        Type::Amount(_) => Value::Amount(r.number()),
        Type::Enum(i) => Value::Enum(r.below(p.enums[usize::from(*i)].variants.len() as u64) as u8),
        Type::Struct(i) => Value::Struct(
            p.structs[usize::from(*i)]
                .fields
                .iter()
                .map(|f| value(p, &f.ty, r))
                .collect(),
        ),
        Type::List(t, n) => Value::List(
            (0..r.below(u64::from(*n) + 1))
                .map(|_| value(p, t, r))
                .collect(),
        ),
        Type::Coin(a) => Value::Coin {
            asset: *a,
            amount: r.below(1_000),
        },
        _ => unreachable!("not an argument"),
    }
}

#[derive(Default)]
pub struct Table(pub BTreeMap<(u8, Vec<u8>), Vec<u8>>);
impl Storage for Table {
    fn get(&self, map: u8, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get(&(map, key.to_vec())).cloned()
    }
}

/// One contract and the world around it, with its own books.
pub struct Life {
    pub inst: Option<Instance>,
    pub table: Table,
    pub supply: Vec<u64>,
    pub calls: usize,
    pub accepted: usize,
}
impl Life {
    pub fn new(p: &Package) -> Self {
        Self {
            inst: None,
            table: Table::default(),
            supply: vec![0; p.assets.len()],
            calls: 0,
            accepted: 0,
        }
    }
    /// One random call, on the bytecode and, if given, on the source.
    pub fn step(
        &mut self,
        p: &Package,
        source: Option<&Compiled>,
        bounds: &[verify::Bounds],
        r: &mut Rng,
    ) {
        let action = r.below(p.actions.len() as u64) as u8;
        let entry = match &self.inst {
            None => Entry::Create,
            Some(i) => Entry::Action(action, i),
        };
        let (f, b) = match entry {
            Entry::Create => (&p.create, bounds[0]),
            Entry::Action(i, _) => (&p.actions[usize::from(i)], bounds[usize::from(i) + 1]),
        };
        let mut args: Vec<Value> = f.params.iter().map(|q| value(p, &q.ty, r)).collect();
        // Nobody can bring more of an own asset than is in the world.
        let mut out: Vec<u64> = self.supply.clone();
        if let Some(i) = &self.inst {
            for (f, n) in p.holds.iter().zip(&i.holds) {
                if let Type::Coin(a) = f.ty {
                    out[usize::from(a)] = out[usize::from(a)].saturating_sub(*n);
                }
            }
        }
        for a in &mut args {
            if let Value::Coin { asset, amount } = a {
                if matches!(p.assets[usize::from(*asset)], Asset::Own { .. }) {
                    *amount = (*amount).min(out[usize::from(*asset)]);
                    out[usize::from(*asset)] -= *amount;
                }
            }
        }
        let signers = &KEYS[..r.below(4) as usize];
        let env = Env {
            now_ms: 1_000_000 + self.calls as u64 * 10,
            id: [9; 32],
            signers,
            supply: &self.supply,
            storage: &self.table,
        };
        self.calls += 1;
        let got = run(p, entry, args.clone(), &env);
        if let Err(Trap::Internal(m)) = &got {
            panic!(
                "verified code reached an impossible place: {m} in {}",
                f.name
            );
        }
        assert!(
            !matches!(got, Err(Trap::OutOfCost | Trap::OutOfMemory)),
            "bound too low in {}",
            f.name
        );
        if let Some(c) = source {
            let other = c.run_source(entry, args.clone(), &env);
            assert!(
                bhram_lang::scenario::agree(&got, &other),
                "bytecode and source differ in {}:\n{got:?}\n{other:?}",
                f.name
            );
        }
        let Ok(o) = got else { return };
        self.accepted += 1;
        assert!(o.cost <= b.cost, "cost {} above {}", o.cost, b.cost);
        assert!(o.cells <= b.cells, "memory {} above {}", o.cells, b.cells);
        self.count(p, &o, &args);
        for (k, v) in o.writes {
            match v {
                Some(v) => {
                    let t = &p.maps[usize::from(k.0)].value;
                    let back = p.decode_value(t, &mut bhram_core::Reader::new(&v)).unwrap();
                    assert_eq!(back.to_bytes(), v);
                    self.table.0.insert(k, v);
                }
                None => {
                    self.table.0.remove(&k);
                }
            }
        }
        self.inst = o.instance;
    }
    /// Conservation, counted here from the outside.
    pub fn count(&mut self, p: &Package, o: &Outcome, args: &[Value]) {
        for (i, a) in p.assets.iter().enumerate() {
            let held = |x: &Option<Instance>| -> i128 {
                x.iter()
                    .flat_map(|x| p.holds.iter().zip(&x.holds))
                    .filter(|(f, _)| f.ty == Type::Coin(i as u8))
                    .map(|(_, n)| i128::from(*n))
                    .sum()
            };
            let came: i128 = args
                .iter()
                .map(|v| match v {
                    Value::Coin { asset, amount } if usize::from(*asset) == i => {
                        i128::from(*amount)
                    }
                    _ => 0,
                })
                .sum();
            let paid: i128 = o
                .payments
                .iter()
                .filter(|x| usize::from(x.asset) == i)
                .map(|x| i128::from(x.amount))
                .sum();
            let (m, b) = (i128::from(o.minted[i]), i128::from(o.burned[i]));
            assert_eq!(
                held(&self.inst) + came + m,
                held(&o.instance) + paid + b,
                "asset {i}"
            );
            if let Asset::Own { cap, .. } = a {
                let s = i128::from(self.supply[i]) + m - b;
                self.supply[i] = u64::try_from(s).unwrap();
                assert!(self.supply[i] <= *cap);
            } else {
                assert_eq!(m, 0, "minted a foreign asset");
            }
        }
    }
}
