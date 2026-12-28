//! Reads single texts from the Windows registry.

use std::ptr;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegGetValueW,
};

use crate::win_path::to_wide_null;

/// The text of a value with its environment variables filled in, or the first one of a list.
/// An empty `name` is the default value of the key. Empty texts count as missing.
pub(crate) fn read_text(root: HKEY, subkey: &str, name: &str) -> Option<String> {
    let (subkey, name) = (to_wide_null(subkey), to_wide_null(name));
    let types = RRF_RT_REG_SZ | RRF_RT_REG_MULTI_SZ;
    // Longer than any command line or path that belongs here.
    let mut text = [0_u16; 4096];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: Both names end with a zero, and `bytes` is the size of the buffer.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            name.as_ptr(),
            types,
            ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let end = text.iter().position(|&unit| unit == 0)?;
    let text = String::from_utf16_lossy(&text[..end]);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

    use super::read_text;

    #[test]
    fn reads_texts_and_nothing_else() {
        const VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let read = |name| read_text(HKEY_LOCAL_MACHINE, VERSION, name);
        assert!(read("SystemRoot").is_some_and(|root| root.contains(r":\")));
        // A number
        assert_eq!(read("InstallDate"), None);
        assert_eq!(read("There is no such value"), None);
        assert_eq!(read_text(HKEY_LOCAL_MACHINE, "No such key", ""), None);
    }
}
