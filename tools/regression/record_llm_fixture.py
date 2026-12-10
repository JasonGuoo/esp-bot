#!/usr/bin/env python3
"""Record an OpenAI-compatible streamed chat answer as a mock-LLM fixture.

OPT-IN ONLY. It refuses to run unless XIAODAI_ALLOW_RECORDING=1 is set, and it
always refuses under CI (CI, GITHUB_ACTIONS, BUILDKITE...) and inside the offline
regression (XIAODAI_OFFLINE_REGRESSION=1, set by run_all.sh). The API key is read
from the environment variable named by --api-key-env. It is never printed, logged
or written to the fixture. Review the output by hand before committing it to
tests/fixtures/llm/.

Example:
  XIAODAI_ALLOW_RECORDING=1 tools/regression/record_llm_fixture.py \\
      --base-url https://api.deepseek.com --model deepseek-chat --api-key-env DEEPSEEK_API_KEY \\
      --system-file /path/to/prompt.txt --prompt "你好" --prompt "讲个故事" \\
      --id recorded_greetings --out ~/workspace/temp/esp-bot/recorded_greetings.json
"""
import argparse
import json
import os
import sys
import time
import urllib.parse
import urllib.request
from datetime import datetime, timezone

CI_VARS = ("CI", "GITHUB_ACTIONS", "BUILDKITE", "GITLAB_CI", "JENKINS_URL", "TF_BUILD")


def refusal(env):
    if env.get("XIAODAI_OFFLINE_REGRESSION") == "1":
        return "refusing: inside the offline regression (network is forbidden there)"
    if any(env.get(v) for v in CI_VARS):
        return "refusing: recording never runs in CI"
    if env.get("XIAODAI_ALLOW_RECORDING") != "1":
        return "refusing: set XIAODAI_ALLOW_RECORDING=1 to record (this calls a real model provider)"
    return None


def stream_chat(base_url, model, key, messages, timeout):
    body = json.dumps({"model": model, "messages": messages, "stream": True}).encode()
    headers = {"Content-Type": "application/json", "Accept": "text/event-stream"}
    if key:
        headers["Authorization"] = "Bearer " + key
    request = urllib.request.Request(base_url.rstrip("/") + "/chat/completions", data=body, headers=headers)
    started = time.monotonic()
    chunks, reasoning, first_ms, finish = [], [], None, "stop"
    with urllib.request.urlopen(request, timeout=timeout) as response:
        for raw in response:
            line = raw.decode("utf-8", "replace").strip()
            if not line.startswith("data:"):
                continue
            data = line[5:].strip()
            if data == "[DONE]":
                break
            event = json.loads(data)
            choice = (event.get("choices") or [{}])[0]
            delta = choice.get("delta") or {}
            if delta.get("reasoning_content"):
                reasoning.append(delta["reasoning_content"])
            if delta.get("content"):
                if first_ms is None:
                    first_ms = int((time.monotonic() - started) * 1000)
                chunks.append(delta["content"])
            finish = choice.get("finish_reason") or finish
    return {"kind": "stream", "chunks": chunks, "reasoning": reasoning,
            "first_token_delay_ms": first_ms or 0, "finish_reason": finish}


def main(argv=None, env=None):
    env = os.environ if env is None else env
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--base-url", required=True)
    parser.add_argument("--model", required=True)
    parser.add_argument("--api-key-env", default="")
    parser.add_argument("--system-file")
    parser.add_argument("--prompt", action="append", required=True)
    parser.add_argument("--id", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--timeout", type=float, default=60)
    args = parser.parse_args(argv)
    reason = refusal(env)
    if reason:
        print(reason, file=sys.stderr)
        return 3
    key = env.get(args.api_key_env, "") if args.api_key_env else ""
    system = open(args.system_file, encoding="utf-8").read() if args.system_file else None
    rules = []
    for i, prompt in enumerate(args.prompt):
        messages = ([{"role": "system", "content": system}] if system else []) + [{"role": "user", "content": prompt}]
        response = stream_chat(args.base_url, args.model, key, messages, args.timeout)
        rules.append({"name": f"recorded-{i + 1}", "when": {"last_user_contains": [prompt]}, "response": response})
        print(f"recorded {prompt!r}: {len(response['chunks'])} chunks, first token {response['first_token_delay_ms']} ms")
    fixture = {
        "format": "xiaodai-llm-fixture/1", "id": args.id, "provider": "openai-chat",
        "description": f"Recorded from {args.model}; review before committing.",
        "recorded": {"at": datetime.now(timezone.utc).isoformat(), "host": urllib.parse.urlparse(args.base_url).hostname,
                     "model": args.model, "system_prompt_chars": len(system or "")},
        "rules": rules,
        "default": {"kind": "stream", "chunks": ["嗯嗯，我在听。"]},
    }
    with open(args.out, "w", encoding="utf-8") as out:
        json.dump(fixture, out, ensure_ascii=False, indent=2)
        out.write("\n")
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
