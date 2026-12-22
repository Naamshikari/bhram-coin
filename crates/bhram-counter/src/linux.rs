//! The kernel's shared door to the chip.
use crate::{Chip, Refused, Result};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};

struct Kernel(File);
impl Chip for Kernel {
    fn ask(&mut self, command: &[u8]) -> std::result::Result<Vec<u8>, String> {
        let mut a = vec![0; 4096];
        self.0.write_all(command).map_err(|e| e.to_string())?;
        let n = self.0.read(&mut a).map_err(|e| e.to_string())?;
        a.truncate(n);
        Ok(a)
    }
}

pub fn open() -> Result<Box<dyn Chip>> {
    match OpenOptions::new().read(true).write(true).open("/dev/tpmrm0") {
        Ok(f) => Ok(Box::new(Kernel(f))),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => Err(Refused::NotAllowed),
        // Also a TPM 1.2, which has no such door.
        Err(_) => Err(Refused::NoChip),
    }
}
