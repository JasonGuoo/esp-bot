import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

TOOL = Path(__file__).resolve().parents[2] / "tools" / "preflight"
SECRET = "sk-SECRET-should-never-print-123456"


class PreflightTests(unittest.TestCase):
    def tree(self, folder, approved=True):
        root = Path(folder)
        routes = [{"id": "r1", "enabled": True, "base_url": "https://x.invalid/v1", "api_key_env": "FAKE_ROUTE_KEY"}]
        (root / "brain.json").write_text(json.dumps({"harness": {"routes": routes}}))
        state = "approved" if approved else "pending"
        (root / "devices.json").write_text(json.dumps({"version": 1, "devices": {"bot1": {"state": state, "name": "n"}}}))
        return root

    def run_tool(self, root, env_extra, *extra):
        env = {k: v for k, v in os.environ.items() if not k.endswith("_KEY") and k != "FAKE_ROUTE_KEY"}
        env.update(env_extra)
        return subprocess.run([sys.executable, str(TOOL), "--root", str(root), *extra], env=env, capture_output=True, text=True, timeout=20)

    def test_missing_key_skips_route_and_fails(self):
        with tempfile.TemporaryDirectory() as folder:
            result = self.run_tool(self.tree(folder), {})
        self.assertEqual(result.returncode, 1)
        self.assertIn("PREFLIGHT routes fail all_routes_unavailable", result.stdout)
        self.assertIn("FAKE_ROUTE_KEY", result.stdout)

    def test_present_key_is_ok_and_never_printed(self):
        with tempfile.TemporaryDirectory() as folder:
            result = self.run_tool(self.tree(folder), {"FAKE_ROUTE_KEY": SECRET})
            self.assertEqual(sorted(os.listdir(folder)), ["brain.json", "devices.json"])
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertIn("PREFLIGHT routes ok", result.stdout)
        self.assertNotIn(SECRET, result.stdout + result.stderr)

    def test_empty_key_counts_as_missing_and_secret_stays_hidden_on_failure(self):
        with tempfile.TemporaryDirectory() as folder:
            result = self.run_tool(self.tree(folder), {"FAKE_ROUTE_KEY": "", "OTHER_KEY": SECRET})
        self.assertEqual(result.returncode, 1)
        self.assertNotIn(SECRET, result.stdout + result.stderr)

    def test_unpaired_board_fails_and_unreadable_config_is_unknown(self):
        with tempfile.TemporaryDirectory() as folder:
            root = self.tree(folder, approved=False)
            result = self.run_tool(root, {"FAKE_ROUTE_KEY": SECRET})
            self.assertEqual(result.returncode, 1)
            self.assertIn("PREFLIGHT board fail", result.stdout)
            (root / "devices.json").write_text(json.dumps({"devices": {"b": {"state": "approved"}}}))
            (root / "brain.json").write_text("{ broken")
            result = self.run_tool(root, {"FAKE_ROUTE_KEY": SECRET})
        self.assertEqual(result.returncode, 2)
        self.assertIn("PREFLIGHT routes unknown", result.stdout)


if __name__ == "__main__":
    unittest.main()
