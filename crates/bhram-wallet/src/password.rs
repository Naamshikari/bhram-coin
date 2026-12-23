//! Which passwords a new file may have. Checked here, without internet.
//!
//! A copied wallet file is slowed down by Argon2id only, so what counts is
//! how early a guesser comes to the password. Guessers begin with common
//! words, then the same with a capital, digits at the end and 4 for a, then
//! runs on the keyboard and dates. Whatever one of these rules makes out of
//! the lists below is refused; so is anything short.
use crate::error::{Result, WalletError};

pub const MIN_CHARS: usize = 10;
pub const MAX_BYTES: usize = 4096;
/// What must be left of a password once its known parts are taken away.
const MIN_REST: usize = 6;

/// Words that lists of stolen passwords are full of, and this app's own.
const COMMON: &str = "password passwort passwd pass word admin administrator root user guest login welcome letmein master secret access default changeme temp test testing \
hello iloveyou love lovely loveme lover forever family friend friends mother father mommy daddy sister brother baby babygirl angel princess queen king prince sweetheart honey sugar \
sunshine rainbow flower butterfly summer winter spring autumn monday tuesday wednesday thursday friday saturday sunday january february march april may june july august september october november december \
monkey dragon tiger lion eagle panther shadow ninja samurai pirate killer hunter ranger soldier warrior phoenix wizard magic mystic matrix cookie chocolate banana orange apple cherry peanut pepper ginger coffee \
football baseball basketball soccer hockey cricket tennis golf liverpool arsenal chelsea barcelona manchester united yankees lakers cowboys steelers eagles superman batman spiderman ironman pokemon pikachu naruto starwars \
michael jennifer jessica ashley daniel jordan andrew joshua matthew robert thomas charlie george nicole amanda michelle hannah samantha maggie buster bailey rocky lucky max bella molly \
computer internet samsung google facebook instagram youtube twitter microsoft windows android iphone apple linux ubuntu server network system security private public \
money dollar rich gold silver diamond bitcoin btc ethereum crypto coin coins wallet ledger blockchain satoshi nakamoto hodl moon bhram bharat india hindustan canada america london paris berlin \
krishna ganesh shiva hanuman om namah shivay ram sita radha allah jesus christ god heaven bless faith hope peace freedom liberty trust \
mustang ferrari porsche mercedes corvette harley yamaha honda toyota purple yellow green black white silver blue red orange pink \
whatever nothing something anything fuckyou fuck shit bitch asshole sexy hottie blink nirvana metallica slipknot eminem \
abc abcd xyz one two three four five six seven eight nine ten zero hundred thousand million correct horse battery staple";

/// Runs that fingers find by themselves, forwards; backwards is tried too.
const RUNS: [&str; 9] = ["01234567890123456789", "abcdefghijklmnopqrstuvwxyz", "qwertyuiop", "qwertzuiop", "azertyuiop", "asdfghjkl", "zxcvbnm", "1qaz2wsx3edc4rfv5tgb6yhn7ujm", "q1w2e3r4t5y6u7i8o9p0"];

fn plain(c: char) -> char {
    match c { '4' | '@' => 'a', '3' | '€' => 'e', '1' | '!' | '|' => 'i', '0' => 'o', '5' | '$' => 's', '7' | '+' => 't', '8' => 'b', '9' => 'g', c => c }
}

/// The parts nobody would find at once: without words, runs, repeats and
/// years. Longest first, so that "password" is not left over as "word".
fn rest(text: &str) -> usize {
    let mut left: Vec<Option<char>> = text.chars().map(Some).collect();
    let mut strike = |known: &[char]| {
        let n = known.len();
        let mut i = 0usize;
        while let Some(w) = left.get(i..i.saturating_add(n)) {
            if n > 0 && w.iter().zip(known).all(|(a, b)| *a == Some(*b)) {
                if let Some(w) = left.get_mut(i..i.saturating_add(n)) { w.fill(None); }
            }
            i = i.saturating_add(1);
        }
    };
    let mut words: Vec<Vec<char>> = COMMON.split_whitespace().filter(|w| w.len() > 2).map(|w| w.chars().collect()).collect();
    for r in RUNS {
        let c: Vec<char> = r.chars().collect();
        let back: Vec<char> = c.iter().rev().copied().collect();
        for n in 3..=c.len() { for w in c.windows(n).chain(back.windows(n)) { words.push(w.to_vec()); } }
    }
    words.sort_by_key(|w| core::cmp::Reverse(w.len()));
    for w in &words { strike(w); }
    for year in 1940..=2039 { strike(&year.to_string().chars().collect::<Vec<_>>()); }
    // A letter again, or the one two places before, adds nothing.
    let at = |i: usize| left.get(i).copied().flatten();
    (0..left.len()).filter(|i| at(*i).is_some_and(|c| {
        let before = |n: usize| i.checked_sub(n).and_then(at);
        before(1) != Some(c) && before(2) != Some(c)
    })).count()
}

/// Is this good enough to protect a file somebody may copy?
pub fn check(password: &str) -> Result<()> {
    if password.chars().count() < MIN_CHARS { return Err(WalletError::PasswordTooShort { min: MIN_CHARS }); }
    if password.len() > MAX_BYTES { return Err(WalletError::NotAllowed("the password is too long".into())); }
    let small: String = password.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    let read: String = small.chars().map(plain).collect();
    // Four common words in a row are many; one or two with a year are not.
    let words = password.split_whitespace().filter(|w| w.chars().count() > 2).collect::<std::collections::BTreeSet<_>>().len();
    if words >= 4 || (rest(&small) >= MIN_REST && rest(&read) >= MIN_REST) { Ok(()) } else { Err(WalletError::PasswordCommon) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_guesses_are_refused() {
        for p in ["1234567890", "password12", "Password2026", "P@ssw0rd!!", "qwertyuiop", "qwerty123456", "aaaaaaaaaa", "1111111111", "abababababab", "bhram123456", "BhramWallet1", "iloveyou2024!",
            "1qaz2wsx3edc", "09876543210", "letmein12345", "krishna12345", "sunshine 2025", "password password", "bitcoinbitcoin", "asdfghjkl;'"] {
            assert_eq!(check(p), Err(WalletError::PasswordCommon), "{p}");
        }
        for p in ["", "12345678", "k7#Qz!m2"] { assert_eq!(check(p), Err(WalletError::PasswordTooShort { min: MIN_CHARS }), "{p}"); }
    }
    #[test]
    fn ordinary_good_ones_pass() {
        for p in ["four plain words together", "correct horse battery staple", "tR7-vexing-Lamp", "kaju barfi thali 9", "нехай буде дощ завтра", "मेरा लंबा गुप्त वाक्य", "k7#Qz!m2Xw"] {
            assert_eq!(check(p), Ok(()), "{p}");
        }
    }
}
