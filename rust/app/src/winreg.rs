//! The few registry reads and writes the installer steps need (HKCU only: both apps install per
//! user). Strings only.

#[cfg(windows)]
mod imp {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
        RRF_RT_REG_BINARY, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    };

    /// A binary value of HKCU\`key` (up to 64 bytes).
    pub fn get_binary(key: &str, name: &str) -> Option<Vec<u8>> {
        let mut buf = [0u8; 64];
        let mut size = buf.len() as u32;
        let read = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_BINARY, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
        };
        read.ok().ok()?;
        Some(buf[..size as usize].to_vec())
    }

    #[cfg(test)]
    pub fn set_binary(key: &str, name: &str, value: &[u8]) -> Result<(), String> {
        use windows::Win32::System::Registry::REG_BINARY;
        unsafe {
            let mut k = HKEY::default();
            RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(key), &mut k).ok().map_err(|e| e.to_string())?;
            let result = RegSetValueExW(k, &HSTRING::from(name), None, REG_BINARY, Some(value)).ok().map_err(|e| e.to_string());
            let _ = RegCloseKey(k);
            result
        }
    }

    /// A string value of HKCU\`key` (`name` "" is the key's default value).
    pub fn get(key: &str, name: &str) -> Option<String> {
        let mut size: u32 = 0;
        unsafe {
            RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, None, Some(&mut size)).ok().ok()?;
            let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
            let mut size = (buf.len() * 2) as u32;
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                &HSTRING::from(name),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()
            .ok()?;
            let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..len]))
        }
    }

    pub fn key_exists(key: &str) -> bool {
        unsafe {
            let mut handle = HKEY::default();
            let found = RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, KEY_READ, &mut handle).is_ok();
            if found {
                let _ = RegCloseKey(handle);
            }
            found
        }
    }

    pub fn set(key: &str, name: &str, value: &str) -> Result<(), String> {
        unsafe {
            let mut handle = HKEY::default();
            RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(key), &mut handle).ok().map_err(|e| e.to_string())?;
            let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            let result = RegSetValueExW(handle, &HSTRING::from(name), None, REG_SZ, Some(bytes)).ok().map_err(|e| e.to_string());
            let _ = RegCloseKey(handle);
            result
        }
    }

    pub fn delete_value(key: &str, name: &str) {
        unsafe {
            let mut handle = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, windows::Win32::System::Registry::KEY_SET_VALUE, &mut handle).is_ok() {
                let _ = RegDeleteValueW(handle, &HSTRING::from(name));
                let _ = RegCloseKey(handle);
            }
        }
    }

    /// Deletes HKCU\`key` with everything under it.
    pub fn delete_key(key: &str) {
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
            // RegDeleteTreeW empties the key; the key itself goes with its parent's handle.
            if let Some((parent, leaf)) = key.rsplit_once('\\') {
                let mut handle = HKEY::default();
                if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(parent), None, windows::Win32::System::Registry::KEY_ALL_ACCESS, &mut handle).is_ok() {
                    let _ = RegDeleteTreeW(handle, &HSTRING::from(leaf));
                    let _ = windows::Win32::System::Registry::RegDeleteKeyW(handle, &HSTRING::from(leaf));
                    let _ = RegCloseKey(handle);
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn get(_key: &str, _name: &str) -> Option<String> {
        None
    }
    pub fn get_binary(_key: &str, _name: &str) -> Option<Vec<u8>> {
        None
    }
    pub fn key_exists(_key: &str) -> bool {
        false
    }
    pub fn set(_key: &str, _name: &str, _value: &str) -> Result<(), String> {
        Ok(())
    }
    pub fn delete_value(_key: &str, _name: &str) {}
    pub fn delete_key(_key: &str) {}
}

pub use imp::*;
