import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
TOOL = ROOT / "tools" / "test-fast"
HOOKS = ROOT / "tools" / "githooks"

FAKE = """import json, os, sys
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps(sys.argv[1:]) + "\\n")
sys.exit(int(os.environ.get("FAKE_CODE", "0")))
"""


class TestFastTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = Path(self._tmp.name)
        self.run_py = self.dir / "run.py"
        self.run_py.write_text(FAKE)
        self.log = self.dir / "log.jsonl"

    def invoke(self, *args, code=0, pre=0):
        env = dict(os.environ, FAKE_LOG=str(self.log), FAKE_CODE=str(code))
        pre_script = self.dir / "pre.py"
        pre_script.write_text(FAKE.replace('os.environ.get("FAKE_CODE", "0")', str(pre)).replace("FAKE_LOG", "FAKE_PRE_LOG"))
        env["FAKE_PRE_LOG"] = str(self.dir / "pre.jsonl")
        return subprocess.run(
            [sys.executable, str(TOOL), "--run-py", str(self.run_py), "--preflight", str(pre_script), *args],
            env=env, capture_output=True, text=True, timeout=30,
        )

    def calls(self):
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def test_exit_codes_pass_through_with_status_line(self):
        for code, status in ((0, "passed"), (1, "failed"), (2, "incomplete")):
            with self.subTest(code=code):
                result = self.invoke(code=code)
                self.assertEqual(result.returncode, code)
                self.assertRegex(result.stdout, rf"test-fast: default {status} in \d+s")

    def test_default_subset_and_subset_ok(self):
        self.invoke()
        argv = self.calls()[0]
        self.assertEqual(argv[argv.index("--only") + 1], "suite,firmware,config-lock")
        self.assertIn("--subset-ok", argv)
        self.assertFalse((self.dir / "pre.jsonl").exists())

    def test_push_subset_adds_server_and_core(self):
        self.invoke("--push")
        argv = self.calls()[0]
        self.assertEqual(argv[argv.index("--only") + 1], "suite,firmware,config-lock,server")
        self.assertIn("--subset-ok", argv)
        self.invoke("--push", "--with-core")
        argv = self.calls()[1]
        self.assertEqual(argv[argv.index("--only") + 1], "suite,firmware,config-lock,server,core")

    def test_preflight_advisory_does_not_change_exit(self):
        result = self.invoke("--push", pre=1)
        self.assertEqual(result.returncode, 0)
        self.assertIn("advisory, not blocking", result.stdout)
        self.assertRegex(result.stdout, r"test-fast: push passed in \d+s")

    def test_strict_preflight_blocks(self):
        result = self.invoke("--push", "--strict-preflight", pre=1)
        self.assertEqual(result.returncode, 1)
        self.assertRegex(result.stdout, r"test-fast: push failed in \d+s")

    def test_strict_preflight_keeps_step_failure_code(self):
        result = self.invoke("--push", "--strict-preflight", code=2, pre=1)
        self.assertEqual(result.returncode, 2)

    def test_push_only_options_rejected_without_push(self):
        for flag in ("--with-core", "--strict-preflight"):
            with self.subTest(flag=flag):
                result = self.invoke(flag)
                self.assertEqual(result.returncode, 2)
                self.assertIn("need --push", result.stderr)
                self.assertFalse(self.log.exists())

    def test_skip_hooks_env_exits_zero_without_running(self):
        for hook in ("pre-commit", "pre-push"):
            with self.subTest(hook=hook):
                env = dict(os.environ, ESPBOT_SKIP_HOOKS="1")
                result = subprocess.run(["sh", str(HOOKS / hook)], env=env, capture_output=True, text=True, timeout=10)
                self.assertEqual(result.returncode, 0)
                self.assertIn("skipped", result.stderr)
                self.assertNotIn("test-fast", result.stdout)

    def test_commit_msg_warns_without_skip_ci_but_passes(self):
        env = {k: v for k, v in os.environ.items() if k != "ESPBOT_SKIP_HOOKS"}
        message = self.dir / "msg"
        message.write_text("fix: something\n")
        result = subprocess.run(["sh", str(HOOKS / "commit-msg"), str(message)], env=env, capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertIn("[skip ci]", result.stderr)
        message.write_text("fix: something\n\n[skip ci]\n")
        result = subprocess.run(["sh", str(HOOKS / "commit-msg"), str(message)], env=env, capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stderr, "")


if __name__ == "__main__":
    unittest.main()
