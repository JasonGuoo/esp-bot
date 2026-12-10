"""Contract tests for the fake local-model processes (no models, no network).
Run: python3 -m unittest discover -s tests/fakes/local-models -p 'test_*.py' -v"""
import base64
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent


def run(script, lines, *args, env=None):
    proc = subprocess.run([sys.executable, "-B", str(HERE / script), *args], input="\n".join(lines) + "\n",
                          capture_output=True, text=True, timeout=30, env=env)
    return proc


class WorkerContract(unittest.TestCase):
    def ask(self, op, payload):
        proc = run("worker.py", [json.dumps({"id": "1", "op": op, "payload": payload})])
        self.assertEqual(proc.returncode, 0, proc.stderr)
        return json.loads(proc.stdout.splitlines()[0])

    def test_health_reports_fake(self):
        self.assertTrue(self.ask("health", {})["result"]["fake"])

    def test_transcribe_by_audio_tag(self):
        wav = base64.b64encode(b"RIFF....WAVEtag:greeting").decode()
        self.assertEqual(self.ask("transcribe", {"wav_base64": wav})["result"]["text"], "小呆你好")

    def test_silence_is_no_speech(self):
        wav = base64.b64encode(b"RIFFtag:silence").decode()
        reply = self.ask("transcribe", {"wav_base64": wav})
        self.assertFalse(reply["ok"])
        self.assertEqual(reply["error"]["code"], "no_speech")

    def test_tts_is_deterministic_silence(self):
        a = self.ask("tts", {"text": "你好", "voice": "x"})["result"]
        b = self.ask("tts", {"text": "你好", "voice": "x"})["result"]
        self.assertEqual(a["wav_base64"], b["wav_base64"])
        self.assertEqual(a["duration_ms"], 120)

    def test_unknown_operation_is_an_error(self):
        self.assertEqual(self.ask("diarize", {})["error"]["code"], "unsupported_operation")

    def test_fixture_override_from_model_dir(self):
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "fixture.json").write_text(json.dumps({
                "format": "xiaodai-llm-fixture/1", "id": "override", "provider": "local-models", "description": "t",
                "rules": [{"name": "x", "when": {"audio_tag": "greeting"}, "response": {"kind": "transcript", "text": "覆盖"}}],
                "default": {"kind": "error", "code": "no_speech"}}))
            wav = base64.b64encode(b"tag:greeting").decode()
            proc = run("worker.py", [json.dumps({"id": "1", "op": "transcribe", "payload": {"wav_base64": wav}})], "--model-dir", tmp)
            self.assertEqual(json.loads(proc.stdout)["result"]["text"], "覆盖")


class ExtractorContract(unittest.TestCase):
    def extract(self, payload):
        with tempfile.TemporaryDirectory() as tmp:
            proc = run("memory_extract.py", [json.dumps(payload, ensure_ascii=False)], tmp)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        return json.loads(proc.stdout)

    def test_household_items_bind_to_the_matching_source(self):
        out = self.extract({"sources": [{"conversation_turn_id": "t1", "source_revision": 1, "text": "我周末想去看恐龙"}]})
        self.assertEqual(out["items"][0]["content"], "孩子说想去看恐龙展")
        self.assertEqual(out["items"][0]["sources"][0]["conversation_turn_id"], "t1")
        self.assertEqual(out["items"][0]["sources"][0]["quote"], "恐龙")

    def test_nothing_to_remember_is_empty(self):
        out = self.extract({"sources": [{"conversation_turn_id": "t2", "source_revision": 1, "text": "今天天气不错"}]})
        self.assertEqual(out.get("items", []), [])


if __name__ == "__main__":
    unittest.main()
