use serde_json::Value;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Networking::WinHttp::*,
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    },
};

pub type Result<T> = std::result::Result<T, &'static str>;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn local(ts: u64) -> String {
    let Some(ticks) = ts
        .checked_add(11_644_473_600)
        .and_then(|s| s.checked_mul(10_000_000))
    else {
        return "Không rõ".into();
    };
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut time = SYSTEMTIME::default();
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut time) == 0
        {
            return "Không rõ".into();
        }
    }
    format!(
        "{:02}:{:02} · {:02}/{:02}",
        time.wHour, time.wMinute, time.wDay, time.wMonth
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    pub remaining: f64,
    pub reset: Option<u64>,
}
impl Limit {
    pub fn percent(&self) -> String {
        let p = self.remaining;
        if p.fract() == 0.0 {
            format!("{p:.0}%")
        } else if p < 0.1 {
            "<0,1%".into()
        } else if p > 99.9 {
            ">99,9%".into()
        } else {
            format!("{p:.1}%").replace('.', ",")
        }
    }
    pub fn delay(&self, time: u64) -> String {
        let Some(at) = self.reset else {
            return "Chưa rõ giờ đặt lại".into();
        };
        let m = at.saturating_sub(time).div_ceil(60);
        match m {
            0 => "Đến hạn · hãy làm mới".into(),
            1..=59 => format!("Đặt lại sau {m} phút"),
            60..=1439 => format!("Đặt lại sau {} giờ {} phút", m / 60, m % 60),
            _ => format!("Đặt lại sau {} ngày {} giờ", m / 1440, m / 60 % 24),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quota {
    pub limits: [Option<Limit>; 2],
    pub blocked: bool,
}
pub fn parse(v: &Value, time: u64) -> Result<Quota> {
    let rate = &v["rate_limit"];
    let mut q = Quota {
        blocked: rate["allowed"].as_bool() == Some(false),
        ..Quota::default()
    };
    for (fallback, field) in ["primary_window", "secondary_window"].iter().enumerate() {
        let win = &rate[*field];
        let index = match win.get("limit_window_seconds") {
            Some(t) => match t.as_u64() {
                Some(18000) => 0,
                Some(604800) => 1,
                _ => continue,
            },
            None => fallback,
        };
        let Some(used) = win["used_percent"]
            .as_f64()
            .filter(|x| (0.0..=100.0).contains(x))
        else {
            continue;
        };
        let reset = win["reset_at"]
            .as_u64()
            .or_else(|| {
                win["reset_after_seconds"]
                    .as_u64()
                    .and_then(|n| time.checked_add(n))
            })
            .filter(|x| *x <= 253402300799);
        q.limits[index] = Some(Limit {
            remaining: 100. - used,
            reset,
        });
    }
    if q.limits == [None, None] {
        Err("Chưa có dữ liệu hạn mức")
    } else {
        Ok(q)
    }
}

const NET: &str = "Không kết nối được · thử lại sau";
fn check(ok: i32) -> Result<()> {
    if ok == 0 {
        Err(NET)
    } else {
        Ok(())
    }
}
struct Internet(*mut c_void);
impl Drop for Internet {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn handle(ptr: *mut c_void) -> Result<Internet> {
    if ptr.is_null() {
        Err(NET)
    } else {
        Ok(Internet(ptr))
    }
}

// Never use a host, URL or redirect supplied by a session file. Keep TLS validation on.
pub fn fetch(token: &str, id: &str) -> Result<Quota> {
    if !matches!(token.len(), 1..=32768)
        || !matches!(id.len(), 1..=256)
        || !token
            .bytes()
            .chain(id.bytes())
            .all(|b| b.is_ascii_graphic())
    {
        return Err("Phiên không hợp lệ");
    }
    unsafe {
        let session = handle(WinHttpOpen(
            w!("Agent Manager/0.1"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(session.0, 3500, 4500, 5000, 7000))?;
        let conn = handle(WinHttpConnect(session.0, w!("chatgpt.com"), 443, 0))?;
        let request = handle(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            w!("/backend-api/wham/usage"),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disabled = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
        check(WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disabled as *const u32).cast(),
            4,
        ))?;
        let headers:Vec<_>=format!("Authorization: Bearer {token}\r\nChatGPT-Account-Id: {id}\r\nAccept: application/json\r\n").encode_utf16().collect();
        check(WinHttpSendRequest(
            request.0,
            headers.as_ptr(),
            headers.len() as u32,
            null(),
            0,
            0,
            0,
        ))?;
        check(WinHttpReceiveResponse(request.0, null_mut()))?;
        let mut status = 0u32;
        let mut len = 4u32;
        check(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut len,
            null_mut(),
        ))?;
        match status {
            200 => (),
            401 => return Err("Hết phiên · đăng nhập lại"),
            403 => return Err("Không được phép xem hạn mức"),
            429 => return Err("Quá nhiều yêu cầu · thử lại sau"),
            _ => return Err("Không nhận được hạn mức"),
        }
        let mut data = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut n = 0u32;
            check(WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut n,
            ))?;
            if n == 0 {
                break;
            }
            if data.len() + n as usize > 1024 * 1024 {
                return Err("Dữ liệu quá lớn");
            }
            data.extend_from_slice(&buf[..n as usize]);
        }
        parse(
            &serde_json::from_slice(&data).map_err(|_| "Phản hồi không hợp lệ")?,
            now(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn maps_remaining_and_true_window_lengths() {
        let q=parse(&json!({"rate_limit":{"allowed":false,"primary_window":{"used_percent":16,"limit_window_seconds":604800,"reset_after_seconds":30}}}),1_000).unwrap();
        assert_eq!(
            q.limits,
            [
                None,
                Some(Limit {
                    remaining: 84.,
                    reset: Some(1030)
                })
            ]
        );
        assert!(q.blocked);
    }
    #[test]
    fn invalid_values_never_imply_zero() {
        for bad in [
            json!(false),
            json!("16"),
            json!(-1),
            json!(120),
            json!(null),
        ] {
            assert!(parse(
                &json!({"rate_limit":{"primary_window":{"used_percent":bad}}}),
                0
            )
            .is_err());
        }
        assert!(parse(&json!({"rate_limit":{"primary_window":{"used_percent":20,"limit_window_seconds":3600}}}),0).is_err());
    }
    #[test]
    fn handles_zero_and_past_reset() {
        let q=parse(&json!({"rate_limit":{"primary_window":{"used_percent":100,"reset_at":200},"secondary_window":{"used_percent":0}}}),234).unwrap();
        assert_eq!(q.limits[0].unwrap().percent(), "0%");
        assert!(q.limits[0].unwrap().delay(234).contains("Đến hạn"));
        assert_eq!(q.limits[1].unwrap().percent(), "100%");
    }
    #[test]
    fn invalid_headers_rejected_before_network() {
        assert!(fetch("demo\nbad", "fake").is_err());
        assert!(fetch("fake", "bad\rvalue").is_err());
    }
}
