import json
from pathlib import Path
import tempfile
import unittest
from board_probe import Events, failures


class BoardProbeTests(unittest.TestCase):
    def test_old_events_and_partial_lines_cannot_pass_new_case(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"server.jsonl"
            row = {"kind": "device.activity", "phase": "listening", "at_ms": 1}
            path.write_text(json.dumps(row)+"\n")
            events = Events(path)
            try:
                self.assertEqual(events.collect(), 0)
                encoded = json.dumps(row)
                with path.open("a") as out:
                    out.write(encoded[:12])
                self.assertEqual(events.collect(), 0)
                with path.open("a") as out:
                    out.write(encoded[12:]+"\n")
                self.assertEqual(events.collect(), 1)
                self.assertEqual(events.wait("device.activity", "listening", 0, .01), 0)
                self.assertIsNone(events.wait("device.activity", "listening", 1, .01))
                self.assertIsNone(events.wait("device.activity", "idle", 0, .01))
            finally:
                events.source.close()

    def test_only_receipt_metadata_is_retained(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"server.jsonl"
            path.touch()
            events = Events(path)
            try:
                with path.open("a") as out:
                    out.write(json.dumps({"kind": "unrelated", "detail": "private"})+"\n")
                    out.write(json.dumps({"kind": "device.audio", "status": "finished", "at_ms": 2,
                                          "detail": "private"})+"\n")
                self.assertEqual(events.collect(), 1)
                self.assertEqual(events.rows, [{"kind": "device.audio", "status": "finished", "at_ms": 2}])
                self.assertIsNone(events.wait("device.turn.completed", None, 0, .01))
            finally:
                events.source.close()

    def test_recovery_does_not_hide_empty_turn_or_failed_playback(self):
        empty = {"kind": "device.turn.failed", "code": "no_speech"}
        failed = {"kind": "device.audio", "status": "failed"}
        rows = [empty, {"kind": "device.activity", "phase": "listening"},
                failed, {"kind": "device.audio", "status": "finished"},
                {"kind": "device.turn.completed"}]
        self.assertEqual(failures(rows), [empty, failed])
        self.assertFalse(failures(rows[-2:]))

    def test_transient_idle_is_not_farewell_completion(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"server.jsonl"
            path.touch()
            events = Events(path)
            try:
                with path.open("a") as out:
                    out.write(json.dumps({"kind": "device.activity", "phase": "idle"})+"\n")
                self.assertIsNone(events.wait("device.session_closed", None, 0, .01))
                with path.open("a") as out:
                    out.write(json.dumps({"kind": "device.session_closed", "reason": "goodbye"})+"\n")
                self.assertEqual(events.wait("device.session_closed", None, 0, .01), 1)
            finally:
                events.source.close()
