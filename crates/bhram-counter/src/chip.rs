//! The five TPM 2.0 commands a counter needs, as the TCG's "Part 3:
//! Commands" writes them.
use crate::{Refused, Result};
use std::time::Duration;

/// One command to the chip and its answer.
pub trait Chip {
    fn ask(&mut self, command: &[u8]) -> std::result::Result<Vec<u8>, String>;
}

/// Outcomes a caller can act on; anything else is an error.
pub enum Said<T> {
    Done(T),
    Missing,
    Taken,
    Denied,
}

const PLAIN: u16 = 0x8001;
const WITH_PASSWORD: u16 = 0x8002;
const OWNER: u32 = 0x4000_0001;
const BY_PASSWORD: u32 = 0x4000_0009;
const SHA256: u16 = 0x000b;
/// Read and written with its own password; a wrong one does not lock the
/// whole chip.
const ATTRIBUTES: u32 = 1 << 2 | 1 << 18 | 1 << 25;
const SIZE: u16 = 8;

const UNDEFINE: u32 = 0x122;
const DEFINE: u32 = 0x12a;
const WRITE: u32 = 0x137;
const READ: u32 = 0x14e;
const CAPABILITY: u32 = 0x17a;

fn command(tag: u16, code: u32, rest: &[&[u8]]) -> Result<Vec<u8>> {
    let n = rest.iter().map(|r| r.len()).sum::<usize>().saturating_add(10);
    let mut o = tag.to_be_bytes().to_vec();
    o.extend(u32::try_from(n).map_err(|_| odd())?.to_be_bytes());
    o.extend(code.to_be_bytes());
    rest.iter().for_each(|r| o.extend_from_slice(r));
    Ok(o)
}
fn odd() -> Refused {
    Refused::Chip("an answer that makes no sense".into())
}
/// The password goes in the clear: to a chip in the same computer, from a
/// file its owner can read anyway.
fn with(password: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    // Handle, empty nonce, no attributes, then the password.
    let n = u32::try_from(password.len()).unwrap_or(0).saturating_add(9);
    o.extend(n.to_be_bytes());
    o.extend(BY_PASSWORD.to_be_bytes());
    o.extend([0, 0, 0]);
    o.extend(u16::try_from(password.len()).unwrap_or(0).to_be_bytes());
    o.extend_from_slice(password);
    o
}

/// The answer's body, or the code of the refusal.
fn ask(c: &mut dyn Chip, cmd: &[u8]) -> Result<std::result::Result<Vec<u8>, u32>> {
    let mut last = 0;
    for turn in 0..40u64 {
        if turn > 0 {
            std::thread::sleep(Duration::from_millis(turn.saturating_mul(10).min(250)));
        }
        let a = c.ask(cmd).map_err(Refused::Chip)?;
        let code = a.get(6..10).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes).ok_or_else(odd)?;
        match code {
            0 => return Ok(Ok(a.get(10..).unwrap_or_default().to_vec())),
            // Busy: yielded, testing itself, memory rate, memory not ready,
            // try again.
            0x908 | 0x90a | 0x920 | 0x923 | 0x922 => last = code,
            _ => return Ok(Err(code)),
        }
    }
    Ok(Err(last))
}

fn sort<T>(code: u32) -> Result<Said<T>> {
    // Errors about a handle, parameter or session carry its number in
    // bits 8 to 11 and 6; without them the error itself is left.
    let plain = if code & 0x80 != 0 { code & 0xbf } else { code };
    match (code, plain) {
        // NV_DEFINED
        (0x14c, _) => Ok(Said::Taken),
        // HANDLE; NV_UNINITIALIZED: the power went before the first number.
        (_, 0x8b) | (0x14a, _) => Ok(Said::Missing),
        // AUTH_FAIL, BAD_AUTH; AUTH_MISSING, AUTH_UNAVAILABLE
        (_, 0x8e | 0xa2) | (0x125 | 0x12f, _) => Ok(Said::Denied),
        (0x14b, _) => Err(Refused::Chip("its memory is full".into())),
        // Windows: a command that the administrator or the system blocks.
        (0x8028_0400, _) => Err(Refused::NotAllowed),
        _ => Err(Refused::Chip(format!("code {code:#x}"))),
    }
}

/// Four letters that name who made the chip.
pub fn maker(c: &mut dyn Chip) -> Result<[u8; 4]> {
    // One fixed property: TPM_PT_MANUFACTURER.
    let cmd = command(PLAIN, CAPABILITY, &[&6u32.to_be_bytes(), &0x105u32.to_be_bytes(), &1u32.to_be_bytes()])?;
    let a = ask(c, &cmd)?.map_err(|e| Refused::Chip(format!("code {e:#x}")))?;
    // More data?, what kind, how many, which property, its value.
    if a.get(9..13) != Some(&0x105u32.to_be_bytes()) {
        return Err(odd());
    }
    a.get(13..17).and_then(|b| b.try_into().ok()).ok_or_else(odd)
}
/// Names of makers of real chips, from the TCG's vendor list. Everything
/// else is taken for a program: simulators and virtual machines answer as
/// IBM, MSFT, VMW, GOOG or AMZN, and their memory is a file of the host.
pub fn is_real(maker: [u8; 4]) -> bool {
    const REAL: [&[u8]; 21] = [
        b"AMD", b"ATML", b"BRCM", b"CSCO", b"FLYS", b"HISI", b"IFX", b"INTC", b"LEN", b"NSG", b"NSM",
        b"NTC", b"NTZ", b"QCOM", b"ROCC", b"SINO", b"SMSC", b"SMSN", b"STM", b"TXN", b"WEC",
    ];
    let end = maker.iter().rposition(|b| !matches!(b, 0 | b' ')).map_or(0, |i| i.saturating_add(1));
    maker.get(..end).is_some_and(|m| REAL.contains(&m))
}

#[cfg(test)]
#[test]
fn only_known_makers_count() {
    for real in [b"IFX\0", b"STM ", b"INTC", b"AMD\0", b"NTC\0", b"WEC\0"] {
        assert!(is_real(*real));
    }
    for not in [b"IBM\0", b"IBM ", b"MSFT", b"VMW ", b"\0\0\0\0", b"AMDX"] {
        assert!(!is_real(*not));
    }
}

pub fn define(c: &mut dyn Chip, index: u32, password: &[u8]) -> Result<Said<()>> {
    let mut public = index.to_be_bytes().to_vec();
    public.extend(SHA256.to_be_bytes());
    public.extend(ATTRIBUTES.to_be_bytes());
    public.extend([0, 0]);
    public.extend(SIZE.to_be_bytes());
    let len = |b: &[u8]| u16::try_from(b.len()).map(u16::to_be_bytes).map_err(|_| odd());
    let cmd = command(WITH_PASSWORD, DEFINE, &[&OWNER.to_be_bytes(), &with(&[]), &len(password)?, password, &len(&public)?, &public])?;
    ask(c, &cmd)?.map_or_else(sort, |_| Ok(Said::Done(())))
}
pub fn forget(c: &mut dyn Chip, index: u32) -> Result<Said<()>> {
    let cmd = command(WITH_PASSWORD, UNDEFINE, &[&OWNER.to_be_bytes(), &index.to_be_bytes(), &with(&[])])?;
    ask(c, &cmd)?.map_or_else(sort, |_| Ok(Said::Done(())))
}
pub fn write(c: &mut dyn Chip, index: u32, password: &[u8], n: u64) -> Result<Said<()>> {
    let i = index.to_be_bytes();
    let cmd = command(WITH_PASSWORD, WRITE, &[&i, &i, &with(password), &SIZE.to_be_bytes(), &n.to_be_bytes(), &[0, 0]])?;
    ask(c, &cmd)?.map_or_else(sort, |_| Ok(Said::Done(())))
}
pub fn read(c: &mut dyn Chip, index: u32, password: &[u8]) -> Result<Said<u64>> {
    let i = index.to_be_bytes();
    let cmd = command(WITH_PASSWORD, READ, &[&i, &i, &with(password), &SIZE.to_be_bytes(), &[0, 0]])?;
    match ask(c, &cmd)? {
        Err(e) => sort(e),
        // Length of the answer, length of the data, the data.
        Ok(a) if a.get(4..6) == Some(&SIZE.to_be_bytes()) => {
            a.get(6..14).and_then(|b| b.try_into().ok()).map(|b| Said::Done(u64::from_be_bytes(b))).ok_or_else(odd)
        }
        Ok(_) => Err(odd()),
    }
}
