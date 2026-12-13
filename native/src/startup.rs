//! Voluntary per-user startup. Changes only this application's named entry.
use std::{ffi::OsStr, io, mem::size_of_val, os::windows::ffi::OsStrExt, ptr::null_mut};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::*,
    },
};

const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("AgentManager.Desktop");
pub const TRAY_ARG: &str = "--startup";

fn command(path: &OsStr) -> io::Result<Vec<u16>> {
    let file: Vec<_> = path.encode_wide().collect();
    if file.is_empty()
        || file.len() > 260 - 3 - TRAY_ARG.len()
        || file.iter().any(|&c| c == 0 || c == 34)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Đường dẫn Agent Manager không hợp lệ hoặc quá dài.",
        ));
    }
    let mut line = vec![34];
    line.extend(file);
    line.extend([34, 32]);
    line.extend(TRAY_ARG.encode_utf16());
    line.push(0);
    Ok(line)
}

fn check(status: u32) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn read_enabled(key: *const u16) -> io::Result<bool> {
    let mut byte_count = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            NAME,
            RRF_RT_ANY,
            null_mut(),
            null_mut(),
            &mut byte_count,
        )
    };
    match status {
        ERROR_SUCCESS => Ok(true),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(false),
        other => check(other).map(|()| false),
    }
}

fn set_at(key: *const u16, value: Option<&[u16]>) -> io::Result<()> {
    let mut handle = null_mut();
    let status = unsafe {
        if value.is_some() {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key,
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut handle,
                null_mut(),
            )
        } else {
            RegOpenKeyExW(HKEY_CURRENT_USER, key, 0, KEY_SET_VALUE, &mut handle)
        }
    };
    if value.is_none() && matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(());
    }
    check(status)?;
    let handle = Key(handle);
    let status = unsafe {
        if let Some(line) = value {
            RegSetValueExW(
                handle.0,
                NAME,
                0,
                REG_SZ,
                line.as_ptr().cast(),
                size_of_val(line) as u32,
            )
        } else {
            RegDeleteValueW(handle.0, NAME)
        }
    };
    if value.is_none() && matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        Ok(())
    } else {
        check(status)
    }
}

pub fn enabled() -> io::Result<bool> {
    read_enabled(RUN)
}

pub fn set(enabled: bool) -> io::Result<()> {
    if !enabled {
        return set_at(RUN, None);
    }
    let path = std::env::current_exe()?;
    let line = command(path.as_os_str())?;
    set_at(RUN, Some(&line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_quotes_short_unicode_paths_and_rejects_invalid_paths() {
        let raw = r"D:\Thư mục Agent Manager\AgentManager.exe";
        let line = command(OsStr::new(raw)).unwrap();
        assert_eq!(line.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&line[..line.len() - 1]).unwrap(),
            format!("\"{raw}\" {TRAY_ARG}")
        );
        assert!(command(OsStr::new("not\"valid")).is_err());
        assert!(command(OsStr::new(&"a".repeat(259))).is_err());
    }

    #[test]
    fn registration_roundtrip_never_touches_windows_startup() {
        let tag = format!(
            "Software\\AgentManager.StartupTest.{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        struct TestKey(Vec<u16>);
        impl Drop for TestKey {
            fn drop(&mut self) {
                unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, self.0.as_ptr()) };
            }
        }
        let test_key = TestKey(tag.encode_utf16().chain([0]).collect());
        let key = test_key.0.as_ptr();
        assert!(!read_enabled(key).unwrap());
        let line = command(OsStr::new(r"D:\Example Name\App.exe")).unwrap();
        set_at(key, Some(&line)).unwrap();
        assert!(read_enabled(key).unwrap());
        let mut stored = [0_u16; 261];
        let mut bytes = size_of_val(&stored) as u32;
        check(unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                NAME,
                RRF_RT_REG_SZ,
                null_mut(),
                stored.as_mut_ptr().cast(),
                &mut bytes,
            )
        })
        .unwrap();
        assert_eq!(&stored[..bytes as usize / 2], &line);
        set_at(key, None).unwrap();
        assert!(!read_enabled(key).unwrap());
        set_at(key, None).unwrap();
    }
}
