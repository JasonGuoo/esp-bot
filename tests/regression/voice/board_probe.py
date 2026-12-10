#!/usr/bin/env python3
"""Explicit live acoustic probe, using Mac speakers and the installed Bot Server.

Run with exactly one connected test board and no other test/client talking.
This measures receipt/response, not ASR correctness or subjective sound quality.
No retry is hidden: a missed wake fails that case. The output stays local.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import time
from stimulus import synthesize


class Events:
    def __init__(self, path):
        self.source = path.open()
        self.source.seek(0, 2)
        self.rows = []

    def collect(self):
        while True:
            pos = self.source.tell()
            line = self.source.readline()
            if not line.endswith("\n"):
                self.source.seek(pos)
                break
            row = json.loads(line)
            if row.get("kind") in {"device.activity", "device.turn.started", "device.turn.failed",
                                   "device.turn.completed", "device.session_closed", "device.audio", "turn.understood"}:
                self.rows.append({key: row[key] for key in ("kind", "phase", "status", "code", "reason", "at_ms") if key in row})
        return len(self.rows)

    def wait(self, kind, state, index, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.collect()
            for i in range(index, len(self.rows)):
                row = self.rows[i]
                if row["kind"] == kind and (state is None or row.get("phase", row.get("status")) == state):
                    return i
            time.sleep(.05)
        return None


def failures(rows):
    """A recovered false turn is still a failure, including between questions."""
    return [row for row in rows if row["kind"] == "device.turn.failed" or
            (row["kind"] == "device.audio" and row.get("status") in
             {"failed", "cancelled", "unconfirmed"})]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run-live", action="store_true", help="speak through this Mac to the real board")
    parser.add_argument("--wake-each-turn", action="store_true", help="diagnostic only; default wakes once then speaks directly")
    parser.add_argument("--manual-first", action="store_true", help="isolate follow-up: wait for one intentional touch/USB wake, without testing keyword recognition")
    parser.add_argument("--scenes", type=Path, default=Path(__file__).with_name("board_questions.json"))
    parser.add_argument("--server-log", type=Path, default=Path.home()/"Xiaodai_Server/runtime/logs/server.jsonl")
    parser.add_argument("--output", type=Path, required=True, help="new private directory outside the repository")
    args = parser.parse_args()
    scenes = json.loads(args.scenes.read_text())
    if not args.run_live:
        print(json.dumps(scenes, ensure_ascii=False, indent=2))
        return 0
    if args.output.resolve().is_relative_to(Path(__file__).resolve().parents[3]):
        parser.error("Live reports must stay outside the repository")
    os.umask(0o077)
    args.output.mkdir(parents=True, exist_ok=False)
    (args.output/"scenes.json").write_text(json.dumps(scenes, ensure_ascii=False, indent=2))
    events = Events(args.server_log)
    results = []
    assessed = 0

    def play(text, voice, rate, name):
        path = args.output/(name+".aiff")
        checked = synthesize(text, voice, rate, path)
        (args.output/(name+'-input.json')).write_text(json.dumps(checked,ensure_ascii=False,indent=2))
        subprocess.run(["/usr/bin/afplay", "-v", "1.1", str(path)], check=True, timeout=30)

    try:
        for i, scene in enumerate(scenes):
            begin = events.collect()
            fresh_wake = i == 0 or args.wake_each_turn
            if fresh_wake:
                if i == 0 and args.manual_first:
                    print("Waiting for initial intentional touch/USB wake", flush=True)
                else:
                    voice = scene.get("wake_voice", scene["voice"])
                    play("小呆小呆", voice, scene.get("wake_rate", scene["rate"]), f"{i}-wake")
                heard = events.wait("device.activity", "listening", begin, 30 if args.manual_first and i == 0 else 8)
            else:
                heard = ready  # Transport reported listening; hardware readiness is separate.
            result = {"id": scene["id"], "fresh_wake": fresh_wake, "listening": heard is not None,
                      "initial_activation": "manual" if args.manual_first else "keyword",
                      "question": scene["question"], "passed": False}
            if heard is not None:
                time.sleep(scene["gap"])
                begin = events.collect()
                play(scene["question"], scene["voice"], scene["rate"], f"{i}-question")
                understood = events.wait("turn.understood", None, begin, 25)
                done = events.wait("device.turn.completed", None, begin, 45)
                expected_phase = "idle" if scene.get("ends_session") or args.wake_each_turn else "listening"
                ready_from = done if done is not None else begin
                if scene.get("ends_session"):
                    # The gateway emits transient idle after every completed turn.
                    # Only an actual closing event proves the farewell ended it.
                    closed = events.wait("device.session_closed", None, ready_from, 20)
                    result["session_closed"] = closed is not None
                    ready_from = closed if closed is not None else events.collect()
                ready = events.wait("device.activity", expected_phase, ready_from, 20)
                played = any(row["kind"] == "device.audio" and row.get("status") == "finished" for row in events.rows[begin:])
                result.update(understood=understood is not None, completed=done is not None,
                              ready=ready is not None, expected_phase=expected_phase, audio=played)
                if ready is not None:
                    finishes = [row["at_ms"] for row in events.rows[begin:ready+1]
                                if row["kind"] == "device.audio" and row.get("status") == "finished"]
                    if finishes:
                        result["audio_finished_to_ready_ms"] = events.rows[ready]["at_ms"] - max(finishes)
                result["passed"] = all(result[key] for key in ("listening", "understood", "completed", "ready", "audio")) and result.get("session_closed", True)
            events.collect()
            result["failures"] = failures(events.rows[assessed:])
            assessed = len(events.rows)
            result["passed"] = result["passed"] and not result["failures"]
            results.append(result)
            print(json.dumps(result, ensure_ascii=False), flush=True)
            if not result["passed"]:
                break  # Do not start another case on an unresolved conversation.
            time.sleep(scene["after_reply"])
    finally:
        events.collect()
        events.source.close()
        (args.output/"events.json").write_text(json.dumps(events.rows, ensure_ascii=False, indent=2))
        (args.output/"assessment.json").write_text(json.dumps({
            "passed": len(results) == len(scenes) and all(row["passed"] for row in results)
                      and not failures(events.rows),
            "completed_cases": len(results), "planned_cases": len(scenes),
            "failures": failures(events.rows),
            "scope": "receipt liveness only; ASR, meaning and human acoustics require review"
        }, ensure_ascii=False, indent=2))
        (args.output/"results.json").write_text(json.dumps(results, ensure_ascii=False, indent=2))
    return 0 if len(results) == len(scenes) and all(row["passed"] for row in results) and not failures(events.rows) else 1


if __name__ == "__main__":
    raise SystemExit(main())
