"""Shared rule matching for the local-model fakes (format xiaodai-llm-fixture/1)."""
import json
import os
from pathlib import Path

FORMAT = "xiaodai-llm-fixture/1"
DEFAULT = Path(__file__).resolve().parents[2] / "fixtures/llm/local_models.json"


def load(model_dir=None):
    candidates = []
    if model_dir:
        candidates.append(Path(model_dir) / "fixture.json")
    if os.environ.get("XIAODAI_FAKE_MODELS_FIXTURE"):
        candidates.append(Path(os.environ["XIAODAI_FAKE_MODELS_FIXTURE"]))
    candidates.append(DEFAULT)
    for path in candidates:
        if path.is_file():
            fixture = json.loads(path.read_text(encoding="utf-8"))
            if fixture.get("format") != FORMAT or fixture.get("provider") != "local-models":
                raise SystemExit(f"{path}: not a local-models fixture")
            return fixture
    raise SystemExit("no local-models fixture found")


def pick(fixture, audio_tag=None, transcript=None):
    return pick_rule(fixture, audio_tag, transcript)[1]


def pick_rule(fixture, audio_tag=None, transcript=None):
    for rule in fixture.get("rules", []):
        when = rule.get("when", {})
        if "audio_tag" in when and when["audio_tag"] != audio_tag:
            continue
        if "audio_tag" not in when and audio_tag is not None:
            continue
        words = when.get("transcript_contains", [])
        if words and not (transcript and any(w in transcript for w in words)):
            continue
        if not words and "audio_tag" not in when:
            continue
        return rule, rule["response"]
    return None, fixture.get("default")
