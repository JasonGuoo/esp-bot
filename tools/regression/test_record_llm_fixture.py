"""The recorder refuses by default/CI/offline runs and records from a loopback SSE server.
Run: python3 -m unittest discover -s tools/regression -p 'test_*.py' -v"""
import http.server
import json
import os
import sys
import tempfile
import threading
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import record_llm_fixture as rec  # noqa: E402


class Sse(http.server.BaseHTTPRequestHandler):
    seen = []

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        Sse.seen.append((self.headers.get("Authorization"), body))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for part in ("你好", "呀。"):
            self.wfile.write(f"data: {json.dumps({'choices': [{'delta': {'content': part}}]})}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")

    def log_message(self, *args):
        pass


class Recorder(unittest.TestCase):
    def test_refuses_without_opt_in_in_ci_and_offline(self):
        self.assertIn("XIAODAI_ALLOW_RECORDING", rec.refusal({}))
        self.assertIn("CI", rec.refusal({"XIAODAI_ALLOW_RECORDING": "1", "CI": "true"}))
        self.assertIn("offline", rec.refusal({"XIAODAI_ALLOW_RECORDING": "1", "XIAODAI_OFFLINE_REGRESSION": "1"}))
        self.assertIsNone(rec.refusal({"XIAODAI_ALLOW_RECORDING": "1"}))
        self.assertEqual(rec.main(["--base-url", "http://127.0.0.1:9", "--model", "m", "--prompt", "x",
                                   "--id", "x", "--out", "/nonexistent/x.json"], env={}), 3)

    def test_records_a_loopback_stream_without_writing_the_key(self):
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Sse)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            with tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp, "f.json")
                env = {"XIAODAI_ALLOW_RECORDING": "1", "FAKE_KEY": "sk-test-not-a-secret"}
                code = rec.main(["--base-url", f"http://127.0.0.1:{server.server_address[1]}", "--model", "m",
                                 "--api-key-env", "FAKE_KEY", "--prompt", "你好", "--id", "rec", "--out", str(out)], env=env)
                self.assertEqual(code, 0)
                text = out.read_text()
                self.assertNotIn("sk-test", text)
                fixture = json.loads(text)
                self.assertEqual(fixture["rules"][0]["response"]["chunks"], ["你好", "呀。"])
                self.assertEqual(fixture["provider"], "openai-chat")
                self.assertEqual(Sse.seen[-1][0], "Bearer sk-test-not-a-secret")
        finally:
            server.shutdown()


if __name__ == "__main__":
    unittest.main()
