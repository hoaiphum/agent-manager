//! Single UI thread. Only this module handles HWNDs; network calls and disk
//! changes run in a worker. Its channel never includes raw authentication data.
use crate::{
    quota,
    vault::{self, Action, Identity, Row, Snapshot},
};
use std::{
    cell::RefCell,
    mem::size_of,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, TryRecvError},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
};
#[path = "appearance.rs"]
mod appearance;
#[path = "paint.rs"]
mod paint;
const MASK: i32 = 100;
const REFRESH: i32 = 101;
const SAVE: i32 = 102;
const ADD: i32 = 103;
const USAGE: i32 = 104;
const SEARCH: i32 = 105;
const FILTER: i32 = 106;
const LIST: i32 = 107;
const DETAILS: i32 = 108;
const DELETE: i32 = 109;
const SWITCH: i32 = 110;
const STARTUP: i32 = 201;
const DARK_MODE: i32 = 202;
const MENU_BAR: i32 = 203;
const HEADER: i32 = 204;
const FILTERS: [&str; 4] = ["Tất cả", "Đã lưu", "Còn ít (≤ 20%)", "Cần kiểm tra"];
const TITLES: [&str; 5] = [
    "Tài khoản",
    "Gói",
    "5 giờ còn lại",
    "7 ngày còn lại",
    "Trạng thái",
];
const SELECTION: u32 = WM_APP + 1;
const REBUILD: u32 = WM_APP + 2;
const TRAY_EVENT: u32 = WM_APP + 3;
const TRAY_OPEN: u32 = WM_APP + 4;
const TRAY_RETRY: usize = 3;
const TRAY_ID: u32 = 1;
const APP_CLASS: windows_sys::core::PCWSTR = w!("AgentManagerRust");
const REAL_TITLE: windows_sys::core::PCWSTR = w!("Agent Manager | Codex");
const COMPLETE: usize = 1;
const CLOCK: usize = 2;
type Loaded = quota::Result<Snapshot>;
const ADD_CANCELLED: &str = "Đã dừng chờ đăng nhập.";
const ADD_EXPIRED: &str =
    "Chưa thấy phiên mới sau 3 phút. Bạn có thể bấm Thêm tài khoản để thử lại.";

enum AddStage {
    Ready,
    Saved,
}
struct AddWait {
    cancel: mpsc::Sender<()>,
    progress: Receiver<AddStage>,
    cancelling: bool,
}

// Each non-shared HICON is owned for exactly as long as this monitor's scale.
// LoadImageW can pick the native-resolution frame from the embedded ICO.
const APP_ICON: *const u16 = 101usize as *const u16;

#[derive(Default)]
struct Icons {
    small: HICON,
    large: HICON,
}
impl Icons {
    unsafe fn load(dpi: i32) -> Self {
        let instance = GetModuleHandleW(null());
        let load = |n: i32| {
            let size = scale(n, dpi);
            LoadImageW(instance, APP_ICON, IMAGE_ICON, size, size, LR_DEFAULTCOLOR)
        };
        Self {
            small: load(16),
            large: load(32),
        }
    }
}
impl Drop for Icons {
    fn drop(&mut self) {
        for icon in [self.small, self.large] {
            if !icon.is_null() {
                unsafe {
                    DestroyIcon(icon);
                }
            }
        }
    }
}
unsafe fn update_icons(hwnd: HWND, d: i32) {
    let next = Icons::load(d);
    if next.small.is_null() || next.large.is_null() {
        return;
    }
    SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, next.small as isize);
    SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, next.large as isize);
    STATE.with_borrow_mut(|state| state.icons = next);
}

struct State {
    dark: bool,
    dark_brush: HBRUSH,
    demo: bool,
    masked: bool,
    stale: bool,
    snapshot: Snapshot,
    visible: Vec<usize>,
    rx: Option<Receiver<Loaded>>,
    add_wait: Option<AddWait>,
    note: String,
    success: String,
    changing: bool,
    sort: i32,
    desc: bool,
    font: HFONT,
    icons: Icons,
    search_focus: bool,
    tray: bool,
    taskbar_created: u32,
    opened: bool,
}
impl State {
    fn new() -> Self {
        Self {
            dark: false,
            dark_brush: null_mut(),
            demo: false,
            masked: false,
            stale: false,
            snapshot: Snapshot {
                rows: vec![],
                skipped: 0,
                checked: 0,
            },
            visible: vec![],
            rx: None,
            add_wait: None,
            note: String::new(),
            success: String::new(),
            changing: false,
            sort: -1,
            desc: false,
            font: null_mut(),
            icons: Icons::default(),
            search_focus: false,
            tray: false,
            taskbar_created: 0,
            opened: false,
        }
    }
    fn name(&self, row: &Row) -> String {
        if self.masked {
            let n = self
                .snapshot
                .rows
                .iter()
                .position(|a| a.key == row.key)
                .unwrap_or_default();
            format!("Tài khoản {}", n + 1)
        } else {
            row.key.email.clone()
        }
    }
    fn loading(&self) -> bool {
        self.rx.is_some()
    }
    fn limit(r: &Row, k: usize) -> f64 {
        r.quota
            .ok()
            .and_then(|q| q.limits[k])
            .map_or(-1., |l| l.remaining)
    }
    fn filter(&mut self, text: &str, choice: isize) {
        let q = text.trim().to_lowercase();
        let mut indices: Vec<_> = self
            .snapshot
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                if !format!("{} {}", self.name(r), r.plan)
                    .to_lowercase()
                    .contains(&q)
                {
                    return None;
                }
                let include = match choice {
                    1 => r.saved,
                    2 => (0..2).any(|k| (0.0..=20.).contains(&Self::limit(r, k))),
                    3 => r.quota.is_err() || r.quota.is_ok_and(|q| q.blocked),
                    _ => true,
                };
                include.then_some(i)
            })
            .collect();
        if self.sort >= 0 {
            indices.sort_by(|&i, &j| {
                let (a, b) = (&self.snapshot.rows[i], &self.snapshot.rows[j]);
                let order = match self.sort {
                    0 => self.name(a).cmp(&self.name(b)),
                    1 => a.plan.cmp(&b.plan),
                    2 | 3 => Self::limit(a, self.sort as usize - 2)
                        .total_cmp(&Self::limit(b, self.sort as usize - 2)),
                    _ => a.active.cmp(&b.active).then(a.saved.cmp(&b.saved)),
                };
                if self.desc {
                    order.reverse()
                } else {
                    order
                }
            });
        }
        self.visible = indices;
    }
    fn columns(&self, row: &Row) -> [String; 5] {
        let limit = |k: usize| {
            row.quota
                .ok()
                .and_then(|q| q.limits[k])
                .map(|l| l.percent())
                .unwrap_or_else(|| "—".into())
        };
        let status = match row.quota {
            Err(msg) => msg,
            Ok(q) if q.blocked => "Đã giới hạn",
            Ok(_) if row.active && !row.saved => "Đang dùng · chưa lưu",
            Ok(_) if row.active => "Đang dùng",
            Ok(_) if row.legacy => "Bản JSON",
            Ok(_) => "Đã lưu",
        };
        [
            self.name(row),
            plan_label(row),
            limit(0),
            limit(1),
            status.to_string(),
        ]
    }
}
thread_local! {static STATE:RefCell<State>=RefCell::new(State::new());}

fn plan_label(row: &Row) -> String {
    row.plan.to_uppercase()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn scale(value: i32, dpi: i32) -> i32 {
    (value * dpi + 48) / 96
}
unsafe fn dpi(hwnd: HWND) -> i32 {
    (GetDpiForWindow(hwnd) as i32).max(96)
}
unsafe fn dimensions(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    GetClientRect(hwnd, &mut r);
    let d = dpi(hwnd);
    ((r.right * 96 + d / 2) / d, (r.bottom * 96 + d / 2) / d)
}
unsafe fn read_text(hwnd: HWND) -> String {
    let mut bytes = vec![0u16; GetWindowTextLengthW(hwnd).clamp(0, 1024) as usize + 1];
    let n = GetWindowTextW(hwnd, bytes.as_mut_ptr(), bytes.len() as i32);
    String::from_utf16_lossy(&bytes[..n.max(0) as usize])
}
unsafe fn popup(hwnd: HWND, title: &str, text: &str, confirm: bool) -> bool {
    let flags = if confirm {
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION
    } else {
        MB_OK | MB_ICONINFORMATION
    };
    MessageBoxW(hwnd, wide(text).as_ptr(), wide(title).as_ptr(), flags) == IDYES
}
unsafe fn update_startup_menu(hwnd: HWND) {
    let menu = GetMenu(hwnd);
    if menu.is_null() {
        return;
    }
    let config = GetSubMenu(menu, 0);
    if config.is_null() {
        return;
    }
    let enabled = if STATE.with_borrow(|s| s.demo) {
        None
    } else {
        crate::startup::enabled().ok()
    };
    EnableMenuItem(
        config,
        STARTUP as u32,
        MF_BYCOMMAND
            | if enabled.is_some() {
                MF_ENABLED
            } else {
                MF_GRAYED
            },
    );
    CheckMenuItem(
        config,
        STARTUP as u32,
        MF_BYCOMMAND
            | if enabled == Some(true) {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
    );
}

unsafe fn add_settings_menu(hwnd: HWND) {
    let menu = CreateMenu();
    let config = CreatePopupMenu();
    if menu.is_null() || config.is_null() {
        if !menu.is_null() {
            DestroyMenu(menu);
        }
        if !config.is_null() {
            DestroyMenu(config);
        }
        return;
    }
    if AppendMenuW(
        config,
        MF_STRING,
        STARTUP as usize,
        w!("Khởi động cùng Windows"),
    ) == 0
        || AppendMenuW(config, MF_STRING, DARK_MODE as usize, w!("Chế độ tối")) == 0
        || AppendMenuW(menu, MF_POPUP, config as usize, w!("&Cài đặt")) == 0
    {
        DestroyMenu(config);
        DestroyMenu(menu);
        return;
    }
    if SetMenu(hwnd, menu) == 0 {
        DestroyMenu(menu);
        return;
    }
    update_startup_menu(hwnd);
}

unsafe fn change_startup(hwnd: HWND) {
    if STATE.with_borrow(|s| s.demo) {
        return;
    }
    let result = crate::startup::enabled().and_then(|current| {
        let next = !current;
        crate::startup::set(next)?;
        if crate::startup::enabled()? != next {
            return Err(std::io::Error::other("Windows chưa ghi nhận thay đổi."));
        }
        Ok(next)
    });
    update_startup_menu(hwnd);
    match result {
        Ok(true) => {
            popup(hwnd, "Đã đăng ký khởi động", "Agent Manager sẽ hiện ở khay hệ thống khi bạn đăng nhập Windows, nếu mục này được cho phép trong Cài đặt khởi động của Windows.", false);
        }
        Ok(false) => {
            popup(
                hwnd,
                "Đã tắt khởi động",
                "Agent Manager sẽ không tự mở khi bạn đăng nhập Windows.",
                false,
            );
        }
        Err(error) => {
            popup(
                hwnd,
                "Không đổi được tùy chọn",
                &format!(
                    "Không cập nhật được tùy chọn khởi động cho tài khoản Windows này.\n\n{error}"
                ),
                false,
            );
        }
    }
}

// BS_OWNERDRAW doesn't invalidate on hover. Keep default mouse capture,
// keyboard navigation and click handling in the system BUTTON procedure.
unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE if GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 0 => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            if TrackMouseEvent(&mut track) != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_MOUSELEAVE => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(button_proc), 1);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn create(hwnd: HWND) {
    let instance = GetModuleHandleW(null());
    for (id, name) in [
        (MASK, "Ẩn email"),
        (REFRESH, "Làm mới"),
        (SAVE, "Lưu phiên"),
        (ADD, "Thêm tài khoản"),
        (USAGE, "Tùy chọn reset"),
        (SEARCH, ""),
        (FILTER, ""),
        (LIST, ""),
        (DETAILS, "Chi tiết"),
        (DELETE, "Xóa bản lưu"),
        (SWITCH, "Chuyển tài khoản"),
    ] {
        let (class, style, ex) = match id {
            SEARCH => (w!("EDIT"), ES_AUTOHSCROLL as u32, 0),
            FILTER => (w!("COMBOBOX"), CBS_DROPDOWNLIST as u32 | WS_VSCROLL, 0),
            LIST => (
                WC_LISTVIEWW,
                LVS_REPORT | LVS_SHOWSELALWAYS | LVS_SINGLESEL,
                0,
            ),
            _ => (w!("BUTTON"), BS_OWNERDRAW as u32, 0),
        };
        let control = CreateWindowExW(
            ex,
            class,
            wide(name).as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | style,
            0,
            0,
            1,
            1,
            hwnd,
            id as usize as HMENU,
            instance,
            null(),
        );
        if !matches!(id, SEARCH | FILTER | LIST) && !control.is_null() {
            SetWindowSubclass(control, Some(button_proc), 1, 0);
        }
    }
    let search = GetDlgItem(hwnd, SEARCH);
    SendMessageW(
        search,
        EM_SETCUEBANNER,
        1,
        w!("Tìm theo email hoặc gói…") as isize,
    );
    SendMessageW(search, EM_SETLIMITTEXT, 256, 0);
    SendMessageW(search, EM_SETMARGINS, 3, 0);
    for text in FILTERS {
        SendDlgItemMessageW(hwnd, FILTER, CB_ADDSTRING, 0, wide(text).as_ptr() as isize);
    }
    SendDlgItemMessageW(hwnd, FILTER, CB_SETCURSEL, 0, 0);
    let list = GetDlgItem(hwnd, LIST);
    let extras = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP;
    SendMessageW(
        list,
        LVM_SETEXTENDEDLISTVIEWSTYLE,
        extras as usize,
        extras as isize,
    );
    for (i, label) in TITLES.iter().enumerate() {
        let mut title = wide(label);
        let col = LVCOLUMNW {
            mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
            fmt: if matches!(i, 2 | 3) {
                LVCFMT_CENTER
            } else {
                LVCFMT_LEFT
            },
            pszText: title.as_mut_ptr(),
            cx: 100,
            ..Default::default()
        };
        SendMessageW(
            list,
            LVM_INSERTCOLUMNW,
            i,
            (&col as *const LVCOLUMNW) as isize,
        );
    }
    let header = SendMessageW(list, LVM_GETHEADER, 0, 0) as HWND;
    for (child, id) in [
        (header, HEADER),
        (search, SEARCH),
        (GetDlgItem(hwnd, FILTER), FILTER),
    ] {
        if !child.is_null() {
            SetWindowSubclass(child, Some(paint::control_proc), id as usize, 0);
        }
    }
    ShowWindow(list, SW_HIDE);
    set_fonts(hwnd);
    layout(hwnd);
    SetTimer(hwnd, CLOCK, 30_000, None);
}
unsafe fn set_fonts(hwnd: HWND) {
    let d = dpi(hwnd);
    update_icons(hwnd, d);
    let f = paint::font(d, 14, 400);
    for id in MASK..=SWITCH {
        SendDlgItemMessageW(hwnd, id, WM_SETFONT, f as usize, 1);
    }
    let old = STATE.with_borrow_mut(|s| std::mem::replace(&mut s.font, f));
    if !old.is_null() {
        DeleteObject(old);
    }
    SendDlgItemMessageW(
        hwnd,
        FILTER,
        CB_SETITEMHEIGHT,
        usize::MAX,
        scale(26, d) as isize,
    );
    SendDlgItemMessageW(hwnd, FILTER, CB_SETITEMHEIGHT, 0, scale(26, d) as isize);
}
// Coordinates shared by the native children and the GDI background, in DIPs.
// Leave enough room at minimum height for the header and four complete rows.
#[derive(Clone, Copy)]
struct Layout {
    pad: i32,
    rail: i32,
    panel: i32,
    panel_end: i32,
    tools: i32,
    list: i32,
    footer: i32,
    row: i32,
}
impl Layout {
    fn new(width: i32, height: i32) -> Self {
        let compact = height < 610;
        let pad = if width < 930 { 18 } else { 24 };
        let (rail, panel, panel_end, list, foot, row) = if compact {
            (56, 100, 222, 278, 60, 35)
        } else {
            (62, 118, 258, 324, 68, 41)
        };
        Self {
            pad,
            rail,
            panel,
            panel_end,
            tools: (panel_end + list) / 2,
            list,
            footer: height - foot,
            row,
        }
    }
}

unsafe fn row_height(hwnd: HWND, target: i32) {
    let list = GetDlgItem(hwnd, LIST);
    let old = SendMessageW(list, LVM_GETIMAGELIST, LVSIL_SMALL as usize, 0) as HIMAGELIST;
    if old != 0 {
        let (mut x, mut y) = (0, 0);
        if ImageList_GetIconSize(old, &mut x, &mut y) != 0 && y == target {
            return;
        }
    }
    let images = ImageList_Create(1, target, ILC_COLOR32, 1, 1);
    if images != 0 {
        let prev = SendMessageW(
            list,
            LVM_SETIMAGELIST,
            LVSIL_SMALL as usize,
            images as isize,
        );
        if prev != 0 {
            ImageList_Destroy(prev as HIMAGELIST);
        }
    }
}

unsafe fn columns(hwnd: HWND) {
    // When the previous width triggered a horizontal scrollbar, the vertical
    // scrollbar can disappear as the columns fit. Reclaim that gutter once.
    let list = GetDlgItem(hwnd, LIST);
    let mut area = RECT::default();
    GetClientRect(list, &mut area);
    set_column_widths(list, area.right);
    let old_width = area.right;
    GetClientRect(list, &mut area);
    if area.right != old_width {
        set_column_widths(list, area.right);
    }
}
unsafe fn set_column_widths(list: HWND, width: i32) {
    if width <= 0 {
        return;
    }
    let name = width * 32 / 100;
    let plan = width * 10 / 100;
    let qty = width * 17 / 100;
    for (i, pixels) in [name, plan, qty, qty, width - name - plan - qty * 2]
        .into_iter()
        .enumerate()
    {
        if SendMessageW(list, LVM_GETCOLUMNWIDTH, i, 0) != pixels as isize {
            SendMessageW(list, LVM_SETCOLUMNWIDTH, i, pixels as isize);
        }
    }
}

unsafe fn sort_indicator(list: HWND) {
    let header = SendMessageW(list, LVM_GETHEADER, 0, 0) as HWND;
    if header.is_null() {
        return;
    }
    let (idx, desc) = STATE.with_borrow(|s| (s.sort, s.desc));
    for i in 0..5 {
        let mut item = HDITEMW {
            mask: HDI_FORMAT,
            ..Default::default()
        };
        if SendMessageW(
            header,
            HDM_GETITEMW,
            i,
            (&mut item as *mut HDITEMW) as isize,
        ) == 0
        {
            continue;
        }
        item.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
        if i as i32 == idx {
            item.fmt |= if desc { HDF_SORTDOWN } else { HDF_SORTUP };
        }
        SendMessageW(header, HDM_SETITEMW, i, (&item as *const HDITEMW) as isize);
    }
}

unsafe fn layout(hwnd: HWND) {
    if GetDlgItem(hwnd, LIST).is_null() {
        return;
    }
    let d = dpi(hwnd);
    let (width, height) = dimensions(hwnd);
    let u = |i| scale(i, d);
    let l = Layout::new(width, height);
    let right = width - l.pad;
    let item = |id, x, y, ww, hh| {
        (
            GetDlgItem(hwnd, id),
            u(x),
            u(y),
            u(x + ww) - u(x),
            u(y + hh) - u(y),
        )
    };
    let y = (l.rail - 34) / 2;
    let filter = GetDlgItem(hwnd, FILTER);
    let mut rect = RECT::default();
    GetWindowRect(filter, &mut rect);
    let mut combo_h = rect.bottom - rect.top;
    // Match the EDIT frame using the actual theme-dependent native insets.
    let current = SendMessageW(filter, CB_GETITEMHEIGHT, usize::MAX, 0);
    if current > 0 && combo_h != u(32) {
        let fit = current + (u(32) - combo_h) as isize;
        if fit >= u(19) as isize {
            SendMessageW(filter, CB_SETITEMHEIGHT, usize::MAX, fit);
            GetWindowRect(filter, &mut rect);
            combo_h = rect.bottom - rect.top;
        }
    }
    let foot_y = (l.footer + height) / 2 - 17;
    let positions = [
        item(MASK, right - 503, y, 114, 34),
        item(REFRESH, right - 385, y, 104, 34),
        item(SAVE, right - 269, y, 108, 34),
        item(ADD, right - 153, y, 153, 34),
        item(USAGE, right - 153, (l.rail + l.panel) / 2 - 16, 153, 32),
        // The parent paints the borderless EDIT's outline and magnifier.
        item(SEARCH, right - 408, l.tools - 10, 222, 21),
        (
            filter,
            u(right - 166),
            u(l.tools) - combo_h / 2,
            u(166),
            u(200),
        ),
        item(
            LIST,
            l.pad,
            l.list,
            width - l.pad * 2,
            (l.footer - l.list).max(48),
        ),
        item(DETAILS, right - 387, foot_y, 84, 34),
        item(DELETE, right - 295, foot_y, 123, 34),
        item(SWITCH, right - 164, foot_y, 164, 34),
    ];

    // Moving one owner-drawn child at a time can copy its old pixels into
    // another position during live resize. Move the group without copying or
    // painting, then invalidate both the parent and all child windows.
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOCOPYBITS;
    let mut batch = BeginDeferWindowPos(positions.len() as i32);
    for &(child, x, y, w, h) in &positions {
        if batch.is_null() {
            break;
        }
        batch = DeferWindowPos(batch, child, null_mut(), x, y, w, h, flags);
    }
    if batch.is_null() || EndDeferWindowPos(batch) == 0 {
        for (child, x, y, w, h) in positions {
            SetWindowPos(child, null_mut(), x, y, w, h, flags);
        }
    }
    row_height(hwnd, u(l.row));
    columns(hwnd);
    RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
}

unsafe fn selected(hwnd: HWND) -> Option<Row> {
    let n = SendDlgItemMessageW(
        hwnd,
        LIST,
        LVM_GETNEXTITEM,
        usize::MAX,
        LVNI_SELECTED as isize,
    );
    if n < 0 {
        return None;
    }
    STATE.with_borrow(|s| {
        s.visible
            .get(n as usize)
            .and_then(|&i| s.snapshot.rows.get(i))
            .cloned()
    })
}
unsafe fn buttons(hwnd: HWND) {
    let row = selected(hwnd);
    let (free, mutable, active, waiting, cancelling) = STATE.with_borrow(|s| {
        (
            !s.loading(),
            !s.loading() && !s.stale,
            s.snapshot.active().is_some(),
            s.add_wait.is_some(),
            s.add_wait.as_ref().is_some_and(|a| a.cancelling),
        )
    });
    for (id, on) in [
        (REFRESH, free),
        (ADD, free || (waiting && !cancelling)),
        (SAVE, mutable && active),
        (DETAILS, row.is_some()),
        (DELETE, mutable && row.as_ref().is_some_and(|r| r.saved)),
        (
            SWITCH,
            mutable && row.as_ref().is_some_and(|r| r.saved && !r.active),
        ),
    ] {
        EnableWindow(GetDlgItem(hwnd, id), on as i32);
    }
}
unsafe fn rebuild(hwnd: HWND) {
    let query = read_text(GetDlgItem(hwnd, SEARCH));
    let choice = SendDlgItemMessageW(hwnd, FILTER, CB_GETCURSEL, 0, 0);
    let rows = STATE.with_borrow_mut(|s| {
        s.filter(&query, choice);
        s.visible
            .iter()
            .map(|&idx| s.columns(&s.snapshot.rows[idx]))
            .collect::<Vec<_>>()
    });
    let list = GetDlgItem(hwnd, LIST);
    SendMessageW(list, WM_SETREDRAW, 0, 0);
    SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
    for (n, cells) in rows.iter().enumerate() {
        for (j, text) in cells.iter().enumerate() {
            let mut s = wide(text);
            let item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: n as i32,
                iSubItem: j as i32,
                pszText: s.as_mut_ptr(),
                ..Default::default()
            };
            SendMessageW(
                list,
                if j == 0 {
                    LVM_INSERTITEMW
                } else {
                    LVM_SETITEMTEXTW
                },
                n,
                (&item as *const LVITEMW) as isize,
            );
        }
    }
    if !rows.is_empty() {
        let item = LVITEMW {
            state: LVIS_SELECTED | LVIS_FOCUSED,
            stateMask: LVIS_SELECTED | LVIS_FOCUSED,
            ..Default::default()
        };
        SendMessageW(
            list,
            LVM_SETITEMSTATE,
            0,
            (&item as *const LVITEMW) as isize,
        );
        SendMessageW(list, LVM_ENSUREVISIBLE, 0, 0);
    }
    SendMessageW(list, WM_SETREDRAW, 1, 0);
    ShowWindow(list, if rows.is_empty() { SW_HIDE } else { SW_SHOWNA });
    columns(hwnd);
    InvalidateRect(list, null(), 1);
    InvalidateRect(hwnd, null(), 0);
    buttons(hwnd);
}

unsafe fn start(hwnd: HWND, op: Option<(Action, Identity)>, success: &str) {
    if STATE.with_borrow(State::loading) {
        return;
    }
    if STATE.with_borrow(|s| s.demo) {
        STATE.with_borrow_mut(|s| {
            if let Some((action, key)) = op {
                s.snapshot.simulate(action, &key);
            }
            s.snapshot.checked = quota::now();
            s.note = "Dữ liệu mẫu · Không thay đổi phiên thật.".into();
        });
        rebuild(hwnd);
        return;
    }
    let (tx, rx) = mpsc::channel();
    let expected = STATE.with_borrow_mut(|s| {
        s.rx = Some(rx);
        s.changing = op.is_some();
        s.success = success.into();
        s.note = if s.changing {
            "Đang cập nhật phiên…".into()
        } else {
            "Đang kiểm tra hạn mức…".into()
        };
        s.snapshot.active().map(|r| r.key.clone())
    });
    buttons(hwnd);
    InvalidateRect(hwnd, null(), 0);
    SetTimer(hwnd, COMPLETE, 125, None);
    std::thread::spawn(move || {
        let outcome = vault::home().and_then(|home| {
            if let Some((act, key)) = op {
                vault::change(&home, act, &key, expected.as_ref())?;
            }
            vault::load(&home)
        });
        let _ = tx.send(outcome);
    });
}
unsafe fn add_account(hwnd: HWND) {
    let cancelling = STATE.with_borrow_mut(|s| {
        if let Some(wait) = &mut s.add_wait {
            wait.cancelling = true;
            let _ = wait.cancel.send(());
            s.note = "Đang dừng chờ đăng nhập…".into();
            true
        } else {
            false
        }
    });
    if cancelling {
        buttons(hwnd);
        InvalidateRect(hwnd, null(), 0);
        return;
    }
    if STATE.with_borrow(State::loading) {
        return;
    }
    if STATE.with_borrow(|s| s.demo) {
        STATE.with_borrow_mut(|s| {
            s.snapshot.simulate_add();
            s.note = "Đã tự lưu tài khoản mẫu. Không thay đổi phiên thật.".into();
        });
        rebuild(hwnd);
        return;
    }

    let (done, done_rx) = mpsc::channel();
    let (progress, progress_rx) = mpsc::channel();
    let (cancel, cancel_rx) = mpsc::channel();
    STATE.with_borrow_mut(|s| {
        s.rx = Some(done_rx);
        s.add_wait = Some(AddWait {
            cancel,
            progress: progress_rx,
            cancelling: false,
        });
        s.changing = false;
        s.success = "Đã tự lưu phiên mới bằng Windows DPAPI.".into();
        s.note = "Đang lưu phiên hiện tại để chuẩn bị thêm tài khoản…".into();
    });
    SetWindowTextW(GetDlgItem(hwnd, ADD), w!("Hủy chờ"));
    buttons(hwnd);
    InvalidateRect(hwnd, null(), 0);
    SetTimer(hwnd, COMPLETE, 125, None);

    std::thread::spawn(move || {
        let result = (|| -> Loaded {
            use std::time::{Duration, Instant};
            let stopped = || !matches!(cancel_rx.try_recv(), Err(TryRecvError::Empty));
            if stopped() {
                return Err(ADD_CANCELLED);
            }
            let home = vault::home()?;
            let pending = vault::PendingAdd::begin(&home)?;
            let _ = progress.send(AddStage::Ready);
            let deadline = Instant::now() + Duration::from_secs(180);
            loop {
                if stopped() {
                    return Err(ADD_CANCELLED);
                }
                if Instant::now() >= deadline {
                    return Err(ADD_EXPIRED);
                }
                let mut cancelled_before_save = false;
                if pending.save_if_new(&home, || {
                    cancelled_before_save = stopped();
                    cancelled_before_save
                })? {
                    let _ = progress.send(AddStage::Saved);
                    return vault::load(&home);
                }
                if cancelled_before_save {
                    return Err(ADD_CANCELLED);
                }
                match cancel_rx.recv_timeout(Duration::from_millis(500)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    _ => return Err(ADD_CANCELLED),
                }
            }
        })();
        let _ = done.send(result);
    });
}

unsafe fn poll(hwnd: HWND) {
    let mut progress_changed = false;
    let mut add_button_reset = false;
    STATE.with_borrow_mut(|s| {
        while let Some(stage) = s.add_wait.as_ref().and_then(|a| a.progress.try_recv().ok()) {
            match stage {
                AddStage::Ready if !s.add_wait.as_ref().is_some_and(|a| a.cancelling) => {
                    s.note = "Đăng nhập trong Codex. App sẽ tự lưu phiên mới (3 phút).".into();
                    progress_changed = true;
                }
                AddStage::Saved => {
                    s.add_wait = None;
                    s.note = "Đã tự lưu phiên mới. Đang cập nhật danh sách…".into();
                    add_button_reset = true;
                    progress_changed = true;
                }
                _ => {}
            }
        }
    });
    if add_button_reset {
        SetWindowTextW(GetDlgItem(hwnd, ADD), w!("Thêm tài khoản"));
    }
    if progress_changed {
        buttons(hwnd);
        InvalidateRect(hwnd, null(), 0);
    }

    let done = STATE.with_borrow_mut(|s| {
        let Some(rx) = &s.rx else {
            return false;
        };
        let outcome = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err("Không nhận được kết quả. Hãy làm mới."),
        };
        s.rx = None;
        s.add_wait = None;
        s.changing = false;
        match outcome {
            Ok(snapshot) => {
                s.note = if snapshot.skipped > 0 {
                    format!(
                        "Bỏ qua {} tệp không đọc được. {}",
                        snapshot.skipped, s.success
                    )
                } else if !s.success.is_empty() {
                    s.success.clone()
                } else if snapshot.rows.iter().any(|r| r.legacy) {
                    "Có bản JSON chưa được mã hóa.".into()
                } else {
                    "F5: Làm mới    •    Ctrl+F: Tìm    •    Ctrl+H: Ẩn email".into()
                };
                s.snapshot = snapshot;
                s.stale = false;
            }
            Err(message @ (ADD_CANCELLED | ADD_EXPIRED)) => {
                s.note = message.into();
            }
            Err(message) => {
                s.note = message.into();
                s.stale = true;
            }
        }
        true
    });
    if done {
        KillTimer(hwnd, COMPLETE);
        SetWindowTextW(GetDlgItem(hwnd, ADD), w!("Thêm tài khoản"));
        rebuild(hwnd);
        let alert = STATE.with_borrow(|s| {
            (s.stale && s.note != ADD_CANCELLED && s.note != ADD_EXPIRED).then(|| s.note.clone())
        });
        if let Some(msg) = alert {
            popup(hwnd, "Cần kiểm tra phiên", &msg, false);
        }
    }
}
unsafe fn details(hwnd: HWND) {
    let Some(row) = selected(hwnd) else { return };
    let mut text = STATE.with_borrow(|s| {
        format!(
            "{}  ·  {}\nID: {}",
            s.name(&row),
            plan_label(&row),
            if s.masked { "Đã ẩn" } else { &row.key.id }
        )
    });
    if row.active {
        text.push_str("\nĐây là phiên đang dùng.");
    }
    if row.legacy {
        text.push_str("\nCòn bản JSON chưa mã hóa trên máy.");
    } else if row.saved {
        text.push_str("\nĐã lưu trên máy.");
    }
    match row.quota {
        Err(e) => text.push_str(&format!("\n\n{e}")),
        Ok(q) => {
            for (label, limit) in ["5 giờ", "7 ngày"].into_iter().zip(q.limits) {
                if let Some(l) = limit {
                    text.push_str(&format!(
                        "\n\n{label}: còn {}\n{}",
                        l.percent(),
                        l.delay(quota::now())
                    ));
                    if let Some(at) = l.reset {
                        text.push_str(&format!(" ({})", quota::local(at)));
                    }
                } else {
                    text.push_str(&format!("\n\n{label}: chưa có dữ liệu"));
                }
            }
        }
    }
    popup(hwnd, "Chi tiết tài khoản", &text, false);
}
unsafe fn action(hwnd: HWND, id: i32) {
    if STATE.with_borrow(|s| s.loading() || s.stale) {
        return;
    }
    let row = if id == SAVE {
        STATE.with_borrow(|s| s.snapshot.active().cloned())
    } else {
        selected(hwnd)
    };
    let Some(row) = row else {
        return;
    };
    let (name, demo) = STATE.with_borrow(|s| (s.name(&row), s.demo));
    let (act,title,desc,success)=match id{
        SAVE=>(Action::Save,"Lưu phiên?", "Tạo hoặc cập nhật bản lưu được Windows bảo vệ cho người dùng hiện tại. Bản JSON cũ (nếu có) không bị xóa.", "Đã lưu phiên bằng Windows DPAPI."),
        SWITCH if row.saved&&!row.active=>(Action::Switch,"Chuyển tài khoản?", "Hãy lưu công việc và đóng Codex trước khi chọn Yes. Phiên hiện tại sẽ được sao lưu rồi thay bằng tài khoản đã chọn. Sau đó hãy tự mở lại Codex.", "Đã chuyển phiên. Hãy mở lại Codex."),
        DELETE if row.saved=>(Action::Remove,"Xóa bản lưu?", "Xóa tất cả bản lưu của tài khoản này trên máy, kể cả bản JSON cũ. Không xóa tài khoản OpenAI hay phiên đang dùng. Thao tác này không thể hoàn tác.", "Đã xóa bản lưu."),
        _=>return
    };
    let note = if demo {
        "Bản thử chỉ thay đổi dữ liệu mô phỏng."
    } else {
        desc
    };
    if popup(hwnd, title, &format!("{name}\n\n{note}"), true) {
        start(hwnd, Some((act, row.key)), success);
    }
}
unsafe fn command(hwnd: HWND, id: i32) {
    match id{
        STARTUP=>change_startup(hwnd),
        DARK_MODE=>appearance::toggle(hwnd),
        REFRESH=>start(hwnd,None,""),
        MASK=>{
            let masked=STATE.with_borrow_mut(|s|{s.masked = !s.masked;s.masked});
            SetWindowTextW(GetDlgItem(hwnd,MASK),wide(if masked{"Hiện email"}else{"Ẩn email"}).as_ptr());
            SetWindowTextW(GetDlgItem(hwnd,SEARCH),w!(""));
            SendDlgItemMessageW(hwnd,SEARCH,EM_SETCUEBANNER,1,if masked{w!("Tìm theo số hoặc gói…")}else{w!("Tìm theo email hoặc gói…")} as isize);
            rebuild(hwnd);
        },
        ADD=>add_account(hwnd),
        DETAILS=>details(hwnd),
        USAGE=>{
            if STATE.with_borrow(|s|s.demo){
                popup(hwnd,"Tùy chọn reset","Bản thử không mở trang tài khoản. Bản chính chỉ mở https://chatgpt.com/settings/usage sau khi bạn xác nhận, không tự đặt lại hay mua lượt.",false);
            }else if popup(hwnd,"Mở trang Usage của ChatGPT?","Kiểm tra đúng tài khoản trong trình duyệt. Chỉ dùng lượt reset nếu có và xem kỹ giá trước khi chọn tùy chọn trả phí. Agent Manager không tự đặt lại hoặc mua lượt.\n\nMở https://chatgpt.com/settings/usage?",true)
                && ShellExecuteW(hwnd,w!("open"),w!("https://chatgpt.com/settings/usage"),null(),null(),SW_SHOWNORMAL) as usize<=32{
                popup(hwnd,"Không mở được trình duyệt","Hãy mở https://chatgpt.com/settings/usage trong trình duyệt của bạn.",false);
            }
        },
        SAVE|DELETE|SWITCH=>action(hwnd,id),
        _=>()
    }
}
fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..Default::default()
    }
}

unsafe fn add_tray(hwnd: HWND) {
    let mut data = tray_data(hwnd);
    data.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
    data.uCallbackMessage = TRAY_EVENT;
    data.hIcon = STATE.with_borrow(|s| s.icons.small);
    if data.hIcon.is_null() {
        data.hIcon = LoadIconW(GetModuleHandleW(null()), APP_ICON);
    }
    for (slot, ch) in data.szTip.iter_mut().zip("Agent Manager".encode_utf16()) {
        *slot = ch;
    }
    let added = Shell_NotifyIconW(NIM_ADD, &data) != 0;
    STATE.with_borrow_mut(|s| s.tray = added);
    if added {
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &data);
        KillTimer(hwnd, TRAY_RETRY);
    } else {
        // Explorer can load after applications in the Run list.
        SetTimer(hwnd, TRAY_RETRY, 2000, None);
    }
}

unsafe fn reveal(hwnd: HWND) {
    ShowWindow(
        hwnd,
        if IsIconic(hwnd) != 0 {
            SW_RESTORE
        } else {
            SW_SHOW
        },
    );
    SetForegroundWindow(hwnd);
    let first = STATE.with_borrow_mut(|s| !std::mem::replace(&mut s.opened, true));
    if first {
        start(hwnd, None, "");
    }
}

unsafe fn tray_menu(hwnd: HWND, anchor: WPARAM) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    AppendMenuW(menu, MF_STRING, 1, w!("Mở Agent Manager"));
    AppendMenuW(menu, MF_STRING, 2, w!("Thoát"));
    if STATE.with_borrow(|s| s.dark) {
        appearance::style_menu(menu, &[1, 2], true);
    }
    SetMenuDefaultItem(menu, 1, 0);
    let mut point = POINT {
        x: anchor as i16 as i32,
        y: (anchor >> 16) as i16 as i32,
    };
    if anchor == TRAY_ID as usize || (point.x == -1 && point.y == -1) {
        GetCursorPos(&mut point);
    }
    SetForegroundWindow(hwnd);
    let selected = TrackPopupMenu(
        menu,
        TPM_NONOTIFY | TPM_RETURNCMD | TPM_RIGHTBUTTON,
        point.x,
        point.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);
    PostMessageW(hwnd, WM_NULL, 0, 0);
    match selected {
        1 => reveal(hwnd),
        2 if STATE.with_borrow(|s| s.changing) => {
            popup(
                hwnd,
                "Đang cập nhật",
                "Đợi thao tác lưu phiên hoàn tất rồi thoát.",
                false,
            );
        }
        2 => {
            DestroyWindow(hwnd);
        }
        _ => (),
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => STATE.with_borrow(|s| paint::draw(hwnd, s)),
        WM_ERASEBKGND => return 1,
        WM_MENUCHAR if lp as HMENU == GetMenu(hwnd) && matches!(wp & 0xffff, 67 | 99) => {
            return (MNC_EXECUTE << 16) as isize
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX if STATE.with_borrow(|s| s.dark) => {
            let p = paint::palette(true);
            let dc = wp as HDC;
            SetTextColor(dc, paint::rgb(p.ink));
            SetBkColor(dc, paint::rgb(p.panel));
            return STATE.with_borrow(|s| s.dark_brush as isize);
        }
        WM_MEASUREITEM if lp != 0 && wp == 0 => {
            let measure = &mut *(lp as *mut MEASUREITEMSTRUCT);
            if measure.CtlType != ODT_MENU {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let bar = measure.itemData == MENU_BAR as usize;
            let d = dpi(hwnd);
            measure.itemWidth = scale(if bar { 70 } else { 214 }, d) as u32;
            measure.itemHeight = scale(if bar { 23 } else { 30 }, d) as u32;
            return 1;
        }
        WM_DRAWITEM if lp != 0 => {
            let item = &*(lp as *const DRAWITEMSTRUCT);
            if item.CtlType == ODT_MENU {
                paint::menu_item(item, dpi(hwnd));
            } else {
                paint::button(item);
            }
            return 1;
        }
        WM_GETMINMAXINFO if lp != 0 => {
            let info = &mut *(lp as *mut MINMAXINFO);
            let d = dpi(hwnd);
            info.ptMinTrackSize = POINT {
                x: scale(820, d),
                y: scale(580, d),
            };
        }
        WM_SIZE if wp != SIZE_MINIMIZED as usize => layout(hwnd),
        WM_EXITSIZEMOVE => {
            RedrawWindow(
                hwnd,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        }
        WM_DPICHANGED if lp != 0 => {
            let rect = &*(lp as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            set_fonts(hwnd);
            layout(hwnd);
        }
        WM_TIMER if wp == TRAY_RETRY => add_tray(hwnd),
        TRAY_OPEN => reveal(hwnd),
        TRAY_EVENT => match (lp & 0xffff) as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT => reveal(hwnd),
            n if n == (NIN_SELECT | 1) => reveal(hwnd),
            WM_CONTEXTMENU | WM_RBUTTONUP => tray_menu(hwnd, wp),
            _ => {}
        },
        message if message != 0 && STATE.with_borrow(|s| s.taskbar_created == message) => {
            add_tray(hwnd)
        }
        WM_TIMER if wp == COMPLETE => poll(hwnd),
        WM_TIMER if wp == CLOCK => {
            InvalidateRect(hwnd, null(), 0);
        }
        WM_INITMENUPOPUP if lp >> 16 == 0 => update_startup_menu(hwnd),
        WM_COMMAND => {
            let id = (wp & 65535) as i32;
            let code = (wp >> 16) as u32;
            if id == SEARCH && matches!(code, EN_SETFOCUS | EN_KILLFOCUS) {
                STATE.with_borrow_mut(|s| s.search_focus = code == EN_SETFOCUS);
                InvalidateRect(hwnd, null(), 0);
            } else if (id == SEARCH && code == EN_CHANGE) || (id == FILTER && code == CBN_SELCHANGE)
            {
                rebuild(hwnd);
            } else if code == BN_CLICKED {
                command(hwnd, id);
            }
        }
        WM_NOTIFY if lp != 0 => {
            let hdr = &*(lp as *const NMHDR);
            if hdr.idFrom == LIST as usize {
                match hdr.code {
                    NM_CUSTOMDRAW => {
                        return STATE
                            .with_borrow(|s| paint::list_draw(&*(lp as *const NMLVCUSTOMDRAW), s))
                    }
                    LVN_ITEMCHANGED => {
                        PostMessageW(hwnd, SELECTION, 0, 0);
                    }
                    NM_DBLCLK | NM_RETURN => {
                        PostMessageW(hwnd, WM_COMMAND, DETAILS as usize, 0);
                    }
                    LVN_COLUMNCLICK => {
                        let col = (*(lp as *const NMLISTVIEW)).iSubItem;
                        STATE.with_borrow_mut(|s| {
                            s.desc = if s.sort == col {
                                !s.desc
                            } else {
                                matches!(col, 2 | 3)
                            };
                            s.sort = col;
                        });
                        sort_indicator(hdr.hwndFrom);
                        PostMessageW(hwnd, REBUILD, 0, 0);
                    }
                    _ => (),
                }
            }
        }
        SELECTION => buttons(hwnd),
        REBUILD => rebuild(hwnd),
        WM_CLOSE if STATE.with_borrow(|s| s.changing) => {
            popup(
                hwnd,
                "Đang cập nhật",
                "Đợi hoàn tất thay đổi phiên trước khi đóng cửa sổ.",
                false,
            );
        }
        WM_CLOSE if STATE.with_borrow(|s| s.tray) => {
            ShowWindow(hwnd, SW_HIDE);
        }
        WM_DESTROY => {
            KillTimer(hwnd, TRAY_RETRY);
            if STATE.with_borrow(|s| s.tray) {
                Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
            }
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

pub fn run(demo: bool, background: bool) {
    unsafe {
        if !demo {
            let existing = FindWindowW(APP_CLASS, REAL_TITLE);
            if !existing.is_null() {
                if !background {
                    PostMessageW(existing, TRAY_OPEN, 0, 0);
                }
                return;
            }
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        });
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(instance, APP_ICON),
            lpszClassName: APP_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        STATE.with_borrow_mut(|s| {
            s.demo = demo;
            s.dark = appearance::initial(demo);
            s.dark_brush = CreateSolidBrush(paint::rgb(paint::palette(true).panel));
            s.taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
            if demo {
                s.snapshot = Snapshot::demo();
            }
        });
        let title = if demo {
            w!("Agent Manager | Dữ liệu mẫu")
        } else {
            REAL_TITLE
        };
        let d = GetDpiForSystem() as i32;
        let width = scale(1080, d).min(GetSystemMetrics(SM_CXSCREEN) - 36);
        let height = scale(729, d).min(GetSystemMetrics(SM_CYSCREEN) - 70);
        let hwnd = CreateWindowExW(
            0,
            class.lpszClassName,
            title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 3,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            popup(
                null_mut(),
                "Agent Manager",
                "Không tạo được cửa sổ Windows.",
                false,
            );
            return;
        }
        add_settings_menu(hwnd);
        create(hwnd);
        appearance::apply(hwnd);
        add_tray(hwnd);
        if !background {
            reveal(hwnd);
            UpdateWindow(hwnd);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN {
                let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                if msg.wParam == VK_F5 as usize {
                    command(hwnd, REFRESH);
                    continue;
                }
                if ctrl && msg.wParam == b'F' as usize {
                    SetFocus(GetDlgItem(hwnd, SEARCH));
                    SendDlgItemMessageW(hwnd, SEARCH, EM_SETSEL, 0, -1);
                    continue;
                }
                if ctrl && msg.wParam == b'H' as usize {
                    command(hwnd, MASK);
                    continue;
                }
            }
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        STATE.with_borrow(|s| {
            if !s.dark_brush.is_null() {
                DeleteObject(s.dark_brush);
            }
            if !s.font.is_null() {
                DeleteObject(s.font);
            }
        });
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn plan_labels_render_in_uppercase_without_modifying_the_plan() {
        let data = Snapshot::demo();
        let row = data.active().unwrap();
        assert_eq!(plan_label(row), "PLUS");
        assert_eq!(State::new().columns(row)[1], "PLUS");
        assert_eq!(row.plan, "Plus");
        assert_eq!(plan_label(&data.rows[1]), "PRO");
    }
    #[test]
    fn account_grid_keeps_four_full_rows_at_minimum_and_default_size() {
        for (w, h) in [(804, 521), (1064, 670), (804, 610)] {
            let l = Layout::new(w, h);
            for d in [96, 120, 144, 192] {
                let u = |n| scale(n, d);
                let table_height = u(l.footer) - u(l.list);
                assert!(table_height >= u(28) + 4 * (u(l.row) + 1));
                assert!(u(l.tools - 16) > u(l.panel_end) && u(l.tools + 16) < u(l.list));
            }
        }
    }
}
