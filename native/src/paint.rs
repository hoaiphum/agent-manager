//! GDI paints the quota tracks, labels and table cells. Inputs, list,
//! buttons (owner-drawn), dialogs and keyboard routing remain Win32 controls.
use super::*;

const ACCENT: u32 = 0x2057b4;
const WHITE: u32 = 0xffffff;
const TRACK: u32 = 0x456595;
const REMAINING: u32 = 0x9dccff;
const SECONDARY: u32 = 0xd1dff8;

pub(super) struct Palette {
    page: u32,
    pub panel: u32,
    pub ink: u32,
    muted: u32,
    edge: u32,
    line: u32,
    hero: u32,
    info: u32,
    warning: u32,
    error: u32,
    selected: u32,
    focus: u32,
    inactive: u32,
    heading: u32,
    hover: u32,
    press: u32,
    primary: u32,
    primary_hover: u32,
    primary_press: u32,
}
const LIGHT: Palette = Palette {
    page: 0xf4f7fb,
    panel: WHITE,
    ink: 0x172843,
    muted: 0x50617a,
    edge: 0x7b8da8,
    line: 0xdce4ef,
    hero: 0x173b73,
    info: 0x184da1,
    warning: 0x89410a,
    error: 0xa52b28,
    selected: 0xe2edff,
    focus: ACCENT,
    inactive: 0xeaf0f7,
    heading: 0xf5f8fd,
    hover: 0xe8f0ff,
    press: 0xd6e5fb,
    primary: ACCENT,
    primary_hover: 0x17499d,
    primary_press: 0x153d80,
};
const DARK: Palette = Palette {
    page: 0x0e1624,
    panel: 0x162234,
    ink: 0xeff5ff,
    muted: 0xb4c4da,
    edge: 0x758ba8,
    line: 0x32435a,
    hero: 0x173663,
    info: 0xa0caff,
    warning: 0xffca83,
    error: 0xffb2af,
    selected: 0x25466f,
    focus: 0x8cbfff,
    inactive: 0x202e42,
    heading: 0x1e2e45,
    hover: 0x253c58,
    press: 0x30517a,
    primary: 0x2865cb,
    primary_hover: 0x1e5cbf,
    primary_press: 0x194892,
};
pub(super) fn palette(dark: bool) -> &'static Palette {
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

pub(super) fn rgb(hex: u32) -> u32 {
    (hex & 0xff) << 16 | (hex & 0xff00) | (hex >> 16)
}

const TEXT_FACE: &str = "Segoe UI Variable Text";
const DISPLAY_FACE: &str = "Segoe UI Variable Display";
const FALLBACK: &str = "Segoe UI";
unsafe fn create_font(name: &str, dpi: i32, size: i32, weight: i32) -> HFONT {
    CreateFontW(
        -scale(size, dpi),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        CLEARTYPE_NATURAL_QUALITY,
        0,
        wide(name).as_ptr(),
    )
}
// CreateFontW succeeds even for nonexistent faces (GDI may silently select
// Arial). Verify the actual mapped family and Vietnamese coverage once.
unsafe fn face_supported(name: &str) -> bool {
    let dc = CreateCompatibleDC(null_mut());
    if dc.is_null() {
        return false;
    }
    let f = create_font(name, 96, 16, 400);
    if f.is_null() {
        DeleteDC(dc);
        return false;
    }
    let prev = SelectObject(dc, f);
    let mut family = [0u16; 64];
    GetTextFaceW(dc, family.len() as i32, family.as_mut_ptr());
    let actual = String::from_utf16_lossy(
        &family[..family.iter().position(|&x| x == 0).unwrap_or(family.len())],
    );
    let sample: Vec<_> = "Đăng nhập · Ẩn dữ liệu · Tài khoản mới · Ếểễệởừựỳỹ…"
        .encode_utf16()
        .collect();
    let mut indices = vec![u16::MAX; sample.len()];
    let count = GetGlyphIndicesW(
        dc,
        sample.as_ptr(),
        sample.len() as i32,
        indices.as_mut_ptr(),
        GGI_MARK_NONEXISTING_GLYPHS,
    );
    SelectObject(dc, prev);
    DeleteObject(f);
    DeleteDC(dc);
    actual.eq_ignore_ascii_case(name)
        && count == sample.len() as u32
        && !indices.contains(&u16::MAX)
}
fn ui_face(size: i32) -> &'static str {
    static TEXT: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    static DISPLAY: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    let text = *TEXT.get_or_init(|| {
        if unsafe { face_supported(TEXT_FACE) } {
            TEXT_FACE
        } else {
            FALLBACK
        }
    });
    if size < 18 {
        return text;
    }
    DISPLAY.get_or_init(|| {
        if unsafe { face_supported(DISPLAY_FACE) } {
            DISPLAY_FACE
        } else {
            text
        }
    })
}
pub unsafe fn font(dpi: i32, size: i32, weight: i32) -> HFONT {
    create_font(ui_face(size), dpi, size, weight)
}

// GDI RoundRect uses a binary edge. Rasterise only the rounded corners with
// 8x8 coverage; horizontal and vertical edges stay on exact device pixels.
// The DIB is already the destination size: no stretching, no resampled text.
#[derive(Clone, Copy)]
struct Plate {
    outside: u32,
    edge: u32,
    face: u32,
}
impl Plate {
    fn raster(self, width: usize, height: usize, radius: usize, stroke: usize) -> Vec<u32> {
        let r = radius.min(width / 2).min(height / 2);
        let border = stroke.min(r);
        let mut pixels = vec![self.face; width * height];
        if border > 0 {
            for (y, line) in pixels.chunks_exact_mut(width).enumerate() {
                if y < border || y >= height - border {
                    line.fill(self.edge);
                } else {
                    line[..border].fill(self.edge);
                    line[width - border..].fill(self.edge);
                }
            }
        }
        let outer = (r * 16).pow(2);
        let inner = ((r - border) * 16).pow(2);
        for y in 0..r {
            for x in 0..r {
                let mut face = 0u32;
                let mut edge = 0u32;
                for sy in (1..16).step_by(2) {
                    let dy = ((r - y) * 16 - sy).pow(2);
                    for sx in (1..16).step_by(2) {
                        let d = ((r - x) * 16 - sx).pow(2) + dy;
                        if d <= inner {
                            face += 1;
                        } else if d <= outer {
                            edge += 1;
                        }
                    }
                }
                let channel = |n: u32| {
                    (((self.face >> n) & 255) * face
                        + ((self.edge >> n) & 255) * edge
                        + ((self.outside >> n) & 255) * (64 - face - edge)
                        + 32)
                        / 64
                };
                let color = (channel(16) << 16) | (channel(8) << 8) | channel(0);
                for cy in [y, height - 1 - y] {
                    pixels[cy * width + x] = color;
                    pixels[cy * width + width - 1 - x] = color;
                }
            }
        }
        pixels
    }

    unsafe fn paint(self, dc: HDC, rect: RECT, radius: i32, stroke: i32) {
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w <= 0 || h <= 0 {
            return;
        }
        let data = self.raster(w as usize, h as usize, radius as usize, stroke as usize);
        let bitmap = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        SetDIBitsToDevice(
            dc,
            rect.left,
            rect.top,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            data.as_ptr().cast(),
            &bitmap,
            DIB_RGB_COLORS,
        );
    }
}

unsafe fn fill_rect(dc: HDC, area: RECT, color: u32) {
    let brush = CreateSolidBrush(rgb(color));
    FillRect(dc, &area, brush);
    DeleteObject(brush);
}

unsafe fn text(dc: HDC, mut area: RECT, s: &str, font: HFONT, color: u32, align: u32) {
    if area.right <= area.left || area.bottom <= area.top {
        return;
    }
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, rgb(color));
    DrawTextW(
        dc,
        wide(s).as_ptr(),
        -1,
        &mut area,
        align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    SelectObject(dc, old);
}

unsafe fn plan_badge(
    dc: HDC,
    area: RECT,
    label: &str,
    face: HFONT,
    d: i32,
    dark: bool,
    outside: u32,
) {
    let u = |n| scale(n, d);
    let w = area.right - area.left;
    if w < u(28) || area.bottom <= area.top {
        text(
            dc,
            area,
            label,
            face,
            if dark { WHITE } else { LIGHT.info },
            0,
        );
        return;
    }
    let name = wide(label);
    let mut extent = SIZE::default();
    let old = SelectObject(dc, face);
    GetTextExtentPoint32W(dc, name.as_ptr(), (name.len() - 1) as i32, &mut extent);
    SelectObject(dc, old);
    let height = (area.bottom - area.top).min(u(18));
    let top = area.top + (area.bottom - area.top - height) / 2;
    let chip = RECT {
        left: area.left,
        top,
        right: area.left + (extent.cx + u(18)).clamp(u(28), w),
        bottom: top + height,
    };
    let background = if dark {
        0x294e83
    } else if outside == LIGHT.selected {
        0xd5e4f7
    } else {
        0xeaf2ff
    };
    Plate {
        outside,
        edge: background,
        face: background,
    }
    .paint(dc, chip, height / 2, 0);
    text(
        dc,
        RECT {
            left: chip.left + u(6),
            right: chip.right - u(6),
            ..chip
        },
        label,
        face,
        if dark { 0xe5efff } else { LIGHT.info },
        DT_CENTER,
    );
}

// Segoe MDL2 Assets ships on both Windows 10 and 11. A missing icon leaves
// only its real text label, never a private-use character in the control name.
unsafe fn symbol(dc: HDC, mut rect: RECT, d: i32, glyph: u16, color: u32) -> bool {
    let f = CreateFontW(
        -scale(15, d),
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        CLEARTYPE_NATURAL_QUALITY,
        0,
        w!("Segoe MDL2 Assets"),
    );
    if f.is_null() {
        return false;
    }
    let old = SelectObject(dc, f);
    let mut index = u16::MAX;
    let found = GetGlyphIndicesW(dc, &glyph, 1, &mut index, GGI_MARK_NONEXISTING_GLYPHS) == 1
        && index != u16::MAX;
    if found {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, rgb(color));
        DrawTextW(
            dc,
            &glyph,
            1,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
    SelectObject(dc, old);
    DeleteObject(f);
    found
}

fn quota_ink(value: f64, p: &Palette) -> u32 {
    if value <= 0. {
        p.error
    } else if value <= 20. {
        p.warning
    } else {
        p.ink
    }
}

// A partially scrolled item may extend behind the separate header HWND.
// Intersect, rather than replace, the paint DC's invalidated region.
unsafe fn clip_to_data_row(dc: HDC, row: RECT, body: RECT) -> Option<i32> {
    let clip = RECT {
        left: row.left.max(body.left),
        top: row.top.max(body.top),
        right: row.right.min(body.right),
        bottom: row.bottom.min(body.bottom),
    };
    if clip.right <= clip.left || clip.bottom <= clip.top {
        return None;
    }
    let saved = SaveDC(dc);
    if saved == 0 {
        return None;
    }
    if IntersectClipRect(dc, clip.left, clip.top, clip.right, clip.bottom) <= NULLREGION {
        RestoreDC(dc, saved);
        return None;
    }
    Some(saved)
}

// Keep the report control's native scrolling, selection, accessible strings,
// keyboard navigation, resizable column headers and sorting. Only draw pixels.
pub unsafe fn list_draw(draw: &NMLVCUSTOMDRAW, state: &State) -> LRESULT {
    let p = palette(state.dark);
    let nm = &draw.nmcd;
    match nm.dwDrawStage {
        CDDS_PREPAINT => return CDRF_NOTIFYITEMDRAW as isize,
        CDDS_ITEMPREPAINT => {}
        _ => return CDRF_DODEFAULT as isize,
    }
    let index = nm.dwItemSpec;
    let Some(&n) = state.visible.get(index) else {
        return CDRF_DODEFAULT as isize;
    };
    let row = &state.snapshot.rows[n];
    let hwnd = nm.hdr.hwndFrom;
    let dc = nm.hdc;
    let selected = SendMessageW(hwnd, LVM_GETITEMSTATE, index, LVIS_SELECTED as isize) != 0;
    let focused = selected && GetFocus() == hwnd;
    let d = dpi(hwnd);
    let u = |a| scale(a, d);
    let area = nm.rc;
    let header = SendMessageW(hwnd, LVM_GETHEADER, 0, 0) as HWND;
    let mut header_bounds = RECT::default();
    let mut body = RECT::default();
    if header.is_null()
        || GetWindowRect(header, &mut header_bounds) == 0
        || GetClientRect(hwnd, &mut body) == 0
    {
        return CDRF_DODEFAULT as isize;
    }
    MapWindowPoints(
        null_mut(),
        hwnd,
        (&mut header_bounds as *mut RECT).cast(),
        2,
    );
    body.top = body.top.max(header_bounds.bottom);
    let Some(level) = clip_to_data_row(dc, area, body) else {
        return CDRF_SKIPDEFAULT as isize;
    };
    let row_bg = if selected { p.selected } else { p.panel };
    fill_rect(dc, area, row_bg);
    fill_rect(
        dc,
        RECT {
            top: area.bottom - 1,
            ..area
        },
        p.line,
    );
    let normal = font(d, 14, 400);
    let bold = font(d, 14, 600);
    for (i, value) in state.columns(row).iter().enumerate() {
        let mut cell = RECT::default();
        if SendMessageW(
            header,
            HDM_GETITEMRECT,
            i,
            (&mut cell as *mut RECT) as isize,
        ) == 0
        {
            continue;
        }
        MapWindowPoints(header, hwnd, (&mut cell as *mut RECT).cast(), 2);
        cell.top = area.top;
        cell.bottom = area.bottom - 1;
        cell.left += u(7);
        cell.right -= u(7);
        if cell.right <= cell.left {
            continue;
        }
        match i {
            0 => text(
                dc,
                cell,
                value,
                if row.active { bold } else { normal },
                p.ink,
                0,
            ),
            1 => {
                let badge_font = font(d, 12, 600);
                plan_badge(dc, cell, value, badge_font, d, state.dark, row_bg);
                DeleteObject(badge_font);
            }
            2 | 3 => {
                let left = State::limit(row, i - 2);
                if left < 0. {
                    text(dc, cell, value, normal, p.muted, DT_CENTER);
                } else {
                    let c = quota_ink(left, p);
                    let width = cell.right - cell.left;
                    if width < u(104) {
                        text(dc, cell, value, bold, c, DT_CENTER);
                    } else {
                        let bar = (width - u(60)).min(u(74));
                        let center = (cell.left + cell.right) / 2;
                        let x = center - (bar + u(54)) / 2;
                        let y = (cell.top + cell.bottom - u(5)) / 2;
                        let track = RECT {
                            left: x,
                            top: y,
                            right: x + bar,
                            bottom: y + u(5),
                        };
                        fill_rect(
                            dc,
                            track,
                            if state.dark {
                                if selected {
                                    0x3f6189
                                } else {
                                    0x3c506b
                                }
                            } else if selected {
                                0xc3d5ef
                            } else {
                                p.line
                            },
                        );
                        let fill = (left * bar as f64 / 100.).round() as i32;
                        if fill > 0 {
                            fill_rect(
                                dc,
                                RECT {
                                    right: x + fill,
                                    ..track
                                },
                                if left <= 20. {
                                    if state.dark {
                                        p.warning
                                    } else {
                                        0xb86313
                                    }
                                } else {
                                    p.focus
                                },
                            );
                        }
                        text(
                            dc,
                            RECT {
                                left: track.right + u(3),
                                right: cell.right.min(track.right + u(55)),
                                ..cell
                            },
                            value,
                            bold,
                            c,
                            DT_RIGHT,
                        );
                    }
                }
            }
            _ => {
                let (ink, face) = match row.quota {
                    Err(_) => (p.error, normal),
                    Ok(q) if q.blocked => (p.warning, bold),
                    Ok(_) if row.active => (p.info, bold),
                    Ok(_) if row.legacy => (p.warning, normal),
                    _ => (p.muted, normal),
                };
                text(dc, cell, value, face, ink, 0);
            }
        }
    }
    DeleteObject(normal);
    DeleteObject(bold);
    if focused {
        let brush = CreateSolidBrush(rgb(p.focus));
        FrameRect(dc, &area, brush);
        DeleteObject(brush);
    }
    RestoreDC(dc, level);
    CDRF_SKIPDEFAULT as isize
}

struct Canvas {
    dc: HDC,
    dpi: i32,
}
impl Canvas {
    fn rect(&self, [x, y, width, height]: [i32; 4]) -> RECT {
        let u = |n| scale(n, self.dpi);
        RECT {
            left: u(x),
            top: u(y),
            right: u(x + width),
            bottom: u(y + height),
        }
    }
    unsafe fn fill(&self, area: [i32; 4], color: u32) {
        let brush = CreateSolidBrush(rgb(color));
        FillRect(self.dc, &self.rect(area), brush);
        DeleteObject(brush);
    }
    unsafe fn label(
        &self,
        area: [i32; 4],
        s: &str,
        size: i32,
        weight: i32,
        color: u32,
        alignment: u32,
    ) {
        let f = font(self.dpi, size, weight);
        let saved = SelectObject(self.dc, f);
        SetBkMode(self.dc, TRANSPARENT as i32);
        SetTextColor(self.dc, rgb(color));
        let mut rect = self.rect(area);
        DrawTextW(
            self.dc,
            wide(s).as_ptr(),
            -1,
            &mut rect,
            alignment | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(self.dc, saved);
        DeleteObject(f);
    }

    unsafe fn limit(&self, x: i32, width: i32, top: i32, key: &str, limit: Option<quota::Limit>) {
        let Some(limit) = limit else {
            self.label([x, top + 2, width, 32], key, 15, 600, SECONDARY, 0);
            self.label(
                [x, top + 48, width, 26],
                "Chưa có dữ liệu",
                16,
                600,
                WHITE,
                0,
            );
            return;
        };
        let color = if limit.remaining == 0. {
            0xffbeb7
        } else if limit.remaining <= 20. {
            0xffd497
        } else {
            REMAINING
        };
        let short = width < 224;
        self.label(
            [x, top, width, 38],
            &limit.percent(),
            if short { 27 } else { 31 },
            600,
            WHITE,
            0,
        );
        self.label(
            [x, top + 7, width, 30],
            key,
            if short { 13 } else { 14 },
            500,
            SECONDARY,
            DT_RIGHT,
        );
        let bar = [x, top + 45, width, 7];
        self.fill(bar, TRACK);
        let fill = (limit.remaining * width as f64 / 100.).round() as i32;
        if fill > 0 {
            self.fill([x, top + 45, fill, 7], color);
        }
        self.label(
            [x, top + 60, width, 20],
            &limit.delay(quota::now()),
            13,
            400,
            SECONDARY,
            0,
        );
        if let Some(at) = limit.reset {
            self.label(
                [x, top + 80, width, 20],
                &quota::local(at),
                14,
                600,
                WHITE,
                0,
            );
        }
    }
    unsafe fn summary(&self, width: i32, l: Layout, state: &State) {
        let p = palette(state.dark);
        let x = l.pad;
        let end = width - l.pad;
        let top = (l.panel_end + l.panel) / 2 - 50;
        let gap = if width < 930 { 16 } else { 22 };
        Plate {
            outside: p.page,
            edge: p.hero,
            face: p.hero,
        }
        .paint(
            self.dc,
            self.rect([x, l.panel, end - x, l.panel_end - l.panel]),
            scale(12, self.dpi),
            0,
        );
        let split = x + (end - x) * 36 / 100;
        let mid = (end + split) / 2;
        if let Some(row) = state.snapshot.active() {
            let col = split - x - gap * 2;
            let name = state.name(row);
            let note = if row.legacy {
                "Có bản JSON chưa mã hóa"
            } else if !row.saved {
                "Chưa lưu trên máy"
            } else if state.demo {
                "Phiên mô phỏng"
            } else {
                "Bản lưu được Windows bảo vệ"
            };
            self.label(
                [x + gap, top + 5, 80, 24],
                "Đang dùng",
                14,
                500,
                SECONDARY,
                0,
            );
            let face = font(self.dpi, 12, 600);
            plan_badge(
                self.dc,
                self.rect([x + gap + 82, top + 5, col - 82, 24]),
                &plan_label(row),
                face,
                self.dpi,
                true,
                p.hero,
            );
            DeleteObject(face);
            self.label(
                [x + gap, top + 32, col, 31],
                &name,
                if width < 930 { 17 } else { 19 },
                600,
                WHITE,
                0,
            );
            self.label([x + gap, top + 68, col, 24], note, 13, 400, SECONDARY, 0);
            self.fill([split, top + 4, 1, 92], TRACK);
            match row.quota {
                Ok(q) => {
                    self.fill([mid, top + 4, 1, 92], TRACK);
                    self.limit(
                        split + gap,
                        mid - split - gap * 2,
                        top,
                        "5 giờ còn lại",
                        q.limits[0],
                    );
                    self.limit(
                        mid + gap,
                        end - mid - gap * 2,
                        top,
                        "7 ngày còn lại",
                        q.limits[1],
                    );
                }
                Err(msg) => {
                    let x = split + gap;
                    let w = end - x - gap;
                    self.label([x, top + 15, w, 32], msg, 18, 600, WHITE, 0);
                    let hint = if state.demo {
                        "Chọn tài khoản mẫu khác để xem hạn mức."
                    } else {
                        "Kiểm tra phiên trong Codex rồi bấm Làm mới."
                    };
                    self.label([x, top + 52, w, 28], hint, 14, 400, SECONDARY, 0);
                }
            }
        } else {
            let (title, hint) = if state.add_wait.is_some() {
                (
                    "Đang chờ phiên Codex mới",
                    "Thao tác trong Codex hoặc bấm Hủy chờ để dừng.",
                )
            } else if state.loading() {
                (
                    "Đang kiểm tra phiên trên máy…",
                    "Hạn mức sẽ hiện khi Codex trả về dữ liệu.",
                )
            } else if state.stale {
                (
                    "Không đọc được phiên Codex",
                    "Kiểm tra đăng nhập rồi bấm Làm mới.",
                )
            } else {
                (
                    "Chưa có phiên Codex đang dùng",
                    "Chọn Thêm tài khoản để đăng nhập hoặc chuyển sang một tài khoản đã lưu.",
                )
            };
            self.label(
                [x + gap, top + 11, end - x - 2 * gap, 36],
                title,
                20,
                600,
                WHITE,
                0,
            );
            self.label(
                [x + gap, top + 53, end - x - 2 * gap, 27],
                hint,
                14,
                400,
                SECONDARY,
                0,
            );
        }
    }
    unsafe fn footer_note(&self, area: [i32; 4], note: &str, color: u32) {
        let font = font(self.dpi, 13, 400);
        let old = SelectObject(self.dc, font);
        SetBkMode(self.dc, TRANSPARENT as i32);
        SetTextColor(self.dc, rgb(color));
        let mut target = self.rect(area);
        let mut measure = target;
        let note = wide(note);
        let opts = DT_WORDBREAK | DT_NOPREFIX;
        DrawTextW(self.dc, note.as_ptr(), -1, &mut measure, opts | DT_CALCRECT);
        target.top += ((target.bottom - measure.bottom) / 2).max(0);
        DrawTextW(
            self.dc,
            note.as_ptr(),
            -1,
            &mut target,
            opts | DT_END_ELLIPSIS,
        );
        SelectObject(self.dc, old);
        DeleteObject(font);
    }
    unsafe fn content(&self, width: i32, height: i32, state: &State) {
        let p = palette(state.dark);
        let l = Layout::new(width, height);
        let left = l.pad;
        let right = width - left;
        self.fill([0, 0, width + 1, height + 1], p.page);
        self.fill([0, 0, width + 1, l.rail], p.panel);
        self.fill([0, l.rail, width, 1], p.line);
        if !state.icons.large.is_null() {
            let side = scale(32, self.dpi);
            DrawIconEx(
                self.dc,
                scale(left, self.dpi),
                (scale(l.rail, self.dpi) - side) / 2,
                state.icons.large,
                side,
                side,
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
        self.label(
            [left + 43, 0, 188, l.rail],
            "Agent Manager",
            19,
            600,
            p.ink,
            0,
        );
        let caption = (l.rail + l.panel) / 2;
        self.label(
            [left, caption - 18, 170, 36],
            "Hạn mức Codex",
            19,
            600,
            p.ink,
            0,
        );
        let (status, color) = if state.add_wait.is_some() {
            (state.note.clone(), p.info)
        } else if state.loading() {
            ("Đang cập nhật…".to_string(), p.info)
        } else {
            let at = if state.snapshot.checked > 0 {
                format!("Cập nhật lúc {}", quota::local(state.snapshot.checked))
            } else {
                "Chưa có dữ liệu".into()
            };
            if state.stale {
                (format!("Dữ liệu cũ  ·  {at}"), p.warning)
            } else if state.demo {
                (format!("Dữ liệu mẫu  ·  {at}"), p.muted)
            } else {
                (at, p.muted)
            }
        };
        self.label(
            [left + 172, caption - 16, right - left - 338, 32],
            &status,
            13,
            if state.add_wait.is_some() { 600 } else { 400 },
            color,
            DT_RIGHT,
        );
        self.summary(width, l, state);
        self.label(
            [left, l.tools - 18, width - 500, 36],
            &format!("Tài khoản ({})", state.visible.len()),
            18,
            600,
            p.ink,
            0,
        );
        let search = right - 442;
        let focused = state.search_focus;
        Plate {
            outside: p.page,
            edge: if focused { p.focus } else { p.edge },
            face: p.panel,
        }
        .paint(
            self.dc,
            self.rect([search, l.tools - 16, 264, 32]),
            scale(5, self.dpi),
            scale(if focused { 2 } else { 1 }, self.dpi),
        );
        symbol(
            self.dc,
            self.rect([search + 8, l.tools - 14, 20, 28]),
            self.dpi,
            0xe721,
            if focused { p.focus } else { p.muted },
        );
        self.fill(
            [
                left - 1,
                l.list - 1,
                right - left + 2,
                l.footer - l.list + 2,
            ],
            p.line,
        );
        if state.visible.is_empty() {
            self.fill([left, l.list, right - left, l.footer - l.list], p.panel);
            let (title, hint) = if state.add_wait.is_some() {
                (
                    "Đang chờ tài khoản",
                    "Phiên mới sẽ xuất hiện tại đây sau khi lưu.",
                )
            } else if state.loading() {
                (
                    "Đang tải tài khoản…",
                    "Bạn vẫn có thể nhập từ khóa để lọc kết quả.",
                )
            } else if state.snapshot.rows.is_empty() {
                (
                    "Chưa có tài khoản",
                    "Bấm Thêm tài khoản để lưu phiên Codex đầu tiên.",
                )
            } else {
                (
                    "Không tìm thấy tài khoản",
                    "Thử từ khóa khác hoặc chuyển bộ lọc về Tất cả.",
                )
            };
            let center = (l.list + l.footer) / 2;
            self.label(
                [left, center - 29, right - left, 28],
                title,
                16,
                600,
                p.ink,
                DT_CENTER,
            );
            self.label(
                [left, center + 3, right - left, 25],
                hint,
                14,
                400,
                p.muted,
                DT_CENTER,
            );
        }
        let note = if state.add_wait.is_some() {
            "Bấm Hủy chờ để dừng chờ đăng nhập."
        } else {
            &state.note
        };
        self.footer_note(
            [
                left,
                l.footer + 5,
                right - left - 404,
                height - l.footer - 10,
            ],
            note,
            if state.stale || state.snapshot.skipped > 0 {
                p.warning
            } else {
                p.muted
            },
        );
    }
}

pub unsafe fn draw(hwnd: HWND, state: &State) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds);
    if !dc.is_null() && bounds.right > 0 && bounds.bottom > 0 {
        let mem = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, bounds.right, bounds.bottom);
        let old = SelectObject(mem, bmp);
        let dpi = dpi(hwnd);
        let (width, height) = dimensions(hwnd);
        Canvas { dc: mem, dpi }.content(width, height, state);
        BitBlt(dc, 0, 0, bounds.right, bounds.bottom, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
    }
    EndPaint(hwnd, &ps);
}
unsafe fn paint_button(c: &Canvas, rect: RECT, id: i32, state: u32, label: &str) {
    let disabled = state & ODS_DISABLED != 0;
    let pressed = state & ODS_SELECTED != 0;
    let hot = state & ODS_HOTLIGHT != 0;
    let p = STATE.with_borrow(|s| palette(s.dark));
    let outside = match id {
        MASK | REFRESH | SAVE | ADD => p.panel,
        _ => p.page,
    };
    let quiet = matches!(id, MASK | REFRESH | USAGE);
    let (face, edge, ink) = if disabled {
        if quiet {
            (outside, outside, p.muted)
        } else {
            (p.inactive, p.line, p.muted)
        }
    } else if matches!(id, ADD | SWITCH) {
        let face = if pressed {
            p.primary_press
        } else if hot {
            p.primary_hover
        } else {
            p.primary
        };
        (face, face, WHITE)
    } else {
        let face = if pressed {
            p.press
        } else if hot {
            p.hover
        } else if quiet {
            outside
        } else {
            p.panel
        };
        let border = if quiet {
            face
        } else if hot {
            p.focus
        } else {
            p.edge
        };
        let ink = match id {
            DELETE => p.error,
            USAGE => p.info,
            _ => p.ink,
        };
        (face, border, ink)
    };
    let u = |n| scale(n, c.dpi);
    Plate {
        outside,
        edge,
        face,
    }
    .paint(c.dc, rect, u(6), u(1));
    if !disabled && state & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS {
        let mut ring = rect;
        InflateRect(&mut ring, -u(2), -u(2));
        Plate {
            outside: face,
            edge: if ink == WHITE { WHITE } else { p.focus },
            face,
        }
        .paint(c.dc, ring, u(4), u(2));
    }
    let f = font(
        c.dpi,
        14,
        if matches!(id, ADD | SWITCH) { 600 } else { 400 },
    );
    let mut bounds = rect;
    let icon = match id {
        MASK if label.starts_with("Hiện") => 0xe7b3,
        MASK => 0xed1a,
        REFRESH => 0xe72c,
        SAVE => 0xe74e,
        ADD if label.starts_with("Hủy") => 0xe711,
        ADD => 0xe710,
        DELETE => 0xe74d,
        USAGE => 0xe8a7,
        SWITCH => 0xe8ab,
        _ => 0,
    };
    if icon != 0 {
        let saved = SelectObject(c.dc, f);
        let mut measure = rect;
        DrawTextW(
            c.dc,
            wide(label).as_ptr(),
            -1,
            &mut measure,
            DT_CALCRECT | DT_NOPREFIX | DT_SINGLELINE,
        );
        SelectObject(c.dc, saved);
        let group = measure.right - measure.left + u(24);
        let x = rect.left + (rect.right - rect.left - group) / 2;
        if x >= rect.left + u(5)
            && symbol(
                c.dc,
                RECT {
                    left: x,
                    right: x + u(17),
                    ..rect
                },
                c.dpi,
                icon,
                ink,
            )
        {
            bounds.left += u(24);
        }
    }
    text(c.dc, bounds, label, f, ink, DT_CENTER);
    DeleteObject(f);
}

pub unsafe fn button(di: &DRAWITEMSTRUCT) {
    let w = di.rcItem.right - di.rcItem.left;
    let h = di.rcItem.bottom - di.rcItem.top;
    if w <= 0 || h <= 0 {
        return;
    }
    let d = dpi(di.hwndItem);
    let text = read_text(di.hwndItem);
    let state = di.itemState
        | if GetWindowLongPtrW(di.hwndItem, GWLP_USERDATA) != 0 {
            ODS_HOTLIGHT
        } else {
            0
        };
    let mem = CreateCompatibleDC(di.hDC);
    let bmp = CreateCompatibleBitmap(di.hDC, w, h);
    if !mem.is_null() && !bmp.is_null() {
        let old = SelectObject(mem, bmp);
        let rect = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        paint_button(
            &Canvas { dc: mem, dpi: d },
            rect,
            di.CtlID as i32,
            state,
            &text,
        );
        BitBlt(
            di.hDC,
            di.rcItem.left,
            di.rcItem.top,
            w,
            h,
            mem,
            0,
            0,
            SRCCOPY,
        );
        SelectObject(mem, old);
    } else {
        paint_button(
            &Canvas { dc: di.hDC, dpi: d },
            di.rcItem,
            di.CtlID as i32,
            state,
            &text,
        );
    }
    if !bmp.is_null() {
        DeleteObject(bmp);
    }
    if !mem.is_null() {
        DeleteDC(mem);
    }
}
// Native EDIT, COMBOBOX and header HWNDs retain keyboard/mouse, accessibility,
// popup lists, scrolling, sorting and sizing. Customize only their visible
// surfaces, including WM_PRINT for assistive and diagnostic snapshots.
pub(super) unsafe extern "system" fn control_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    let id = id as i32;
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(control_proc), id as usize);
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    let dark = STATE.with_borrow(|s| s.dark);
    let custom = match id {
        SEARCH => {
            dark && matches!(msg, WM_ERASEBKGND | WM_PAINT | WM_PRINT | WM_PRINTCLIENT)
                && GetFocus() != hwnd
                && GetWindowTextLengthW(hwnd) == 0
        }
        FILTER => true,
        HEADER => dark,
        _ => false,
    };
    if custom && msg == WM_ERASEBKGND {
        return 1;
    }
    if custom && matches!(msg, WM_PAINT | WM_PRINT | WM_PRINTCLIENT) {
        let mut ps = PAINTSTRUCT::default();
        let dc = if msg == WM_PAINT {
            BeginPaint(hwnd, &mut ps)
        } else {
            wp as HDC
        };
        if !dc.is_null() {
            let level = SaveDC(dc);
            let mut area = RECT::default();
            GetClientRect(hwnd, &mut area);
            let d = dpi(hwnd);
            match id {
                FILTER => filter_face(hwnd, dc, area, d, palette(dark)),
                HEADER => column_titles(hwnd, dc, area, d),
                SEARCH => {
                    fill_rect(dc, area, DARK.panel);
                    STATE.with_borrow(|s| {
                        let hint = if s.masked {
                            "Tìm theo số hoặc gói…"
                        } else {
                            "Tìm theo email hoặc gói…"
                        };
                        text(dc, area, hint, s.font, DARK.muted, 0);
                    });
                }
                _ => {}
            }
            RestoreDC(dc, level);
        }
        if msg == WM_PAINT {
            EndPaint(hwnd, &ps);
        }
        return 0;
    }
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if matches!(id, SEARCH | FILTER)
        && matches!(
            msg,
            WM_SETFOCUS
                | WM_KILLFOCUS
                | CB_SETCURSEL
                | CB_SHOWDROPDOWN
                | WM_KEYUP
                | WM_LBUTTONUP
                | WM_SETTEXT
        )
    {
        InvalidateRect(hwnd, null(), 0);
    }
    result
}
unsafe fn filter_face(hwnd: HWND, dc: HDC, r: RECT, d: i32, p: &Palette) {
    let u = |v| scale(v, d);
    let dropped = SendMessageW(hwnd, CB_GETDROPPEDSTATE, 0, 0) != 0;
    let focus = GetFocus() == hwnd || dropped;
    Plate {
        outside: p.page,
        face: p.panel,
        edge: if focus { p.focus } else { p.edge },
    }
    .paint(dc, r, u(5), u(if focus { 2 } else { 1 }));
    let selected = SendMessageW(hwnd, CB_GETCURSEL, 0, 0) as usize;
    if let Some(value) = FILTERS.get(selected) {
        let f = font(d, 14, 400);
        text(
            dc,
            RECT {
                left: r.left + u(11),
                right: r.right - u(32),
                ..r
            },
            value,
            f,
            p.ink,
            0,
        );
        DeleteObject(f);
    }
    symbol(
        dc,
        RECT {
            left: r.right - u(29),
            right: r.right - u(9),
            ..r
        },
        d,
        if dropped { 0xe70e } else { 0xe70d },
        p.muted,
    );
}

unsafe fn column_titles(hwnd: HWND, dc: HDC, area: RECT, d: i32) {
    let u = |v| scale(v, d);
    let p = &DARK;
    fill_rect(dc, area, p.heading);
    let f = font(d, 14, 600);
    let (sort, desc) = STATE.with_borrow(|s| (s.sort, s.desc));
    let mut cursor = POINT::default();
    GetCursorPos(&mut cursor);
    ScreenToClient(hwnd, &mut cursor);
    for (i, title) in TITLES.iter().enumerate() {
        let mut cell = RECT::default();
        if SendMessageW(hwnd, HDM_GETITEMRECT, i, (&mut cell as *mut RECT) as isize) == 0
            || cell.right - cell.left < u(2)
        {
            continue;
        }
        if PtInRect(&cell, cursor) != 0 {
            fill_rect(dc, cell, p.hover);
        }
        fill_rect(
            dc,
            RECT {
                left: cell.right - 1,
                ..cell
            },
            p.line,
        );
        let active = i as i32 == sort;
        if active && cell.right - cell.left > u(32) {
            symbol(
                dc,
                RECT {
                    left: cell.right - u(23),
                    right: cell.right - u(4),
                    ..cell
                },
                d,
                if desc { 0xe70d } else { 0xe70e },
                p.focus,
            );
            cell.right -= u(18);
        }
        text(
            dc,
            RECT {
                left: cell.left + u(7),
                right: cell.right - u(7),
                ..cell
            },
            title,
            f,
            if active { p.info } else { p.muted },
            if matches!(i, 2 | 3) { DT_CENTER } else { 0 },
        );
    }
    DeleteObject(f);
    fill_rect(
        dc,
        RECT {
            top: area.bottom - 1,
            ..area
        },
        p.line,
    );
}

pub(super) unsafe fn menu_item(di: &DRAWITEMSTRUCT, d: i32) {
    let id = di.itemData as i32;
    let label = match id {
        MENU_BAR => "&Cài đặt",
        DARK_MODE => "Chế độ tối",
        STARTUP => "Khởi động cùng Windows",
        1 => "Mở Agent Manager",
        2 => "Thoát",
        _ => return,
    };
    let state = di.itemState;
    let disabled = state & (ODS_GRAYED | ODS_DISABLED) != 0;
    let highlight = state & (ODS_SELECTED | ODS_HOTLIGHT) != 0 && !disabled;
    let mut area = di.rcItem;
    let dc = di.hDC;
    let ink = if disabled { DARK.muted } else { DARK.ink };
    fill_rect(dc, area, if highlight { DARK.selected } else { DARK.panel });
    if state & ODS_CHECKED != 0 {
        symbol(
            dc,
            RECT {
                right: area.left + scale(30, d),
                ..area
            },
            d,
            0xe73e,
            ink,
        );
    }
    let level = SaveDC(dc);
    let f = font(d, 14, if id == 1 { 600 } else { 400 });
    SelectObject(dc, f);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, rgb(ink));
    if id != MENU_BAR {
        area.left += scale(32, d);
    }
    let style = if id == MENU_BAR { DT_CENTER } else { DT_LEFT }
        | if state & ODS_NOACCEL != 0 {
            DT_HIDEPREFIX
        } else {
            0
        };
    DrawTextW(
        dc,
        wide(label).as_ptr(),
        -1,
        &mut area,
        DT_SINGLELINE | DT_VCENTER | style,
    );
    RestoreDC(dc, level);
    DeleteObject(f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_ui_faces_are_real_and_cover_vietnamese() {
        unsafe {
            assert!(!face_supported("AgentManager nonexistent font"));
            for size in [14, 19, 31] {
                let name = ui_face(size);
                println!("{size} DIP: {name}");
                assert!(face_supported(name));
            }
        }
    }
    #[test]
    fn text_colors_readable_in_both_modes() {
        let luminance = |color: u32| {
            let channel = |shift: u32| {
                let n = ((color >> shift) & 255) as f64 / 255.;
                if n <= 0.04045 {
                    n / 12.92
                } else {
                    ((n + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let check = |fg, bg| {
            let ratio = (luminance(fg) + 0.05) / (luminance(bg) + 0.05);
            assert!(ratio.max(1. / ratio) >= 4.5, "{fg:x} on {bg:x}");
        };
        for p in [&LIGHT, &DARK] {
            for ink in [p.ink, p.muted, p.info, p.warning, p.error] {
                for bg in [p.page, p.panel, p.selected] {
                    check(ink, bg);
                }
            }
            for bg in [p.primary, p.primary_hover, p.primary_press] {
                check(WHITE, bg);
            }
            check(SECONDARY, p.hero);
        }
    }

    #[test]
    fn scrolled_row_cannot_paint_blue_pixels_above_column_header() {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: 100,
                    biHeight: -72,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            assert!(!bmp.is_null());
            let previous = SelectObject(dc, bmp);
            let body = RECT {
                left: 0,
                top: 24,
                right: 100,
                bottom: 72,
            };
            fill_rect(dc, RECT { top: 0, ..body }, WHITE);
            let wholly_hidden = RECT {
                left: 0,
                top: 2,
                right: 100,
                bottom: 23,
            };
            assert!(clip_to_data_row(dc, wholly_hidden, body).is_none());
            let scrolled_row = RECT {
                left: 0,
                top: 8,
                right: 100,
                bottom: 43,
            };
            let state = clip_to_data_row(dc, scrolled_row, body).unwrap();
            // Mimic a quota stripe that crosses the header-body boundary.
            fill_rect(
                dc,
                RECT {
                    left: 19,
                    top: 19,
                    right: 40,
                    bottom: 30,
                },
                ACCENT,
            );
            RestoreDC(dc, state);
            assert_eq!(GetPixel(dc, 29, 19), rgb(WHITE));
            assert_eq!(GetPixel(dc, 29, 23), rgb(WHITE));
            assert_eq!(GetPixel(dc, 29, 24), rgb(ACCENT));
            assert_eq!(GetPixel(dc, 29, 29), rgb(ACCENT));
            SelectObject(dc, previous);
            DeleteObject(bmp);
            DeleteDC(dc);
        }
    }

    #[test]
    fn corners_have_fractional_coverage_at_each_scale() {
        for d in [96, 120, 144, 192] {
            let (width, height, r) = (
                scale(114, d) as usize,
                scale(36, d) as usize,
                scale(8, d) as usize,
            );
            let plate = Plate {
                outside: WHITE,
                edge: ACCENT,
                face: ACCENT,
            };
            let data = plate.raster(width, height, r, scale(1, d) as usize);
            assert_eq!(data[0], WHITE);
            assert_eq!(data[width / 2], ACCENT);
            let mut partial = 0;
            for y in 0..r {
                for x in 0..r {
                    let pixel = data[y * width + x];
                    assert_eq!(pixel, data[y * width + width - 1 - x]);
                    assert_eq!(pixel, data[(height - y - 1) * width + x]);
                    if pixel != WHITE && pixel != ACCENT {
                        partial += 1;
                    }
                }
            }
            assert!(partial >= r, "{d} DPI: only {partial} intermediate pixels");
        }
    }
}
