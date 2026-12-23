//! Writes docs/selfname-vectors/verify2-damage.json: this crate's answer
//! to single changed bytes, `[at, xor, answer]`, spread over both valid
//! proofs, close together at both ends.

#[path = "../tests/support/selfname.rs"]
mod support;

fn main() {
    let mut files = Vec::new();
    for c in support::cases().iter().take(2) {
        let len = c.bytes.len();
        let places = (0..120).chain(len - 200..len).chain((120..len - 200).step_by(331));
        let list: Vec<String> = places
            .enumerate()
            .map(|(k, at)| {
                let xor = 1u8 << (k * 5 % 8);
                format!("[{at},{xor},\"{}\"]", c.damaged(at, xor))
            })
            .collect();
        files.push(format!("\"{}\":[\n{}\n]", c.name, list.join(",\n")));
    }
    std::fs::write(support::path("verify2-damage.json"), format!("{{\n{}\n}}\n", files.join(",\n"))).expect("write");
}
