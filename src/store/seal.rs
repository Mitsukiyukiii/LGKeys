//! Encryption that only this Windows account can undo.
#[cfg(windows)]
mod windows {
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };

    fn run(data: &[u8], close: bool) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len().try_into().ok()?,
            pbData: data.as_ptr().cast_mut(),
        };
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        // SAFETY: Windows only reads the input. It allocates the output, which is
        // copied and released once. No window is ever shown.
        unsafe {
            let ok = if close {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            };
            if ok == 0 || out.pbData.is_null() {
                return None;
            }
            let copy = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData.cast::<c_void>());
            Some(copy)
        }
    }

    pub(crate) fn close(data: &[u8]) -> Option<Vec<u8>> {
        run(data, true)
    }
    pub(crate) fn open(data: &[u8]) -> Option<Vec<u8>> {
        run(data, false)
    }
}
#[cfg(windows)]
pub(super) use windows::{close, open};

// LGKeys does not run elsewhere. This only lets its tests run there.
#[cfg(not(windows))]
pub(super) fn close(data: &[u8]) -> Option<Vec<u8>> {
    Some([b"test", data].concat())
}
#[cfg(not(windows))]
pub(super) fn open(data: &[u8]) -> Option<Vec<u8>> {
    data.strip_prefix(b"test").map(<[u8]>::to_vec)
}
