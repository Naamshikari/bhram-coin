//! Writes docs/private-vectors/halves/verify2-damage.json: this crate's
//! answer to single changed bytes, `[at, xor, answer]`, spread over each
//! valid proof of section 12. Close together at both ends, where the
//! fields are short.

#[path = "../tests/support/halves.rs"]
mod support;

fn main() {
    let mut files = Vec::new();
    for c in support::cases().iter().filter(|c| c.expect == "ACCEPT") {
        let len = c.bytes.len();
        let ends = (0..120).chain(len - 200..len);
        let places = ends.chain((120..len - 200).step_by(331));
        let list: Vec<String> = places
            .enumerate()
            .map(|(k, at)| {
                let xor = 1u8 << (k * 5 % 8);
                format!("[{at},{xor},\"{}\"]", c.damaged(at, xor))
            })
            .collect();
        files.push(format!("\"{}\":[\n{}\n]", c.file, list.join(",\n")));
    }
    let out = format!("{{\n{}\n}}\n", files.join(",\n"));
    std::fs::write(support::path("verify2-damage.json"), out).expect("write");
}
