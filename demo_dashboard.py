"""Run an isolated Agent Manager preview, without reading or writing real credentials."""
from argparse import ArgumentParser
from contextlib import contextmanager
import base64
from datetime import datetime, timezone
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import time
from unittest.mock import patch
import webbrowser

import codex_manager as manager


SAMPLE = (
    ("my", "minh@studio.example", "PLUS", 31, 46, 9300, 313920),
    ("maya", "maya@studio.example", "PRO", 6, 22, 12420, 535200),
    ("linh", "linh@studio.example", "PLUS", 100, 81, 2280, 207720),
    ("vu", "vu@studio.example", "PLUS", None, None, 0, 0),
)


def sample_auth(key, email, plan):
    data = {"email": email, "https://api.openai.com/auth": {"chatgpt_plan_type": plan}}
    payload = base64.urlsafe_b64encode(json.dumps(data).encode()).decode().rstrip("=")
    return json.dumps({"tokens": {"id_token": f"demo.{payload}.demo",
                                  "access_token": f"demo-{key}", "account_id": key}}).encode()


@contextmanager
def preview_app():
    with TemporaryDirectory(prefix="agent-manager-demo-") as tmp:
        root = Path(tmp)
        auth = root / "auth.json"
        vault = root / "accounts_vault"
        vault.mkdir()
        now = int(time.time())
        for index, (key, email, plan, *_usage) in enumerate(SAMPLE):
            raw = sample_auth(key, email, plan)
            (vault / f"demo-{key}.json").write_bytes(raw)
            if index == 0:
                auth.write_bytes(raw)

        def quota(_token, key):
            _, _, _, short, week, a, b = next((i for i in SAMPLE if i[0] == key),
                                              (None, None, None, None, None, 0, 0))
            if short is None:
                return {"error": "Phiên mẫu đã hết hạn đăng nhập."}
            return manager.parse_codex_quota({"rate_limit": {"allowed": short < 100,
                "primary_window": {"used_percent": short, "limit_window_seconds": 18000, "reset_at": now + a},
                "secondary_window": {"used_percent": week, "limit_window_seconds": 604800, "reset_at": now + b}}})

        def no_login():
            return manager.jsonify(ok=False, message="Bản xem thử không đăng nhập tài khoản thật."), 400

        with patch.multiple(manager, CODEX_DIR=root, AUTH_FILE=auth, VAULT_DIR=vault, DEMO_MODE=True,
                            fetch_codex_quota=quota), patch.dict(manager.app.view_functions, api_login_new=no_login):
            yield manager.app


if __name__ == "__main__":
    parser = ArgumentParser(description="Agent Manager với dữ liệu mẫu, không truy cập Codex.")
    parser.add_argument("--port", type=int, default=8766)
    parser.add_argument("--no-browser", action="store_true")
    options = parser.parse_args()
    with preview_app() as app:
        url = f"http://127.0.0.1:{options.port}"
        print(f"Agent Manager (demo): {url}")
        if not options.no_browser:
            webbrowser.open(url)
        app.run(host="127.0.0.1", port=options.port, debug=False)
