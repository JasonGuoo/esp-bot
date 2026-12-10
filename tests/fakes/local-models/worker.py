#!/usr/bin/env python3
"""Fake local model worker: the real JSONL contract of local-models/worker.py,
answered from a fixture. No model is loaded and nothing touches the network.

ASR: the request audio carries an ASCII tag ``tag:<name>`` (anywhere in the
decoded bytes); the fixture maps it to a transcript or an error code.
TTS: deterministic 16 kHz mono silence, 60 ms per character.
"""
import argparse
import base64
import io
import json
import re
import sys
import wave

import fixture_rules

SAMPLE_RATE = 16000


def silence(text):
    frames = min(30_000, 60 * max(1, len(text))) * SAMPLE_RATE // 1000
    buf = io.BytesIO()
    with wave.open(buf, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(SAMPLE_RATE)
        out.writeframes(b"\0\0" * frames)
    return buf.getvalue(), frames


def tag_of(payload):
    raw = base64.b64decode(payload.get("wav_base64") or "", validate=False)
    found = re.search(rb"tag:([a-z0-9_-]+)", raw)
    return found.group(1).decode() if found else raw.decode("utf-8", "replace").strip()


def handle(op, payload, fixture):
    if op == "health":
        return {"ready": True, "fake": True, "asr": {"model_id": "fake-asr"}, "tts": {"backend": "fake-silence"}}
    if op == "transcribe":
        response = fixture_rules.pick(fixture, audio_tag=tag_of(payload)) or {}
        if response.get("kind") == "transcript":
            return {"text": response["text"], "language": "zh", "model_id": "fake-asr", "segments": [],
                    "quality": {"duration_ms": 800}}
        raise Failure(response.get("code", "no_speech"), response.get("message", "No recognized speech"))
    if op == "tts":
        text = payload.get("text") or ""
        if not text.strip():
            raise Failure("tts_text_invalid", "Supply text.")
        wav, frames = silence(text)
        return {"wav_base64": base64.b64encode(wav).decode("ascii"), "sample_rate": SAMPLE_RATE, "channels": 1,
                "format": "pcm_s16le", "container": "wav", "duration_ms": frames * 1000 // SAMPLE_RATE,
                "voice": "fake", "backend": "fake-silence", "streaming": False}
    if op == "unload":
        return {"unloaded": True}
    raise Failure("unsupported_operation", f"fake worker does not implement {op}")


class Failure(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--model-dir")
    args, _ = parser.parse_known_args()
    fixture = fixture_rules.load(args.model_dir)
    for line in sys.stdin:
        request = json.loads(line)
        reply = {"id": request.get("id")}
        try:
            reply.update(ok=True, result=handle(request.get("op"), request.get("payload") or {}, fixture))
        except Failure as exc:
            reply.update(ok=False, error={"code": exc.code, "message": str(exc)})
        print(json.dumps(reply, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
