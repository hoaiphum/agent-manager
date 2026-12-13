//! Local Codex sessions. Never pass tokens or raw files back to the UI thread.
use crate::quota::{self, Limit, Quota, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::SystemTime,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::*,
    Storage::FileSystem::{
        MoveFileExW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    },
};

const IO: &str = "Không truy cập được tệp phiên. Kiểm tra quyền thư mục.";
const INVALID: &str = "Phiên không hợp lệ. Hãy đăng nhập lại trong Codex.";
const STALE: &str = "Tài khoản vừa thay đổi. Hãy làm mới trước khi tiếp tục.";
const VAULT: &str = "accounts_vault";
const MAX: u64 = 2 * 1024 * 1024;

#[derive(PartialEq, Eq, Clone, PartialOrd, Ord)]
pub struct Identity {
    pub email: String,
    pub id: String,
}
#[derive(Clone)]
pub struct Row {
    pub key: Identity,
    pub plan: String,
    pub active: bool,
    pub saved: bool,
    pub legacy: bool,
    pub quota: Result<Quota>,
}
pub struct Snapshot {
    pub rows: Vec<Row>,
    pub skipped: usize,
    pub checked: u64,
}
pub enum Action {
    Save,
    Switch,
    Remove,
}

impl Snapshot {
    pub fn active(&self) -> Option<&Row> {
        self.rows.iter().find(|r| r.active)
    }
    pub fn demo() -> Self {
        let time = quota::now();
        let rows = [
            ("minh", "Plus", 69, 54, 9300, 313920),
            ("maya", "Pro", 94, 78, 12420, 535200),
            ("linh", "Plus", 0, 19, 2280, 207720),
            ("vu", "Plus", 0, 0, 0, 0),
        ]
        .into_iter()
        .map(|(name, plan, left, week, a, b)| Row {
            key: Identity {
                email: format!("{name}@studio.example"),
                id: format!("demo-{name}"),
            },
            plan: plan.into(),
            active: name == "minh",
            saved: true,
            legacy: false,
            quota: if name == "vu" {
                Err("Phiên mẫu hết hạn")
            } else {
                Ok(Quota {
                    limits: [
                        Some(Limit {
                            remaining: left as f64,
                            reset: Some(time + a),
                        }),
                        Some(Limit {
                            remaining: week as f64,
                            reset: Some(time + b),
                        }),
                    ],
                    blocked: left == 0,
                })
            },
        })
        .collect();
        Self {
            rows,
            skipped: 0,
            checked: time,
        }
    }
    pub fn simulate_add(&mut self) {
        let key = Identity {
            email: "an@studio.example".into(),
            id: "demo-an".into(),
        };
        for row in &mut self.rows {
            row.saved |= row.active;
            row.active = false;
        }
        if let Some(row) = self.rows.iter_mut().find(|row| row.key == key) {
            row.active = true;
            row.saved = true;
        } else {
            self.rows.insert(
                0,
                Row {
                    key,
                    plan: "Plus".into(),
                    active: true,
                    saved: true,
                    legacy: false,
                    quota: Err("Chưa có dữ liệu mẫu"),
                },
            );
        }
        self.checked = quota::now();
    }
    pub fn simulate(&mut self, action: Action, key: &Identity) {
        match action {
            Action::Save => {
                for r in &mut self.rows {
                    if r.active {
                        r.saved = true;
                    }
                }
            }
            Action::Switch => {
                for r in &mut self.rows {
                    r.saved |= r.active;
                    r.active = &r.key == key;
                }
            }
            Action::Remove => {
                self.rows.retain(|r| &r.key != key || r.active);
                for r in &mut self.rows {
                    if &r.key == key {
                        r.saved = false;
                    }
                }
            }
        }
    }
}

pub fn home() -> Result<PathBuf> {
    let path = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))
        .ok_or(IO)?;
    if !path.is_absolute() || path.to_string_lossy().starts_with(r"\\") {
        return Err("CODEX_HOME phải là đường dẫn cục bộ tuyệt đối.");
    }
    Ok(path)
}
fn exists_regular(path: &Path, dir: bool) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Ok(m)
            if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                && (if dir { m.is_dir() } else { m.is_file() }) =>
        {
            Ok(true)
        }
        _ => Err(IO),
    }
}

fn protected(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err("Windows không thể bảo vệ hoặc mở bản lưu của người dùng này.");
        }
        let data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(data)
    }
}
fn claims(token: &str) -> Value {
    token
        .split('.')
        .nth(1)
        .and_then(|s| URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).ok())
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

struct Session {
    raw: Vec<u8>,
    key: Identity,
    plan: String,
    token: String,
}
impl Session {
    fn parse(raw: Vec<u8>) -> Result<Self> {
        let doc: Value = serde_json::from_slice(&raw).map_err(|_| INVALID)?;
        let t = &doc["tokens"];
        let token = t["access_token"]
            .as_str()
            .filter(|s| {
                !s.is_empty() && s.len() <= 32768 && s.bytes().all(|b| b.is_ascii_graphic())
            })
            .ok_or(INVALID)?;
        let id = claims(t["id_token"].as_str().unwrap_or_default());
        let access = claims(token);
        let auth = "https://api.openai.com/auth";
        let account = t["account_id"]
            .as_str()
            .or_else(|| id[auth]["chatgpt_account_id"].as_str())
            .or_else(|| access[auth]["chatgpt_account_id"].as_str())
            .filter(|s| !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or(INVALID)?;
        let email = id["email"]
            .as_str()
            .or_else(|| access["https://api.openai.com/profile"]["email"].as_str())
            .filter(|s| !s.is_empty() && s.len() <= 320 && !s.chars().any(char::is_control))
            .ok_or(INVALID)?
            .to_lowercase();
        let plan = id[auth]["chatgpt_plan_type"]
            .as_str()
            .or_else(|| access[auth]["chatgpt_plan_type"].as_str())
            .or_else(|| id["chatgpt_plan_type"].as_str())
            .filter(|s| !s.is_empty() && s.len() < 64 && !s.chars().any(char::is_control))
            .unwrap_or("Chưa rõ")
            .to_string();
        Ok(Self {
            raw,
            key: Identity {
                email,
                id: account.into(),
            },
            plan,
            token: token.into(),
        })
    }
    fn read(path: &Path) -> Result<Self> {
        if !exists_regular(path, false)? {
            return Err(STALE);
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|_| IO)?;
        let mut raw = Vec::new();
        file.take(MAX + 1).read_to_end(&mut raw).map_err(|_| IO)?;
        if raw.len() as u64 > MAX {
            return Err(INVALID);
        }
        if path.extension() == Some(OsStr::new("amv")) {
            raw = protected(&raw, false)?;
        }
        Self::parse(raw)
    }
}

struct Saved {
    session: Session,
    edited: SystemTime,
    paths: Vec<PathBuf>,
}
fn scan(root: &Path) -> Result<(BTreeMap<Identity, Saved>, usize)> {
    let mut data = BTreeMap::<Identity, Saved>::new();
    let mut skipped = 0;
    let dir = root.join(VAULT);
    exists_regular(root, true)?;
    if exists_regular(&dir, true)? {
        for item in fs::read_dir(dir).map_err(|_| IO)? {
            let path = item.map_err(|_| IO)?.path();
            if !matches!(
                path.extension().and_then(OsStr::to_str),
                Some("json" | "amv")
            ) {
                continue;
            }
            let Ok(session) = Session::read(&path) else {
                skipped += 1;
                continue;
            };
            let edited = fs::symlink_metadata(&path)
                .and_then(|m| m.modified())
                .map_err(|_| IO)?;
            if let Some(entry) = data.get_mut(&session.key) {
                entry.paths.push(path);
                if edited > entry.edited {
                    entry.edited = edited;
                    entry.session = session;
                }
            } else {
                data.insert(
                    session.key.clone(),
                    Saved {
                        session,
                        edited,
                        paths: vec![path],
                    },
                );
            }
        }
    }
    Ok((data, skipped))
}
pub fn load(root: &Path) -> Result<Snapshot> {
    let (mut data, mut skipped) = scan(root)?;
    let auth = root.join("auth.json");
    let mut active = None;
    if exists_regular(&auth, false)? {
        if let Ok(session) = Session::read(&auth) {
            let key = session.key.clone();
            let paths = data.remove(&key).map(|s| s.paths).unwrap_or_default();
            data.insert(
                key.clone(),
                Saved {
                    session,
                    edited: SystemTime::now(),
                    paths,
                },
            );
            active = Some(key);
        } else {
            skipped += 1;
        }
    }
    let mut jobs: Vec<_> = data.into_values().collect();
    let mut rows = Vec::new();
    for chunk in jobs.chunks_mut(4) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|record| {
                    scope.spawn(move || {
                        let s = &record.session;
                        let quota = quota::fetch(&s.token, &s.key.id);
                        Row {
                            key: s.key.clone(),
                            plan: s.plan.clone(),
                            active: false,
                            saved: !record.paths.is_empty(),
                            legacy: record
                                .paths
                                .iter()
                                .any(|p| p.extension() == Some(OsStr::new("json"))),
                            quota,
                        }
                    })
                })
                .collect();
            for h in handles {
                let mut row = h.join().map_err(|_| IO)?;
                row.active = active.as_ref() == Some(&row.key);
                rows.push(row);
            }
            Ok::<(), &str>(())
        })?;
    }
    rows.sort_by_key(|r| !r.active);
    Ok(Snapshot {
        rows,
        skipped,
        checked: quota::now(),
    })
}

fn random_name() -> Result<String> {
    let mut id = [0u8; 16];
    if unsafe {
        BCryptGenRandom(
            null_mut(),
            id.as_mut_ptr(),
            16,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    } < 0
    {
        return Err(IO);
    }
    Ok(format!("{:032x}", u128::from_le_bytes(id)))
}
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}
fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    exists_regular(path, false)?;
    let temp = path
        .parent()
        .ok_or(IO)?
        .join(format!(".pending-{}", random_name()?));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|_| IO)?;
    let result = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    if result.is_err()
        || unsafe {
            MoveFileExW(
                wide(&temp).as_ptr(),
                wide(path).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
    {
        let _ = fs::remove_file(&temp);
        return Err(IO);
    }
    Ok(())
}
fn save(dir: &Path, s: &Session, records: &BTreeMap<Identity, Saved>) -> Result<()> {
    let existing = records.get(&s.key).and_then(|entry| {
        entry
            .paths
            .iter()
            .find(|p| p.extension() == Some(OsStr::new("amv")))
    });
    let path = match existing {
        Some(p) => p.clone(),
        None => dir.join(format!("native-{}.amv", random_name()?)),
    };
    let blob = protected(&s.raw, true)?;
    if blob.len() as u64 > MAX {
        return Err(INVALID);
    }
    atomic_write(&path, &blob)
}

/// The Add workflow follows only the requested sign-in, not later account changes.
pub struct PendingAdd {
    initial: Option<Identity>,
}

impl PendingAdd {
    pub fn begin(root: &Path) -> Result<Self> {
        let path = root.join("auth.json");
        if !exists_regular(root, true)? || !exists_regular(&path, false)? {
            return Ok(Self { initial: None });
        }
        // An unsupported or damaged document is not a valid session to preserve.
        let old = match Session::read(&path) {
            Ok(session) => session,
            Err(INVALID) => return Ok(Self { initial: None }),
            Err(error) => return Err(error),
        };
        change(root, Action::Save, &old.key, Some(&old.key))?;
        Ok(Self {
            initial: Some(old.key),
        })
    }

    pub fn save_if_new(&self, root: &Path, should_stop: impl FnOnce() -> bool) -> Result<bool> {
        if !exists_regular(root, true)? {
            return Ok(false);
        }
        let path = root.join("auth.json");
        if !exists_regular(&path, false)? {
            return Ok(false);
        }
        let current = match Session::read(&path) {
            Ok(session) => session,
            Err(INVALID | STALE | IO) => return Ok(false),
            Err(error) => return Err(error),
        };
        if self.initial.as_ref() == Some(&current.key) || should_stop() {
            return Ok(false);
        }
        // The normal vault path rechecks the active identity under its write lock.
        match change(root, Action::Save, &current.key, Some(&current.key)) {
            Ok(()) => Ok(true),
            Err(STALE | INVALID) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

pub fn change(
    root: &Path,
    action: Action,
    key: &Identity,
    expected: Option<&Identity>,
) -> Result<()> {
    if !exists_regular(root, true)? {
        return Err(STALE);
    }
    let dir = root.join(VAULT);
    if !exists_regular(&dir, true)? {
        fs::create_dir(&dir).map_err(|_| IO)?;
    }
    let lock = dir.join(".native.lock");
    exists_regular(&lock, false)?;
    let _guard = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(lock)
        .map_err(|_| "Kho đang bận hoặc không ghi được.")?;
    let (records, _) = scan(root)?;
    let auth = root.join("auth.json");
    let active = if exists_regular(&auth, false)? {
        Some(Session::read(&auth)?)
    } else {
        None
    };
    if active.as_ref().map(|s| &s.key) != expected {
        return Err(STALE);
    }
    match action {
        Action::Save => {
            let session = active.as_ref().filter(|s| &s.key == key).ok_or(STALE)?;
            save(&dir, session, &records)
        }
        Action::Switch => {
            let target = &records.get(key).ok_or(STALE)?.session;
            if let Some(old) = &active {
                if &old.key == key {
                    return Err(STALE);
                }
                save(&dir, old, &records)?;
                if Session::read(&auth)?.raw != old.raw {
                    return Err(STALE);
                }
            } else if exists_regular(&auth, false)? {
                return Err(STALE);
            }
            atomic_write(&auth, &target.raw)
        }
        Action::Remove => {
            let item = records.get(key).ok_or(STALE)?;
            for path in &item.paths {
                if path.parent() != Some(dir.as_path()) || Session::read(path)?.key != *key {
                    return Err(STALE);
                }
            }
            for path in &item.paths {
                fs::remove_file(path).map_err(|_| IO)?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let d = env::temp_dir().join(format!("agent-native-test-{}", random_name().unwrap()));
            fs::create_dir(&d).unwrap();
            Self(d)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            if self.0.parent() == Some(env::temp_dir().as_path())
                && self
                    .0
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("agent-native-test-")
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }
    fn data(id: &str) -> Session {
        let payload = URL_SAFE_NO_PAD.encode(format!(r#"{{"email":"{id}@example.test"}}"#));
        Session::parse(serde_json::to_vec(&json!({"tokens":{"id_token":format!("test.{payload}.test"),"access_token":"fake-local-only","account_id":id}})).unwrap()).unwrap()
    }
    #[test]
    fn protected_save_switch_remove_without_touching_real_sessions() {
        let root = Temp::new();
        let auth = root.0.join("auth.json");
        let a = data("one");
        let b = data("two");
        atomic_write(&auth, &a.raw).unwrap();
        change(&root.0, Action::Save, &a.key, Some(&a.key)).unwrap();
        let saved = scan(&root.0).unwrap().0;
        let file = &saved[&a.key].paths[0];
        assert!(file.extension().unwrap() == "amv");
        assert_ne!(fs::read(file).unwrap(), a.raw);
        assert_eq!(saved[&a.key].session.raw, a.raw);
        atomic_write(&auth, &b.raw).unwrap();
        assert!(change(&root.0, Action::Switch, &a.key, Some(&a.key)).is_err());
        assert_eq!(fs::read(&auth).unwrap(), b.raw);
        change(&root.0, Action::Switch, &a.key, Some(&b.key)).unwrap();
        assert_eq!(fs::read(&auth).unwrap(), a.raw);
        assert_eq!(scan(&root.0).unwrap().0[&b.key].session.raw, b.raw);
        change(&root.0, Action::Remove, &a.key, Some(&a.key)).unwrap();
        assert_eq!(fs::read(&auth).unwrap(), a.raw);
        assert_eq!(scan(&root.0).unwrap().0.len(), 1);
    }
    #[test]
    fn add_preserves_previous_then_auto_saves_only_a_different_valid_session() {
        let root = Temp::new();
        let auth = root.0.join("auth.json");
        let old = data("before");
        let new = data("after");
        atomic_write(&auth, &old.raw).unwrap();
        let add = PendingAdd::begin(&root.0).unwrap();
        assert!(scan(&root.0).unwrap().0.contains_key(&old.key));
        let mut rotated: Value = serde_json::from_slice(&old.raw).unwrap();
        rotated["tokens"]["access_token"] = json!("refreshed-same-account");
        atomic_write(&auth, &serde_json::to_vec(&rotated).unwrap()).unwrap();
        assert!(!add.save_if_new(&root.0, || false).unwrap());
        atomic_write(&auth, b"{ log in").unwrap();
        assert!(!add.save_if_new(&root.0, || false).unwrap());
        atomic_write(&auth, &new.raw).unwrap();
        assert!(!add.save_if_new(&root.0, || true).unwrap());
        assert!(!scan(&root.0).unwrap().0.contains_key(&new.key));
        assert!(add.save_if_new(&root.0, || false).unwrap());
        let saved = scan(&root.0).unwrap().0;
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[&new.key].session.raw, new.raw);
        assert_ne!(fs::read(&saved[&new.key].paths[0]).unwrap(), new.raw);
        assert_eq!(fs::read(&auth).unwrap(), new.raw);
    }

    #[test]
    fn add_accepts_the_first_login_when_no_session_exists() {
        let root = Temp::new();
        let add = PendingAdd::begin(&root.0).unwrap();
        assert!(!add.save_if_new(&root.0, || false).unwrap());
        let first = data("first");
        atomic_write(&root.0.join("auth.json"), &first.raw).unwrap();
        assert!(add.save_if_new(&root.0, || false).unwrap());
        assert_eq!(scan(&root.0).unwrap().0.len(), 1);
    }
    #[test]
    fn legacy_records_and_invalid_live_auth() {
        let root = Temp::new();
        let dir = root.0.join(VAULT);
        fs::create_dir(&dir).unwrap();
        let a = data("legacy");
        fs::write(dir.join("demo.json"), &a.raw).unwrap();
        fs::write(dir.join("other.json"), &a.raw).unwrap();
        fs::write(dir.join("broken.json"), "[").unwrap();
        fs::write(dir.join("invalid.amv"), "not encrypted").unwrap();
        let (items, skipped) = scan(&root.0).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(skipped, 2);
        let auth = root.0.join("auth.json");
        fs::write(&auth, "{}").unwrap();
        assert!(change(&root.0, Action::Switch, &a.key, None).is_err());
        assert_eq!(fs::read(&auth).unwrap(), b"{}");
    }
    #[test]
    fn demo_edits_only_in_memory() {
        let mut demo = Snapshot::demo();
        let id = demo.rows[1].key.clone();
        demo.simulate(Action::Switch, &id);
        assert!(demo.active().unwrap().key == id);
        demo.simulate(Action::Remove, &id);
        assert!(!demo.active().unwrap().saved);
        demo.simulate(Action::Save, &id);
        assert!(demo.active().unwrap().saved);
    }
}
