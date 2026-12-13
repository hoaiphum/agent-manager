//! Current-user display choice only. No startup, Codex or system theme keys.
use super::*;
use windows_sys::Win32::{Graphics::Dwm::*, System::Registry::*};
const APP_KEY: *const u16 = w!("Software\\AgentManager.Desktop");
const VALUE: *const u16 = w!("DarkMode");

fn read_at(key: *const u16) -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE,
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    result == ERROR_SUCCESS && value == 1
}
fn write_at(key: *const u16, dark: bool) -> bool {
    let value = u32::from(dark);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE,
            REG_DWORD,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        ) == ERROR_SUCCESS
    }
}
pub fn initial(demo: bool) -> bool {
    !demo && read_at(APP_KEY)
}

pub unsafe fn toggle(hwnd: HWND) {
    let (demo, next) = STATE.with_borrow(|s| (s.demo, !s.dark));
    if !demo && !write_at(APP_KEY, next) {
        popup(
            hwnd,
            "Không lưu được giao diện",
            "Windows không lưu được tùy chọn cho người dùng hiện tại. Giao diện chưa thay đổi.",
            false,
        );
        return;
    }
    STATE.with_borrow_mut(|s| s.dark = next);
    apply(hwnd);
}

pub unsafe fn apply(hwnd: HWND) {
    let dark = STATE.with_borrow(|s| s.dark);
    let colors = paint::palette(dark);
    // Documented Win11 attributes. Rejection on an older DWM leaves its
    // native non-client frame intact. Never change Windows' global theme.
    for (attr, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(dark)),
        (
            DWMWA_CAPTION_COLOR,
            if dark {
                paint::rgb(colors.panel)
            } else {
                DWMWA_COLOR_DEFAULT
            },
        ),
        (
            DWMWA_TEXT_COLOR,
            if dark {
                paint::rgb(colors.ink)
            } else {
                DWMWA_COLOR_DEFAULT
            },
        ),
    ] {
        DwmSetWindowAttribute(
            hwnd,
            attr as u32,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        );
    }
    let list = GetDlgItem(hwnd, LIST);
    for (msg, color) in [
        (LVM_SETBKCOLOR, colors.panel),
        (LVM_SETTEXTBKCOLOR, colors.panel),
        (LVM_SETTEXTCOLOR, colors.ink),
    ] {
        SendMessageW(list, msg, 0, paint::rgb(color) as isize);
    }
    let menu = GetMenu(hwnd);
    if !menu.is_null() {
        style_menu(menu, &[MENU_BAR], dark);
        let config = GetSubMenu(menu, 0);
        if !config.is_null() {
            style_menu(config, &[STARTUP, DARK_MODE], dark);
            CheckMenuItem(
                config,
                DARK_MODE as u32,
                MF_BYCOMMAND | if dark { MF_CHECKED } else { MF_UNCHECKED },
            );
        }
        DrawMenuBar(hwnd);
    }
    RedrawWindow(
        hwnd,
        null(),
        null_mut(),
        RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN | RDW_UPDATENOW,
    );
}

pub unsafe fn style_menu(menu: HMENU, items: &[i32], dark: bool) {
    let bg = if dark {
        STATE.with_borrow(|s| s.dark_brush)
    } else {
        GetSysColorBrush(COLOR_MENU)
    };
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND,
        hbrBack: bg,
        ..Default::default()
    };
    SetMenuInfo(menu, &info);
    for (i, id) in items.iter().enumerate() {
        // Keep the original strings, IDs, check states and menu navigation.
        let item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_DATA,
            fType: if dark { MFT_OWNERDRAW } else { MFT_STRING },
            dwItemData: *id as usize,
            ..Default::default()
        };
        SetMenuItemInfoW(menu, i as u32, 1, &item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preference_is_reversible_in_an_isolated_key() {
        let key = wide(&format!(
            "Software\\AgentManager.ThemeTest.{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        struct TempKey(Vec<u16>);
        impl Drop for TempKey {
            fn drop(&mut self) {
                unsafe {
                    RegDeleteKeyW(HKEY_CURRENT_USER, self.0.as_ptr());
                }
            }
        }
        let temp = TempKey(key);
        let path = temp.0.as_ptr();
        assert!(!read_at(path));
        assert!(write_at(path, true));
        assert!(read_at(path));
        assert!(write_at(path, false));
        assert!(!read_at(path));
        assert!(!initial(true));
    }
}
