//! Prints the tables of docs/INVENTION-OFFLINE.md, section 7.
//! `cargo run --release -p offline-lab [runs]`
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

fn main() {
    let runs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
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
