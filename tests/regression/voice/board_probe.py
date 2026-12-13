#!/usr/bin/env python3
"""Explicit live acoustic probe, using Mac speakers and the installed Bot Server.

Run with exactly one connected test board and no other test/client talking.
Requires actual capture readiness, transcript fidelity, and a timed content receipt.
No retry is hidden: a missed wake fails that case. The output stays local.
"""
import argparse
import json
import os
import sqlite3
from difflib import SequenceMatcher
from pathlib import Path
import subprocess
import time
from stimulus import synthesize


def playback_excess_ms(window):
    """Device-clock overrun relative to delivered mono PCM16 at 16 kHz."""
    start, largest = None, 0
    for r in window:
        if r["kind"] != "device.audio" or r.get("status") not in ("started","finished"):
            continue
        stamp = r.get("device_monotonic_ms")
        if not r.get("stream_id") or not isinstance(stamp,int):
            return None
        if r["status"] == "started":
            if start is not None:
                return None
            start = r
        else:
            size = r.get("bytes_reported",0)
            if (start is None or start["stream_id"] != r["stream_id"] or size <= 0 or size % 2
                    or stamp < start["device_monotonic_ms"]):
                return None
            elapsed = stamp - start["device_monotonic_ms"]
            if elapsed + 100 < size // 32:
                return None
            largest = max(largest, elapsed - size // 32)
            start = None
    return largest if start is None else None


def content_gap_ms(window):
    """Largest finish to next start after the first timed body, excluding ACK."""
    active, finish, gap = False, None, 0
    for r in window:
        if r["kind"] != "device.audio":
            continue
        if r.get("status") == "started":
            if active and finish is not None:
                start = r.get("device_monotonic_ms")
                if start is not None:
                    gap = max(gap, start - finish)
            active |= "device_vad_end_to_write_ms" in r
            finish = None
        elif active and r.get("status") == "finished":
            finish = r.get("device_monotonic_ms")
    return gap


def voice_errors(expected, *, capture_ready, text, player_ms, commit_ms, first_ms, finished, silent_close=False, gap_ms=0):
    """Fail closed on missing evidence. Ignore punctuation and common spoken homophones."""
    def clean(value):
        return "".join(c for c in value.casefold() if c.isalnum()).translate(str.maketrans("她它", "他他"))
    a, b = clean(expected), clean(text)
    errors = []
    if not capture_ready:
        errors.append("capture_not_ready")
    if not b or a[:2] != b[:2] or a[-2:] != b[-2:] or SequenceMatcher(None, a, b).ratio() < .90:
        errors.append("transcript_mismatch")
    if commit_ms is None or commit_ms < player_ms:
        errors.append("early_or_missing_commit")
    elif commit_ms - player_ms > 2000:
        errors.append("late_commit")
    if silent_close:
        if finished or first_ms is not None:
            errors.append("unexpected_goodbye_audio")
        return errors
    if first_ms is None or not 0 <= first_ms <= 2500:
        errors.append("missing_or_slow_content")
    if gap_ms > 1000:
        errors.append("content_gap")
    if not finished:
        errors.append("incomplete_playback")
    return errors


def transcript(path, start, end):
    # Single-board tests only. Read the exact test window without exporting text.
    with sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True) as db:
        rows = db.execute("SELECT input_text FROM household_turns WHERE input_kind='audio' "
                          "AND occurred_at_ms BETWEEN ? AND ? AND forgotten=0 AND private_profile_id IS NULL",
                          (start, end)).fetchall()
    return rows[0][0] if len(rows) == 1 else ""


class Events:
    def __init__(self, path):
        self.path = path
        self.source = path.open()
        self.source.seek(0, 2)
        self.rows = []

    def collect(self):
        while True:
            pos = self.source.tell()
            line = self.source.readline()
            if not line and os.fstat(self.source.fileno()).st_ino != self.path.stat().st_ino:
                self.source.close()
                self.source = self.path.open()
                continue
            if not line.endswith("\n"):
                self.source.seek(pos)
                break
            row = json.loads(line)
            if row.get("kind") in {"device.control_requested", "device.endpoint_hint", "luna.start_rpc", "harness_first_text", "brain.sentence", "tts.prefix",
                                   "device.display", "turn.voice_rejected", "device.capture_ready", "device.activity", "device.turn.started", "device.turn.failed",
                                   "device.turn.completed", "device.session_closed", "device.audio", "turn.understood"}:
                self.rows.append({key: row[key] for key in ("kind", "phase", "status", "code", "reason", "at_ms", "stream_id", "elapsed_ms", "device_monotonic_ms", "bytes_reported", "device_vad_end_to_write_ms") if key in row})
        return len(self.rows)

    def wait(self, kind, state, index, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.collect()
            for i in range(index, len(self.rows)):
                row = self.rows[i]
                if row["kind"] in (kind if isinstance(kind,tuple) else (kind,)) and (state is None or row.get("phase", row.get("status")) == state):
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
    parser.add_argument("--continue-on-latency",action="store_true",
                        help="keep the failed verdict but allow the next question if only the latency budget failed")
    parser.add_argument("--manual-first", action="store_true", help="isolate follow-up: wait for one intentional touch/USB wake, without testing keyword recognition")
    parser.add_argument("--scenes", type=Path, default=Path(__file__).with_name("board_questions.json"))
    parser.add_argument("--memory", type=Path, default=Path.home()/"Xiaodai_Server/runtime/memory/memory.sqlite3")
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
        start = round(time.time()*1000)
        subprocess.run(["/usr/bin/afplay", "-v", "1.1", str(path)], check=True, timeout=30)
        return start, checked["duration_ms"]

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
                heard = events.wait("device.capture_ready", None, begin, 30 if args.manual_first and i == 0 else 8)
            else:
                heard = ready
            result = {"load_1m": round(os.getloadavg()[0],2), "cpu_count": os.cpu_count(), "id": scene["id"], "fresh_wake": fresh_wake, "listening": heard is not None,
                      "initial_activation": "manual" if args.manual_first else "keyword",
                      "question": scene["question"], "passed": False}
            if heard is not None:
                time.sleep(scene["gap"])
                begin = events.collect()
                if any(r["kind"] in {"device.turn.started","device.turn.failed","device.session_closed","device.capture_ready"}
                       for r in events.rows[heard+1:]):
                    result["errors"]=["preexisting_input_or_stale_capture"]
                    results.append(result)
                    break
                start, duration = play(scene["question"], scene["voice"], scene["rate"], f"{i}-question")
                understood = events.wait(("turn.understood","device.turn.failed","turn.voice_rejected","device.session_closed"), None, begin, 12)
                if understood is None or events.rows[understood]["kind"] != "turn.understood":
                    result.update(understood=False, errors=["no_understanding"], failures=failures(events.rows[begin:]))
                    results.append(result)
                    break
                terminal = ("device.turn.completed","device.control_requested","device.turn.failed")
                done = events.wait(terminal, None, begin, 45)
                silent_close = bool(scene.get("ends_session") and done is not None and
                                    events.rows[done]["kind"] == "device.control_requested" and
                                    events.rows[done].get("code") == "goodbye")
                if done is not None and events.rows[done]["kind"]=="device.turn.failed":
                    done = None
                expected_phase = "idle" if scene.get("ends_session") or args.wake_each_turn else "listening"
                ready_from = done if done is not None else begin
                if scene.get("ends_session"):
                    # The gateway emits transient idle after every completed turn.
                    # Only an actual closing event proves the farewell ended it.
                    closed = done if silent_close else events.wait("device.session_closed", None, ready_from, 20)
                    result["session_closed"] = closed is not None
                    ready_from = closed if closed is not None else events.collect()
                ready = (events.wait("device.capture_ready", None, ready_from, 20) if expected_phase == "listening"
                         else events.wait("device.activity", expected_phase, ready_from, 20))
                played = any(row["kind"] == "device.audio" and row.get("status") == "finished" for row in events.rows[begin:])
                result.update(understood=understood is not None, completed=done is not None,
                              ready=ready is not None, expected_phase=expected_phase, audio=played)
                if ready is not None:
                    finishes = [row["at_ms"] for row in events.rows[begin:ready+1]
                                if row["kind"] == "device.audio" and row.get("status") == "finished"]
                    if finishes:
                        result["audio_finished_to_ready_ms"] = events.rows[ready]["at_ms"] - max(finishes)
                window = events.rows[begin:ready+1 if ready is not None else None]
                commits = [r for r in window if r["kind"] == "device.turn.started"]
                commit = commits[0] if len(commits)==1 else {}
                first = next((r for r in window if r["kind"]=="device.audio" and
                              r.get("status")=="started" and "device_vad_end_to_write_ms" in r), None)
                audio_states = [r["status"] for r in window if r["kind"]=="device.audio"
                                and r.get("status") in ("started","finished")]
                finished = bool(first) and audio_states == ["started","finished"] * (len(audio_states)//2)
                end = window[-1]["at_ms"] if window else start
                first_ms = first["device_vad_end_to_write_ms"] if first else None
                commit_ms = commit.get("at_ms",start)-start
                result.update(content_gap_ms=content_gap_ms(window), first_content_ms=first_ms, commit_ms=commit_ms, input_ms=duration,
                              source_end_to_content_report_ms=first["at_ms"]-start-duration if first else None)
                result["timeline_ms"] = {}
                for row in window:
                    if row["kind"] in {"device.endpoint_hint", "harness_first_text", "brain.sentence", "tts.prefix",
                                       "turn.understood", "device.turn.started"}:
                        result["timeline_ms"].setdefault(row["kind"],row["at_ms"]-start)
                    if row["kind"] == "luna.start_rpc":
                        result["luna_rpc_duration_ms"]=row.get("elapsed_ms")
                result["errors"] = voice_errors(scene["question"], capture_ready=bool(commit.get("stream_id"))
                    and commit["stream_id"]==events.rows[heard].get("stream_id"),
                    text=transcript(args.memory,start,end), player_ms=duration, commit_ms=commit_ms,
                    first_ms=first_ms, finished=bool(audio_states) if silent_close else finished,
                    silent_close=silent_close, gap_ms=result["content_gap_ms"])
                excess = playback_excess_ms(window)
                result["max_playback_excess_ms"] = excess
                if excess is None or excess > 240:
                    result["errors"].append("missing_or_stalled_playback_clock")
                result["silent_close"] = silent_close
                result["passed"] = not result["errors"] and (silent_close or played) and all(result[key] for key in ("listening", "understood", "completed", "ready")) and result.get("session_closed", True)
            events.collect()
            result["failures"] = failures(events.rows[assessed:])
            assessed = len(events.rows)
            result["passed"] = result["passed"] and not result["failures"]
            results.append(result)
            print(json.dumps(result, ensure_ascii=False), flush=True)
            can_continue = (args.continue_on_latency and bool(result.get("errors")) and set(result["errors"]) <= {"missing_or_slow_content","late_commit","content_gap"}
                and result.get("first_content_ms") is not None and result.get("ready")
                and result.get("completed") and result.get("understood") and not result["failures"])
            if not result["passed"] and not can_continue:
                break  # Do not start another case on an unresolved conversation.
            time.sleep(scene.get("after_reply", 0))
    finally:
        events.collect()
        events.source.close()
        (args.output/"events.json").write_text(json.dumps(events.rows, ensure_ascii=False, indent=2))
        (args.output/"assessment.json").write_text(json.dumps({
            "passed": len(results) == len(scenes) and all(row["passed"] for row in results)
                      and not failures(events.rows),
            "completed_cases": len(results), "planned_cases": len(scenes),
            "failures": failures(events.rows),
            "scope": "capture, transcript, content latency and completion; review semantics and acoustics separately"
        }, ensure_ascii=False, indent=2))
        (args.output/"results.json").write_text(json.dumps(results, ensure_ascii=False, indent=2))
    return 0 if len(results) == len(scenes) and all(row["passed"] for row in results) and not failures(events.rows) else 1


if __name__ == "__main__":
    raise SystemExit(main())
