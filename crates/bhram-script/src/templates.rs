//! Each lock written as a BHRAM Script program. For people to read, and
//! for the tests that compare the language with the gate. The gate never
//! runs these.

use alloc::{format, string::String};
use bhram_core::hash::to_hex;
use bhram_core::{Address, Lock, Note, OwnerCommit};

fn who(c: &OwnerCommit) -> String {
    format!("{}", Address(*c))
}

/// The program that says when `note` may be spent. It ends normally
/// exactly when the gate allows the spend. For a hashlock both ways out
/// are in the one program; an allowance program draws everything that is
/// allowed at that moment. The owner's right to
/// take the money back is not in it.
pub fn source(note: &Note) -> String {
    let owner = who(&note.owner);
    let body = match &note.lock {
        None => format!("    assert(signed(\"{owner}\"));\n    transfer(note, \"out\");\n"),
        Some(Lock::Timelock { unlock_at_ms }) => format!(
            "    assert(signed(\"{owner}\"));
    assert(block_time() >= {unlock_at_ms});
    transfer(note, \"out\");
"
        ),
        Some(Lock::Hashlock {
            hash,
            refund_to,
            refund_at_ms,
        }) => format!(
            "    if block_time() < {refund_at_ms} {{
        assert(signed(\"{owner}\"));
        assert(secret_hash() == \"{}\");
    }} else {{
        assert(signed(\"{}\"));
    }}
    transfer(note, \"out\");
",
            to_hex(hash),
            who(refund_to),
        ),
        Some(Lock::MultiKey { threshold, members }) => {
            let mut s = String::from("    let count = 0;\n");
            for m in members {
                s.push_str(&format!(
                    "    if signed(\"{}\") {{ count = count + 1; }}\n",
                    who(m)
                ));
            }
            s.push_str(&format!(
                "    assert(count >= {threshold});\n    transfer(note, \"out\");\n"
            ));
            s
        }
        Some(Lock::Allowance(a)) => {
            let mut s = format!("    assert(signed(\"{}\"));\n", who(&a.spender));
            if let Some(t) = a.expires_at_ms {
                s.push_str(&format!("    assert(block_time() < {t});\n"));
            }
            if !a.payees.is_empty() {
                s.push_str("    // \"out\" below may only be:\n");
                for p in &a.payees {
                    s.push_str(&format!("    // {}\n", who(p)));
                }
            }
            s.push_str(&format!(
                "    assert(block_time() >= {start});
    let period = (block_time() - {start}) / {length};
    assert(period >= {last});
    let room = {limit};
    if period == {last} {{ room = room - {spent}; }}
    assert(room > 0);
    if amount(note) <= room {{
        transfer(note, \"out\");
    }} else {{
        let (take, rest) = split(note, room);
        transfer(take, \"out\");
        transfer(rest, \"same allowance\");
    }}
",
                start = a.start_ms,
                length = a.period_ms,
                last = a.period,
                limit = a.limit.micro(),
                spent = a.spent.micro(),
            ));
            s
        }
    };
    format!("fn main(note: coin) {{\n{body}}}\n")
}
