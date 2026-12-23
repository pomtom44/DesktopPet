//! Start with Windows: a value under the current user's Run key that starts this EXE when
//! the user signs in. No admin rights are needed.

use std::path::Path;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{PCWSTR, w};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE_NAME: PCWSTR = w!("DesktopPet");

/// The command the Run value holds for `exe`: its path in quotes.
fn command_for(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// What the Run value holds now, if it exists.
fn current_command() -> Option<String> {
    let mut size = 0u32;
    // SAFETY: asks for the value's size in bytes only.
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&raw mut size),
        )
    };
    if found != ERROR_SUCCESS {
        return None;
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: `buffer` holds `size` bytes, as Windows reported.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    if read != ERROR_SUCCESS {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

/// Points the Run value at this EXE.
pub fn enable() -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Could not turn on Start with Windows: {e}"))?;
    let wide: Vec<u16> = command_for(&exe)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is a NUL-terminated string of the given byte length.
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        )
    };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!(
            "Could not turn on Start with Windows (error {}).",
            result.0
        ))
    }
}

/// Removes the Run value if it starts this EXE. A value that starts a copy somewhere else
/// stays, so turning the option off in a test copy does not affect the real one.
pub fn disable() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if current_command().is_some_and(|c| c.eq_ignore_ascii_case(&command_for(&exe))) {
        // SAFETY: deletes our own value under the current user's Run key.
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_the_quoted_path() {
        assert_eq!(
            command_for(Path::new(r"C:\Pets\DesktopPet.exe")),
            r#""C:\Pets\DesktopPet.exe""#
        );
    }
}
