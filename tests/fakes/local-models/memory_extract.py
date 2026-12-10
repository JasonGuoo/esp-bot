#!/usr/bin/env python3
"""Fake memory extractor (stands in for the MLX Qwen3-4B extractor).

Same process contract as local-models/memory_extract.py: argv[1] is the model
directory, one JSON payload on stdin, one JSON object on stdout.
"""
import json
import sys

import fixture_rules


def main():
    model_dir = sys.argv[1] if len(sys.argv) > 1 else None
    fixture = fixture_rules.load(model_dir)
    payload = json.loads(sys.stdin.readline() or "{}")
    text = json.dumps(payload, ensure_ascii=False)
    rule, response = fixture_rules.pick_rule(fixture, transcript=text)
    response = response or {"kind": "extraction", "value": {"items": []}}
    if response.get("kind") != "extraction":
        sys.exit(3)
    value = json.loads(json.dumps(response["value"]))
    words = (rule or {}).get("when", {}).get("transcript_contains", [])
    # Household items with no sources quote the payload turn that matched the rule,
    # exactly as a real extractor must (the store rejects unsupported quotes).
    for item in value.get("items", []):
        if item.get("sources"):
            continue
        for source in payload.get("sources", []):
            word = next((w for w in words if w in (source.get("text") or "")), None)
            if word:
                item["sources"] = [{"conversation_turn_id": source["conversation_turn_id"],
                                    "source_revision": source["source_revision"], "quote": word}]
                break
    # Legacy jobs expect {"facts": [...]}; household jobs expect {"items": [...]}.
    if "transcript" in payload and "facts" not in value:
        value = {"facts": []}
    if "transcript" not in payload and "items" not in value:
        value = {"items": []}
    print(json.dumps(value, ensure_ascii=False))


if __name__ == "__main__":
    main()
