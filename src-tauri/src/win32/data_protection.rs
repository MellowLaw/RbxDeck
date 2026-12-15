use std::{ptr::NonNull, slice};

use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    },
    core::PCWSTR,
};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{AppError, Result};

struct DpapiBuffer {
    data: NonNull<u8>,
    len: usize,
}

impl DpapiBuffer {
    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: DPAPI allocated this buffer with the returned length and we own it exclusively.
        unsafe { slice::from_raw_parts_mut(self.data.as_ptr(), self.len) }
    }
}

impl Drop for DpapiBuffer {
    fn drop(&mut self) {
        self.bytes().zeroize();
        // SAFETY: DPAPI returns LocalAlloc storage, owned by this guard and freed once.
        unsafe { LocalFree(Some(HLOCAL(self.data.as_ptr().cast()))) };
    }
}

pub(crate) fn transform(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    let len = u32::try_from(input.len()).map_err(|_| AppError::Dpapi)?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();

    // SAFETY: DPAPI reads the live input blob and writes a new allocation into output.
    // Optional entropy, reserved pointers and prompt structures are omitted.
    let result = unsafe {
        if protect {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    let buffer = NonNull::new(output.pbData).map(|data| DpapiBuffer {
        data,
        len: output.cbData as usize,
    });
    result.map_err(|_| AppError::Dpapi)?;
    let mut buffer = buffer.ok_or(AppError::Dpapi)?;
    Ok(Zeroizing::new(buffer.bytes().to_vec()))
}
