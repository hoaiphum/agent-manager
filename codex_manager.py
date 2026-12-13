import secrets
import tempfile
from concurrent.futures import ThreadPoolExecutor
from threading import Lock

import os
import json
import time
import base64
import math
import shutil
import subprocess
import webbrowser
from datetime import datetime, timezone
from pathlib import Path
from flask import Flask, render_template, request, jsonify
import requests

app = Flask(__name__)

# Cấu hình đường dẫn
CODEX_DIR = Path(os.environ.get("CODEX_HOME", Path.home() / ".codex"))
AUTH_FILE = CODEX_DIR / "auth.json"
VAULT_DIR = CODEX_DIR / "accounts_vault"


def decode_jwt_payload(token: str) -> dict:
    """Giải mã thông tin user & plan từ id_token hoặc access_token của OpenAI."""
    try:
        parts = token.split(".")
        if len(parts) < 2:
            return {}
        payload = parts[1]
        payload += "=" * ((4 - len(payload) % 4) % 4)
        decoded = base64.urlsafe_b64decode(payload.encode("utf-8"))
        value = json.loads(decoded)
        return value if isinstance(value, dict) else {}
    except Exception:
        return {}


def parse_auth_info(auth_data: dict) -> dict:
    """Trích xuất email, plan và account_id từ nội dung auth.json."""
    if not isinstance(auth_data, dict) or not isinstance(auth_data.get("tokens"), dict):
        raise ValueError("Phiên Codex không hợp lệ.")
    tokens = auth_data["tokens"]
    id_token = tokens.get("id_token", "")
    access_token = tokens.get("access_token", "")
    account_id = tokens.get("account_id", "")

    if not isinstance(access_token, str) or not access_token.isascii() or any(ord(ch) <= 32 or ord(ch) == 127 for ch in access_token):
        raise ValueError("Token không hợp lệ.")
    id_claims = decode_jwt_payload(id_token)
    acc_claims = decode_jwt_payload(access_token)

    auth_meta = id_claims.get("https://api.openai.com/auth", {}) or acc_claims.get(
        "https://api.openai.com/auth", {}
    )
    if not isinstance(auth_meta, dict):
        auth_meta = {}
    profile_meta = acc_claims.get("https://api.openai.com/profile", {})
    if not isinstance(profile_meta, dict):
        profile_meta = {}

    email = (
        id_claims.get("email")
        or profile_meta.get("email")
        or "unknown@openai.com"
    )
    plan = (
        auth_meta.get("chatgpt_plan_type")
        or id_claims.get("chatgpt_plan_type")
        or "unknown"
    )
    acc_id = account_id or auth_meta.get("chatgpt_account_id") or "default"

    if not isinstance(acc_id, str) or not acc_id.isascii() or any(ord(ch) <= 32 or ord(ch) == 127 for ch in acc_id):
        raise ValueError("Mã tài khoản không hợp lệ.")
    return {
        "email": email if isinstance(email, str) else "Không rõ email",
        "plan": plan.upper() if isinstance(plan, str) else "UNKNOWN",
        "account_id": acc_id,
        "access_token": access_token,
    }


def parse_codex_quota(data: dict) -> dict:
    """API trả phần đã dùng; giữ dữ liệu thiếu là None thay vì giả định 0%."""
    rate_limit = data.get("rate_limit") if isinstance(data, dict) else None
    if not isinstance(rate_limit, dict):
        return {"error": "API chưa trả dữ liệu quota cho tài khoản này"}

    now = time.time()

    def finite(value):
        try:
            return type(value) in (int, float) and math.isfinite(value)
        except OverflowError:
            return False

    def reset_time(window):
        reset_ts = window.get("reset_at")
        if not finite(reset_ts):
            after = window.get("reset_after_seconds")
            reset_ts = now + after if finite(after) else None
        return reset_ts if finite(reset_ts) else None

    def format_reset(reset_ts):
        if reset_ts is None:
            return "--"
        diff = math.ceil(reset_ts - now)
        if diff <= 0:
            return "Đang chờ cập nhật"
        hours, mins = divmod(math.ceil(diff / 60), 60)
        if hours >= 24:
            days, hrs = divmod(hours, 24)
            return f"{days}d {hrs}h"
        return f"{hours}h {mins}m"

    result = {"allowed": rate_limit.get("allowed")}
    for key in ("5h", "7d"):
        result.update({f"{key}_used": None, f"{key}_remaining": None,
                       f"{key}_reset": "--", f"{key}_reset_at": None})
    for field, fallback in (("primary_window", "5h"), ("secondary_window", "7d")):
        window = rate_limit.get(field)
        if not isinstance(window, dict):
            continue
        # Một số gói chỉ có weekly ở primary_window.
        duration = window.get("limit_window_seconds")
        key = {18000: "5h", 604800: "7d"}.get(duration) if type(duration) is int else None
        if key is None:
            if duration is not None:
                continue
            key = fallback
        used = window.get("used_percent")
        if not finite(used) or not 0 <= used <= 100:
            continue
        reset = reset_time(window)
        result.update({f"{key}_used": used, f"{key}_remaining": 100 - used,
                       f"{key}_reset": format_reset(reset), f"{key}_reset_at": reset})
    if all(result[f"{key}_used"] is None for key in ("5h", "7d")):
        return {"error": "API chưa trả dữ liệu quota hợp lệ (5 giờ / 7 ngày)"}
    return result


def fetch_codex_quota(access_token: str, account_id: str) -> dict:
    """Truy vấn hạn mức sử dụng 5 giờ và 7 ngày từ API của ChatGPT/Codex."""
    if not access_token:
        return {"error": "Thiếu token"}

    headers = {
        "Authorization": f"Bearer {access_token}",
        "Accept": "application/json",
        "User-Agent": "CodexDesktop/1.0",
    }
    if account_id and account_id != "default":
        headers["ChatGPT-Account-Id"] = account_id

    try:
        resp = requests.get(
            "https://chatgpt.com/backend-api/wham/usage",
            headers=headers,
            timeout=(3, 5),
            allow_redirects=False,
        )
        if resp.status_code == 401:
            return {"error": "Token hết hạn (Cần login lại)"}
        if resp.status_code != 200:
            return {"error": f"HTTP {resp.status_code}"}

        return parse_codex_quota(resp.json())
    except requests.Timeout:
        return {"error": "Hết thời gian chờ dữ liệu quota."}
    except (requests.RequestException, ValueError):
        return {"error": "Không đọc được dữ liệu quota. Thử làm mới sau."}


SESSION_TOKEN = secrets.token_urlsafe(32)
DEMO_MODE = False
AUTH_LOCK = Lock()


@app.before_request
def protect_dashboard():
    if request.host.split(":", 1)[0].lower() not in {"localhost", "127.0.0.1"}:
        return jsonify(ok=False, message="Dashboard chỉ dùng trên máy này."), 403
    if request.path.startswith("/api/") and request.method not in {"GET", "HEAD", "OPTIONS"}:
        token = request.headers.get("X-Agent-Manager-Token", "")
        if not secrets.compare_digest(token.encode(), SESSION_TOKEN.encode()):
            return jsonify(ok=False, message="Trang đã hết phiên. Tải lại dashboard rồi thử lại."), 403
        if not request.is_json or not isinstance(request.get_json(silent=True), dict):
            return jsonify(ok=False, message="Dữ liệu yêu cầu không hợp lệ."), 400


@app.after_request
def security_headers(response):
    response.headers["X-Content-Type-Options"] = "nosniff"
    response.headers["Referrer-Policy"] = "no-referrer"
    response.headers["X-Frame-Options"] = "DENY"
    response.headers["Content-Security-Policy"] = (
        "default-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; "
        "script-src 'self'; style-src 'self'; form-action 'self'"
    )
    if request.path == "/" or request.path.startswith("/api/"):
        response.headers["Cache-Control"] = "no-store"
    return response


def read_session(path):
    raw = path.read_bytes()
    doc = json.loads(raw)
    info = parse_auth_info(doc)
    if not info["access_token"] or info["account_id"] == "default":
        raise ValueError("Không nhận diện được phiên Codex ChatGPT. Hãy đăng nhập lại trong Codex.")
    return raw, info


def signature(info):
    return info["email"].casefold(), info["account_id"]


def path_for_record(name):
    if (not isinstance(name, str) or len(name) > 180 or not name.lower().endswith(".json")
            or not all(c.isalnum() or c in "._-@" for c in name)
            or name.startswith(".") or name.split(".")[0].upper() in {
                "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$",
                *(f"COM{i}" for i in range(1, 10)), *(f"LPT{i}" for i in range(1, 10)),
            }):
        raise ValueError("Tên bản lưu không hợp lệ.")
    target = VAULT_DIR / name
    if target.is_symlink() or target.resolve().parent != VAULT_DIR.resolve():
        raise ValueError("Bản lưu không phải tệp trực tiếp trong kho.")
    if not target.is_file():
        raise FileNotFoundError("Không tìm thấy bản lưu.")
    return target


def atomic_write(path, raw):
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.is_symlink():
        raise ValueError("Không ghi vào liên kết tệp.")
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".pending-", delete=False) as stage:
        temp_path = Path(stage.name)
        try:
            stage.write(raw)
            stage.flush()
            os.fsync(stage.fileno())
            stage.close()
            os.replace(temp_path, path)
        finally:
            temp_path.unlink(missing_ok=True)


def vault_records():
    records, invalid = {}, 0
    for candidate in sorted(VAULT_DIR.glob("*.json")):
        try:
            raw, info = read_session(path_for_record(candidate.name))
            key = signature(info)
            if key not in records or candidate.stat().st_mtime_ns > records[key][3]:
                records[key] = (candidate, raw, info, candidate.stat().st_mtime_ns)
        except (ValueError, OSError, TypeError, OverflowError):
            invalid += 1
    return records, invalid


def save_session(raw, info):
    from hashlib import sha256
    records, _ = vault_records()
    key = signature(info)
    found = records.get(key)
    path = found[0] if found else VAULT_DIR / ("session-" + sha256(
        json.dumps(key, ensure_ascii=True).encode()).hexdigest() + ".json")
    atomic_write(path, raw)
    return path


def mutation(handler):
    from functools import wraps

    @wraps(handler)
    def wrapped():
        if not AUTH_LOCK.acquire(blocking=False):
            return jsonify(ok=False, message="Đang có thao tác tài khoản khác. Thử lại sau."), 409
        try:
            return handler()
        except FileNotFoundError:
            return jsonify(ok=False, message="Không tìm thấy phiên Codex hoặc bản lưu."), 404
        except (ValueError, TypeError):
            return jsonify(ok=False, message="Bản lưu hoặc dữ liệu phiên không hợp lệ."), 400
        except OSError:
            return jsonify(ok=False, message="Không thể đọc hoặc ghi phiên. Kiểm tra quyền thư mục và thử lại."), 500
        finally:
            AUTH_LOCK.release()

    return wrapped


@app.route("/")
def index():
    return render_template("dashboard.html", csrf_token=SESSION_TOKEN, demo_mode=DEMO_MODE, codex_dir=str(CODEX_DIR))


@app.route("/api/accounts")
def api_accounts():
    # Capture under the mutation lock, but never hold it during network requests.
    if not AUTH_LOCK.acquire(blocking=False):
        return jsonify(ok=False, message="Đang cập nhật phiên. Thử làm mới sau."), 409
    try:
        warnings = []
        try:
            _, active = read_session(AUTH_FILE)
        except FileNotFoundError:
            active = None
        except (ValueError, OSError, TypeError):
            active = None
            warnings.append("Không đọc được phiên Codex hiện tại.")
        records, invalid = vault_records()
        if invalid:
            warnings.append(f"Đã bỏ qua {invalid} bản lưu không đọc được.")
        active_key = signature(active) if active else None
        rows = [(file.name, info, key == active_key) for key, (file, _, info, _) in records.items()]
        if active:
            rows = [(name, active if current else info, current) for name, info, current in rows]
            if active_key not in records:
                rows.append((None, active, True))
    finally:
        AUTH_LOCK.release()

    def check(row):
        name, info, current = row
        return dict(filename=name, email=info["email"], plan=info["plan"],
                    is_active=current, saved=name is not None,
                    quota=fetch_codex_quota(info["access_token"], info["account_id"]))

    rows.sort(key=lambda row: (not row[2], row[1]["email"].casefold(), row[0] or ""))
    with ThreadPoolExecutor(max_workers=4) as pool:
        accounts = list(pool.map(check, rows))
    return jsonify(accounts=accounts, warnings=warnings, demo=DEMO_MODE, checked_at=datetime.now(timezone.utc).isoformat())


@app.route("/api/import-current", methods=["POST"])
@mutation
def api_import_current():
    raw, info = read_session(AUTH_FILE)
    save_session(raw, info)
    return jsonify(ok=True, message="Đã lưu phiên Codex hiện tại.")


@app.route("/api/login-new", methods=["POST"])
@mutation
def api_login_new():
    if AUTH_FILE.is_file():
        try:
            raw, info = read_session(AUTH_FILE)
        except ValueError:
            return jsonify(ok=False, message="Phiên hiện tại không đọc được. Hãy đăng nhập trong Codex Desktop trước."), 409
        save_session(raw, info)
    # Prefer the Windows executable shim instead of the PowerShell wrapper.
    cli = (shutil.which("codex.cmd") or shutil.which("codex.exe")) if os.name == "nt" else shutil.which("codex")
    if not cli:
        return jsonify(ok=False, message="Không tìm thấy Codex CLI. Đăng nhập trong Codex Desktop rồi lưu phiên hiện tại."), 404
    try:
        proc = subprocess.run([cli, "login"], timeout=180, check=False,
                              env={**os.environ, "CODEX_HOME": str(CODEX_DIR)})
    except subprocess.TimeoutExpired:
        return jsonify(ok=False, message="Hết thời gian chờ đăng nhập (3 phút)."), 408
    if proc.returncode != 0 or not AUTH_FILE.is_file():
        return jsonify(ok=False, message="Đăng nhập bị hủy hoặc không tạo phiên Codex mới."), 400
    raw, info = read_session(AUTH_FILE)
    save_session(raw, info)
    return jsonify(ok=True, message="Đã lưu phiên Codex sau khi đăng nhập.")


@app.route("/api/switch", methods=["POST"])
@mutation
def api_switch():
    target = path_for_record(request.json.get("filename"))
    raw, info = read_session(target)
    if AUTH_FILE.is_file():
        previous_raw, previous = read_session(AUTH_FILE)
        if signature(info) == signature(previous):
            return jsonify(ok=True, restart_required=False, message="Đây là phiên hiện tại.")
        save_session(previous_raw, previous)
    atomic_write(AUTH_FILE, raw)
    return jsonify(ok=True, restart_required=True, message="Đã đổi phiên. Mở lại Codex để dùng tài khoản vừa chọn.")


@app.route("/api/delete", methods=["POST"])
@mutation
def api_delete():
    target = path_for_record(request.json.get("filename"))
    # Delete saved copies for this identity, never the live auth file.
    _, info = read_session(target)
    key = signature(info)
    for candidate in VAULT_DIR.glob("*.json"):
        try:
            path = path_for_record(candidate.name)
            _, candidate_info = read_session(path)
        except (OSError, ValueError, TypeError):
            continue
        if signature(candidate_info) == key:
            path.unlink()
    return jsonify(ok=True, message="Đã xóa bản lưu; phiên Codex đang mở không thay đổi.")


if __name__ == "__main__":
    from argparse import ArgumentParser
    parser = ArgumentParser(description="Agent Manager (chỉ dùng local)")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--no-browser", action="store_true")
    options = parser.parse_args()
    url = f"http://127.0.0.1:{options.port}"
    print(f"Agent Manager: {url}")
    if not options.no_browser:
        webbrowser.open(url)
    app.run(host="127.0.0.1", port=options.port, debug=False)
