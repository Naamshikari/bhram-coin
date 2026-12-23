//! Windows' "TPM Base Services", the only way to the chip there.
#![allow(unsafe_code)]
use crate::{Chip, Refused, Result};
use core::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::System::TpmBaseServices::{
    Tbsi_Context_Create, Tbsip_Context_Close, Tbsip_Submit_Command, TBS_COMMAND_LOCALITY_ZERO,
    TBS_COMMAND_PRIORITY_NORMAL, TBS_CONTEXT_PARAMS, TBS_CONTEXT_PARAMS2, TBS_CONTEXT_PARAMS2_0,
    TBS_CONTEXT_VERSION_TWO,
};

struct Services(*mut c_void);
impl Drop for Services {
    fn drop(&mut self) {
        // SAFETY: the handle came from `Tbsi_Context_Create` and is closed
        // once.
        unsafe { Tbsip_Context_Close(self.0) };
    }
}
impl Chip for Services {
    fn ask(&mut self, command: &[u8]) -> std::result::Result<Vec<u8>, String> {
        let mut a = vec![0u8; 4096];
        let mut n = 4096u32;
        let len = u32::try_from(command.len()).map_err(|_| "too long")?;
        // SAFETY: both buffers live through the call and their lengths are
        // the ones given.
        let r = unsafe {
            Tbsip_Submit_Command(self.0, TBS_COMMAND_LOCALITY_ZERO, TBS_COMMAND_PRIORITY_NORMAL, command.as_ptr(), len, a.as_mut_ptr(), &mut n)
        };
        if r != 0 {
            // The caller sorts it like an answer of the chip itself.
            let mut said = vec![0u8; 6];
            said.extend(r.to_be_bytes());
            return Ok(said);
        }
        a.truncate(n as usize);
        Ok(a)
    }
}

pub fn open() -> Result<Box<dyn Chip>> {
    // Bit 2: TPM 2.0 only.
    let p = TBS_CONTEXT_PARAMS2 { version: TBS_CONTEXT_VERSION_TWO, Anonymous: TBS_CONTEXT_PARAMS2_0 { asUINT32: 1 << 2 } };
    let mut h = null_mut();
    // SAFETY: a version 2 structure is what version 2 says it is, and `h`
    // receives the handle.
    let r = unsafe { Tbsi_Context_Create((&raw const p).cast::<TBS_CONTEXT_PARAMS>(), &mut h) };
    match r {
        0 => Ok(Box::new(Services(h))),
        // ERROR_ACCESS_DENIED, as Windows and as TBS say it.
        5 | 0x8007_0005 | 0x8028_4012 => Err(Refused::NotAllowed),
        _ => Err(Refused::NoChip),
    }
}
