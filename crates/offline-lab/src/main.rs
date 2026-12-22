//! Prints the tables of docs/INVENTION-OFFLINE.md, section 7.
//! `cargo run --release -p offline-lab [runs [honest sense week thieves liars]]`
use offline_lab::attack::*;
use offline_lab::rng::Rng;
use offline_lab::world::*;

fn sum(set: Setup, people: usize, runs: u64) -> [Tally; 3] {
    let mut all = [Tally::default(); 3];
    for seed in 0..runs {
        let t = day(set, people, &mut Rng(seed * 7_919 + 17));
        for (a, b) in all.iter_mut().zip(&t) {
            a.add(b);
        }
    }
    all
}
fn line(name: &str, t: &[Tally; 3]) {
    let mut a = Tally::default();
    t.iter().for_each(|x| a.add(x));
    let p = |x: u32| a.share(x);
    println!(
        "{name:<34} | {:>3.0} = {:>3.0} {:>3.0} {:>3.0} | {:>3.0} {:>3.0} {:>3.0} | {:>3.0} {:>3.0} | {:>3.0} {:>3.0} | {:>3.0} {:>3.0} {:>3.0} {:>3.0} | {:>4.0}",
        p(a.ok()),
        p(a.covered),
        p(a.named),
        p(a.chip),
        p(a.elsewhere),
        p(a.quiet),
        p(a.empty),
        p(a.today),
        p(a.ageless),
        t[0].share(t[0].ok()),
        t[2].share(t[2].ok()),
        p(a.hear[0]),
        p(a.hear[1]),
        p(a.hear[2]),
        p(a.keepers),
        a.sends as f64 / f64::from(a.tries.max(1)),
    );
}
const HEAD: &str = "percent of tries: ok = covered + named + chip | fails: money elsewhere, too quiet, too little | today, today without ageing | poor, rich | shop hears enough: no deposit, 3, 5; five of seven | sendings per payment";

/// The design as it stands: no deposits, bonds of 100 behind a circle.
fn best(kind: Kind, radio: Radio) -> Setup {
    Setup {
        bond: 100.0,
        deposits: false,
        ..Setup::new(kind, radio)
    }
}
fn honest(runs: u64) {
    println!("\nPAYMENTS THAT GO THROUGH, {runs} runs each. {HEAD}");
    let steps: [(&str, f64, bool); 3] = [
        ("first version: deposits, no partners", 0.0, true),
        ("partners, deposits", 100.0, true),
        ("partners, no deposits", 100.0, false),
    ];
    for (name, bond, deposits) in steps {
        println!("{name}");
        let with = |s: Setup| Setup {
            bond,
            deposits,
            ..s
        };
        for radio in [PHONES, WIFI, LORA] {
            let s = with(Setup::new(Kind::Village, radio));
            line(
                &format!("  village, {}", radio.name),
                &sum(s, 250, runs * 4),
            );
        }
        for radio in [PHONES, WIFI] {
            let s = with(Setup::new(Kind::Market, radio));
            line(&format!("  market, {}", radio.name), &sum(s, 1_000, runs));
        }
        for adoption in [0.1, 0.3, 0.6] {
            for radio in [PHONES, WIFI, LORA_LOW] {
                let s = Setup {
                    adoption,
                    ..with(Setup::new(Kind::City, radio))
                };
                let name = format!("  city {:.0}%, {}", adoption * 100.0, radio.name);
                line(&name, &sum(s, 1_000, runs));
            }
        }
    }
}
/// One number changed at a time.
fn sense(runs: u64) {
    println!("\nWHAT MATTERS, no deposits, partners; {runs} runs each. {HEAD}");
    let half = |r: Radio, by: f64| Radio {
        name: r.name,
        sure: r.sure * by,
        max: r.max * by,
    };
    for (place, s, people) in [
        ("village, phones", best(Kind::Village, PHONES), 250),
        ("market, phones", best(Kind::Market, PHONES), 1_000),
        ("city 30%, Wi-Fi", best(Kind::City, WIFI), 1_000),
    ] {
        let k = if people == 250 { runs * 4 } else { runs };
        println!("{place}");
        let go = |name: &str, s: Setup, people: usize| {
            line(&format!("  {name}"), &sum(s, people, k));
        };
        go("as above", s, people);
        for by in [0.5, 0.75, 1.5] {
            let radio = half(s.radio, by);
            go(&format!("radio reach x {by}"), Setup { radio, ..s }, people);
        }
        for pocket in [1.0, 1.5, 3.0] {
            go(&format!("pocket x {pocket}"), Setup { pocket, ..s }, people);
        }
        let chips = [0.0; 3];
        go("no phone has a chip lock", Setup { chips, ..s }, people);
        for surprise in [0.0, 0.9] {
            go(
                &format!("unexpected shops {:.0}%", surprise * 100.0),
                Setup { surprise, ..s },
                people,
            );
        }
        for bond in [50.0, 200.0, 300.0] {
            go(&format!("bond {bond}"), Setup { bond, ..s }, people);
        }
        go("three times the people", s, people * 3);
        let jam = if s.kind == Kind::Market { 25.0 } else { 150.0 };
        go(&format!("jammer, {jam} m"), Setup { jam, ..s }, people);
        let jam = 5_000.0;
        go("jammer everywhere", Setup { jam, ..s }, people);
    }
}
fn weeks(runs: u64) {
    println!("\nA DARK WEEK IN THE VILLAGE, percent of purchases that go through, day 1 to 7, {runs} runs");
    for radio in [PHONES, WIFI, LORA] {
        for pass_on in [false, true] {
            let mut days = [0.0; 7];
            for seed in 0..runs {
                let s = best(Kind::Village, radio);
                let d = week(s, 250, pass_on, &mut Rng(seed * 77 + 9));
                for (a, b) in days.iter_mut().zip(d) {
                    *a += b / runs as f64;
                }
            }
            let text: Vec<String> = days.iter().map(|d| format!("{d:>4.0}")).collect();
            println!(
                "  {:<12} {} | {}",
                radio.name,
                if pass_on {
                    "money goes on "
                } else {
                    "one hop       "
                },
                text.join(" ")
            );
        }
    }
}

const RULES: [(&str, Rule); 8] = [
    ("today, no chip", Rule::Plain),
    ("today, chip broken", Rule::Chip),
    ("shout and listen", Rule::Shout),
    ("5 of 7, else bond", Rule::Island),
    ("echo, no deposit", Rule::Echo(0)),
    ("echo, deposit 3", Rule::Echo(3)),
    ("echo, deposit 5", Rule::Echo(5)),
    ("chip lock, broken", Rule::BrokenChip),
];
fn places() -> Vec<(&'static str, Setup)> {
    let with = |kind, radio| Setup {
        bond: 100.0,
        ..Setup::new(kind, radio)
    };
    vec![
        ("village, phones only", with(Kind::Village, PHONES)),
        ("market, phones only", with(Kind::Market, PHONES)),
        (
            "market, jammed",
            Setup {
                jam: 200.0,
                ..with(Kind::Market, PHONES)
            },
        ),
        ("city 30%, phones only", with(Kind::City, PHONES)),
        ("city 30%, + Wi-Fi", with(Kind::City, WIFI)),
    ]
}
fn thieves(runs: u64) {
    println!("\nTHE THIEF, one note, {runs} raids each. In notes: copies sold | his gain, mean and best | what shops miss, mean and worst");
    for (place, set) in places() {
        for people in [1, 10, 50] {
            for mute_warnings in [false, true] {
                let g = Gang {
                    people,
                    liars: 0,
                    mute_warnings,
                    hours: set.hours,
                    planted: false,
                };
                let w = if mute_warnings { "lost" } else { "heard" };
                println!("{place}, gang of {people}, warnings {w}");
                for (name, rule) in RULES {
                    let (m, w) = raids(set, rule, &g, runs);
                    println!(
                        "  {name:<20} | {:>6.1} | {:>+7.1} {:>+7.1} | {:>6.1} {:>6.1}",
                        m.sold, m.net, w.net, m.lost, w.lost
                    );
                }
            }
        }
    }
}
/// More liars than a circle allows for: when does it break?
fn liars(runs: u64) {
    println!("\nLIARS IN THE CIRCLE, {runs} raids each, gang of 10, warnings lost. In notes: shops miss, mean and worst, his best gain, of which the liars' bonds pay back at most; for no deposit, 3, 5");
    for (place, set) in places() {
        for bad in 0..=6 {
            let g = Gang {
                people: 10,
                liars: bad,
                mute_warnings: true,
                hours: set.hours,
                planted: false,
            };
            let mut line = format!("  {place:<22} {bad} liars");
            for d in [0, 3, 5] {
                let (m, w) = raids(set, Rule::Echo(d), &g, runs);
                line += &format!(
                    " | {:>5.2} {:>4.0} {:>+5.0} {:>3.0}",
                    m.lost, w.lost, w.net, w.bonds
                );
            }
            println!("{line}");
        }
    }
    println!("\nA WHOLE CIRCLE OF CROOKS, twelve shops with bonds of 100, of which 400 stand behind their notes in the other circles (BHRAM)");
    for (place, set) in places() {
        let mut worst = (0.0f64, 0.0f64, 0.0f64);
        for seed in 0..runs {
            let mut r = Rng(seed * 31 + 3);
            let w = World::new(set, &mut r);
            let x = crooked_circle(&w, 5.0, &mut r);
            worst = (worst.0.max(x.0), worst.1.max(x.1), worst.2.max(x.2));
        }
        println!(
            "  {place:<22}: sold at most {:.0}, their bonds pay {:.0}, shops miss {:.0}",
            worst.0, worst.1, worst.2
        );
    }
}

/// Shops the thief got into the circle and carries along (Claim 9).
fn planted(runs: u64) {
    use offline_lab::law::{most_payees, needed};
    println!("\nPLANTED SHOPS, {runs} raids each, gang of 10, one note, no deposit. In notes: copies sold, mean and most | his gain, mean and best | bound k(p) | bonds he loses | notes he must lock before planting pays");
    for (place, set) in places() {
        for mute_warnings in [true, false] {
            let w = if mute_warnings { "lost" } else { "heard" };
            println!("{place}, warnings {w}");
            for p in [0, 2, 3, 4, 5, 6, 7, 8] {
                let g = Gang {
                    people: 10,
                    liars: p,
                    mute_warnings,
                    hours: set.hours,
                    planted: true,
                };
                let (m, best) = raids(set, Rule::Echo(0), &g, runs);
                let a = needed(12, 1, 2).unwrap_or(12);
                let k = most_payees(12, a, p as u32, true).map_or("-".into(), |k| k.to_string());
                let bonds = p as f64 * set.bond / NOTE;
                let even = if m.net > 0.0 {
                    format!("{:.0}", bonds / m.net)
                } else {
                    "never".into()
                };
                println!(
                    "  {p} planted | {:>5.2} {:>3.0} | {:>+6.2} {:>+4.0} | {k:>2} | {bonds:>4.0} | {even}",
                    m.sold, best.sold, m.net, best.net
                );
            }
        }
    }
}

fn main() {
    let runs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let wanted: Vec<String> = std::env::args().skip(2).collect();
    let on = |name: &str| wanted.is_empty() || wanted.iter().any(|w| w == name);
    if on("honest") {
        honest(runs);
    }
    if on("sense") {
        sense(runs);
    }
    if on("week") {
        weeks(runs * 4);
    }
    if on("thieves") {
        thieves(runs * 4);
    }
    if on("liars") {
        liars(runs * 4);
    }
    if on("planted") {
        planted(runs * 4);
    }
}
