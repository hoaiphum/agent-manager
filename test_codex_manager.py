import base64
import importlib
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch


class QuotaTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.home = tempfile.TemporaryDirectory()
        cls.env = patch.dict(os.environ, {"CODEX_HOME": cls.home.name})
        cls.env.start()
        cls.manager = importlib.import_module("codex_manager")

    @classmethod
    def tearDownClass(cls):
        cls.env.stop()
        cls.home.cleanup()

    def parse(self, limits):
        with patch.object(self.manager.time, "time", return_value=1000):
            return self.manager.parse_codex_quota({"rate_limit": limits})

    def test_screenshot_usage_is_converted_to_remaining(self):
        q = self.parse({
            "primary_window": {"used_percent": 0, "limit_window_seconds": 18000,
                               "reset_at": 19000},
            "secondary_window": {"used_percent": 16, "limit_window_seconds": 604800,
                                 "reset_at": 605800},
        })
        self.assertEqual(q["5h_remaining"], 100)
        self.assertEqual(q["7d_remaining"], 84)
        self.assertEqual(q["5h_reset"], "5h 0m")

    def test_weekly_primary_is_not_mislabeled_as_five_hours(self):
        q = self.parse({"primary_window": {
            "used_percent": 16, "limit_window_seconds": 604800,
            "reset_after_seconds": 86400}})
        self.assertIsNone(q["5h_remaining"])
        self.assertEqual(q["7d_remaining"], 84)
        self.assertEqual(q["7d_reset"], "1d 0h")

    def test_absent_or_invalid_usage_is_not_zero(self):
        for value in (None, {}, {"primary_window": {}},
                      {"primary_window": {"used_percent": "16"}},
                      {"primary_window": {"used_percent": -1}},
                      {"primary_window": {"used_percent": float("nan")}},
                      {"primary_window": {"used_percent": True}},
                      {"primary_window": {"used_percent": 20,
                                          "limit_window_seconds": 3600}}):
            with self.subTest(value=value):
                self.assertIn("error", self.parse(value))

    def test_exhausted_window_and_missing_secondary(self):
        q = self.parse({"primary_window": {"used_percent": 100, "reset_at": 999}})
        self.assertEqual(q["5h_remaining"], 0)
        self.assertIsNone(q["7d_remaining"])
        self.assertEqual(q["5h_reset"], "Đang chờ cập nhật")

    def test_active_account_uses_refreshed_token_on_first_request(self):
        claims = {"email": "test@example.com"}
        payload = base64.urlsafe_b64encode(json.dumps(claims).encode()).decode().rstrip("=")
        def auth(token):
            return {"tokens": {"id_token": f"x.{payload}.x",
                               "access_token": token, "account_id": "test-account"}}

        with tempfile.TemporaryDirectory() as directory:
            auth_file = Path(directory) / "auth.json"
            vault = Path(directory) / "vault"
            vault.mkdir()
            auth_file.write_text(json.dumps(auth("fresh-token")), encoding="utf-8")
            saved = vault / "test.json"
            saved.write_text(json.dumps(auth("stale-token")), encoding="utf-8")
            with patch.object(self.manager, "AUTH_FILE", auth_file), \
                 patch.object(self.manager, "VAULT_DIR", vault), \
                 patch.object(self.manager, "fetch_codex_quota", return_value={}) as fetch:
                response = self.manager.app.test_client().get("/api/accounts")
            self.assertEqual(response.status_code, 200)
            self.assertEqual(response.headers["Cache-Control"], "no-store")
            self.assertTrue(response.json["accounts"][0]["is_active"])
            self.assertTrue(fetch.called)
            for call in fetch.call_args_list:
                self.assertEqual(call.args, ("fresh-token", "test-account"))
            self.assertEqual(json.loads(saved.read_text())["tokens"]["access_token"], "stale-token")
            self.assertEqual([item.name for item in vault.iterdir()], ["test.json"])

    def test_invalid_quota_shape_and_reset_timestamps(self):
        self.assertIn("error", self.manager.parse_codex_quota([]))
        self.assertIn("error", self.parse({"primary_window": {
            "limit_window_seconds": {}, "used_percent": 20}}))
        self.assertEqual(self.parse({"primary_window": {
            "used_percent": 5, "reset_after_seconds": 15}})["5h_reset_at"], 1015)
        self.assertIsNone(self.parse({"primary_window": {
            "used_percent": 5, "reset_at": 10 ** 500}})["5h_reset_at"])

    def test_mutations_require_local_host_token_and_json(self):
        client = self.manager.app.test_client()
        token = {"X-Agent-Manager-Token": self.manager.SESSION_TOKEN}
        for route in ("import-current", "switch", "login-new", "delete"):
            path = "/api/" + route
            self.assertEqual(client.post(path, json={}).status_code, 403)
            self.assertEqual(client.post(path, json={}, headers=token,
                                         base_url="http://example.test").status_code, 403)
            self.assertEqual(client.post(path, data="x", headers=token).status_code, 400)

    def test_account_lifecycle_preserves_live_credentials_and_never_restarts(self):
        def raw(account):
            return json.dumps({"tokens": {"account_id": account, "access_token": account + "-token"}}).encode()

        manager = self.manager
        headers = {"X-Agent-Manager-Token": manager.SESSION_TOKEN}
        with tempfile.TemporaryDirectory() as directory:
            auth = Path(directory) / "auth.json"
            vault = Path(directory) / "vault"
            auth.write_bytes(raw("current"))
            with patch.object(manager, "AUTH_FILE", auth), patch.object(manager, "VAULT_DIR", vault), \
                 patch.object(manager, "fetch_codex_quota", return_value={}), \
                 patch.object(manager.subprocess, "run") as process:
                client = manager.app.test_client()
                def post(route, **params):
                    return client.post("/api/" + route, json=params, headers=headers)

                response = client.get("/api/accounts")
                self.assertIsNone(response.json["accounts"][0]["filename"])
                self.assertFalse(response.json["accounts"][0]["saved"])
                self.assertFalse(vault.exists())
                self.assertTrue(post("import-current").json["ok"])
                current_saved = client.get("/api/accounts").json["accounts"][0]["filename"]
                self.assertFalse(post("switch", filename=current_saved).json["restart_required"])
                self.assertEqual(post("switch", filename=["bad"]).status_code, 400)
                self.assertEqual(post("delete", filename="not a record").status_code, 400)
                self.assertEqual(post("switch", filename="missing.json").status_code, 404)
                (vault / "personal.json").write_bytes(raw("personal"))
                auth.write_bytes(raw("current").replace(b"current-token", b"latest-token"))
                response = post("switch", filename="personal.json", restart_app=True)
                self.assertTrue(response.json["restart_required"])
                self.assertEqual(auth.read_bytes(), raw("personal"))
                self.assertIn(b"latest-token", (vault / current_saved).read_bytes())
                self.assertTrue(post("delete", filename="personal.json").json["ok"])
                self.assertEqual(auth.read_bytes(), raw("personal"))
                process.assert_not_called()
                self.assertNotIn("personal-token", client.get("/api/accounts").get_data(as_text=True))

    def test_failed_atomic_replace_does_not_clobber_destination(self):
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / "auth.json"
            target.write_bytes(b"original")
            with patch.object(self.manager.os, "replace", side_effect=PermissionError):
                with self.assertRaises(PermissionError):
                    self.manager.atomic_write(target, b"replacement")
            self.assertEqual(target.read_bytes(), b"original")
            self.assertEqual(list(target.parent.iterdir()), [target])

    def test_fetch_maps_api_usage_and_handles_expired_token(self):
        with patch.object(self.manager.requests, "get") as get:
            get.return_value.status_code = 200
            get.return_value.json.return_value = {"rate_limit": {
                "primary_window": {"used_percent": 25}}}
            self.assertEqual(self.manager.fetch_codex_quota("token", "account")["5h_remaining"], 75)
            self.assertEqual(get.call_args.kwargs["headers"]["ChatGPT-Account-Id"], "account")
            get.return_value.status_code = 401
            self.assertIn("error", self.manager.fetch_codex_quota("token", "account"))


if __name__ == "__main__":
    unittest.main()
