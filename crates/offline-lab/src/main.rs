//! Prints the tables of docs/INVENTION-OFFLINE.md, section 7.
//! `cargo run --release -p offline-lab [runs]`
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
        "{name:<44} | {:>3.0} = {:>3.0} {:>3.0} {:>3.0} | {:>3.0} {:>3.0} {:>3.0} | {:>3.0} {:>3.0} | {:>3.0} {:>3.0} | {:>3.0} {:>3.0} {:>3.0} {:>3.0}",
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
    );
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
    println!("\nA WHOLE CIRCLE OF CROOKS, twelve shops with bonds of 100, in the other circles (BHRAM)");
    for (place, set) in places() {
        let mut worst = (0.0f64, 0.0f64, 0.0f64);
        for seed in 0..runs {
            let mut r = offline_lab::rng::Rng(seed * 31 + 3);
            let w = World::new(set, &mut r);
            let x = crooked_circle(&w, 10.0, &mut r);
            worst = (worst.0.max(x.0), worst.1.max(x.1), worst.2.max(x.2));
        }
        println!(
            "  {place:<22}: sold at most {:.0}, their bonds pay {:.0}, shops miss {:.0}",
            worst.0, worst.1, worst.2
        );
    }
}

fn main() {
    let runs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    for a in std::env::args().skip(2) {
        match a.as_str() {
            "thieves" => thieves(runs),
            "liars" => liars(runs),
            _ => {}
        }
    }
    if std::env::args().len() > 2 {
        return;
    }
    println!("PAYMENTS THAT GO THROUGH, percent of tries, {runs} runs each");
    println!("ok = covered + named + chip | money elsewhere, too quiet, too little | today, today without ageing | poor, rich | shop hears enough: no deposit, 3, 5; five of seven keepers");
    let v = Kind::Village;
    for bond in [0.0, 100.0] {
        println!("\nbehind notes in other circles: bonds of {bond} per shop");
        for radio in [PHONES, WIFI, LORA] {
            let s = Setup {
                bond,
                ..Setup::new(v, radio)
            };
            line(&format!("village, {}", radio.name), &sum(s, 250, runs * 4));
        }
        for radio in [PHONES, WIFI] {
            let s = Setup {
                bond,
                ..Setup::new(Kind::Market, radio)
            };
            line(&format!("market, {}", radio.name), &sum(s, 1_000, runs));
        }
        for adoption in [0.1, 0.3, 0.6] {
            for radio in [PHONES, WIFI, LORA_LOW] {
                let s = Setup {
                    adoption,
                    bond,
                    ..Setup::new(Kind::City, radio)
                };
                let name = format!("city {:.0}%, {}", adoption * 100.0, radio.name);
                line(&name, &sum(s, 1_000, runs));
            }
        }
    }
}
