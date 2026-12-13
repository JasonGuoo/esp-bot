import json
from pathlib import Path
import tempfile
import unittest
from board_probe import Events, failures


class BoardProbeTests(unittest.TestCase):
    def test_old_truncated_turn_cannot_pass_from_database(self):
        from board_probe import transcript, voice_errors
        import sqlite3
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"test.sqlite3"
            with sqlite3.connect(path) as db:
                db.execute("CREATE TABLE household_turns(input_text,input_kind,occurred_at_ms,forgotten,private_profile_id)")
                db.executemany("INSERT INTO household_turns VALUES(?,'audio',?,0,NULL)",
                               [("上一问", 1), ("现在他改当厨师了。给他。", 3037)])
            self.assertEqual(transcript(path,0,4000), "")
            errors=voice_errors("现在它改当厨师了，给它想一道拿手菜吧。",capture_ready=True,
                                text=transcript(path,2,4000),player_ms=4368,commit_ms=3037,
                                first_ms=6795,finished=True)
            self.assertEqual(errors, ["transcript_mismatch","early_or_missing_commit","missing_or_slow_content"])

    def test_complete_bytes_can_still_stall_on_the_board(self):
        from board_probe import playback_excess_ms
        start=dict(kind="device.audio",status="started",stream_id=12,device_monotonic_ms=100)
        end=dict(start,status="finished",device_monotonic_ms=2670,bytes_reported=53952)
        self.assertEqual(playback_excess_ms([start,end]),884)
        self.assertEqual(playback_excess_ms([start,dict(end,device_monotonic_ms=1786)]),0)
        self.assertIsNone(playback_excess_ms([start,dict(end,stream_id=11)]))
        self.assertIsNone(playback_excess_ms([start,dict(end,device_monotonic_ms=400)]))
        self.assertIsNone(playback_excess_ms([start]))

    def test_slow_second_segment_and_ack_gap(self):
        from board_probe import content_gap_ms, voice_errors
        def receipt(status,t,body=False):
            row=dict(kind="device.audio",status=status,at_ms=t,device_monotonic_ms=t)
            if body:
                row["device_vad_end_to_write_ms"]=1800
            return row
        rows=[receipt("started",100),receipt("finished",500),receipt("started",2200,True),
              receipt("finished",4160),receipt("started",7060),receipt("finished",9000)]
        self.assertEqual(content_gap_ms(rows[:4]),0)
        self.assertEqual(content_gap_ms(rows),2900)
        # Mac received these reports 84 ms apart, but the S31 actually
        # stopped for 1416 ms while the earlier receipt was in flight.
        rows[3].update(at_ms=22351,device_monotonic_ms=623372)
        rows[4].update(at_ms=22435,device_monotonic_ms=624788)
        self.assertEqual(content_gap_ms(rows),1416)
        self.assertEqual(voice_errors("小熊",capture_ready=True,text="小熊",player_ms=600,
            commit_ms=1650,first_ms=1800,finished=True,gap_ms=content_gap_ms(rows)),["content_gap"])

    def test_voice_contract(self):
        from board_probe import voice_errors
        sentence = "现在它改当厨师了，给它想一道拿手菜吧。"
        good = dict(capture_ready=True, text=sentence, player_ms=4368,
                    commit_ms=4900, first_ms=1300, finished=True)
        self.assertEqual(voice_errors(sentence, **good), [])
        close=dict(**good, silent_close=True)
        close.update(first_ms=None,finished=False)
        self.assertEqual(voice_errors(sentence,**close),[])
        self.assertIn("unexpected_goodbye_audio",voice_errors(sentence,**dict(good,silent_close=True)))
        self.assertEqual(voice_errors(sentence,**dict(good,commit_ms=21852)),["late_commit"])
        for changes in [dict(text="现在他改当厨师了。给他。"), dict(commit_ms=3037),
                        dict(first_ms=None), dict(first_ms=7112), dict(capture_ready=False),
                        dict(text="给它想一道拿手菜吧"), dict(finished=False)]:
            self.assertTrue(voice_errors(sentence, **{**good, **changes}), changes)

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
