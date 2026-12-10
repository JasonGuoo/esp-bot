# Mock LLM fixtures (`xiaodai-llm-fixture/1`)

Every model touchpoint in the offline regression is scripted by one JSON file in
this directory. No test calls a real model provider: `tools/regression/run_all.sh`
kills any non-loopback connection and fails the run if anything goes through its
tripwire proxy.

| File | Provider | Used by |
| --- | --- | --- |
| `chat_companion.json` | `openai-chat` | fast-core HTTP route (chat, context, slow answer, hang, handoff) |
| `route_race.json` | `openai-chat` | route racing / failover (one fake server per `when.route`) |
| `opencode_tools.json` | `opencode` | OpenCode harness (tools, quota fallback, stuck turn) |
| `codex_luna.json` | `codex-app-server` | Luna (Codex app-server): streaming, `xiaodai_control` tool call, failure, handoff |
| `local_models.json` | `local-models` | fake ASR/TTS worker and memory extractor (`tests/fakes/local-models`) |

## Format

```json
{
  "format": "xiaodai-llm-fixture/1",
  "id": "chat_companion",
  "provider": "openai-chat",
  "description": "what this script is for",
  "recorded": {"at": "...", "host": "...", "model": "..."},
  "rules": [
    {"name": "greeting", "when": {"last_user_contains": ["你好"]}, "times": 1,
     "response": {"kind": "stream", "chunks": ["你好呀，我是小呆。", "今天想聊点什么？"]}}
  ],
  "default": {"kind": "stream", "chunks": ["嗯嗯，我在听。"]}
}
```

- Unknown fields are rejected everywhere (`deny_unknown_fields`), and the format string must match.
- `recorded` is optional provenance written by the recorder. It never contains keys.
- Rules are tried in order. The first rule whose `when` holds and whose `times`
  budget is not used up answers. Otherwise `default` answers. A fake with no
  default and no match answers with an error and counts an `unmatched` request.
  Each fake keeps an `answered_by` log of rule names for assertions.
- `when` conditions (all present ones must hold; empty matches everything):
  - `last_user_contains`: any of these substrings is in the last user text.
  - `prompt_contains`: all of these substrings are in the whole prompt (system, context and messages).
  - `request_index`: 0-based request count seen by this fake instance.
  - `route`: the route id a `FakeChat` was started for.
  - `audio_tag` (local-models): the `tag:<name>` marker in the request WAV.
  - `transcript_contains` (local-models): any of these substrings is in the extraction payload.

### Response kinds (`response.kind`)

`openai-chat` (`testkit/openai.rs`):
- `stream` {chunks, reasoning?, first_token_delay_ms?, chunk_delay_ms?, finish_reason? = "stop", done_marker? = true}
- `handoff` {first_token_delay_ms?}: answers exactly `〔转交〕`.
- `http_error` {status, body?, delay_ms?}
- `hang`: headers, then nothing (timeouts, races, cancellation). Dropping the connection counts as `cancelled`.
- `truncated` {chunks, chunk_delay_ms?}: tokens, then EOF without finish_reason or `[DONE]`.
- `provider_error` {message}: an in-stream `{"error":…}` event.

`opencode` (`testkit/opencode.rs`):
- `reply` {structured?, text?, deltas?, delay_ms?}: `structured` is serialised as the final text (the device response schema).
- `step_failed` {error}: `session.step.failed` with a native StructuredError, e.g.
  `{"type":"APIError","status":429,"code":"insufficient_quota"}`. The harness classifies it and may fork to the next route.
- `execution_failed` {error}
- `hang`

`codex-app-server` (`testkit/codex.rs`):
- `reply` {deltas, delta_delay_ms?, first_delay_ms?}
- `tool_call` {arguments, then?}: calls the host's `xiaodai_control` tool, logs the receipt, then streams `then`.
- `fail` {message}
- `handoff`
- `hang`: until `turn/interrupt`.

`local-models` (`tests/fakes/local-models/fixture_rules.py`):
- `transcript` {text}
- `error` {code, message?}
- `extraction` {value}: the JSON the memory extractor prints, e.g. `{"items":[…]}` or `{"facts":[…]}`.
  Household items with empty `sources` are bound to the payload source whose text matched.

## Adding or recording a fixture

1. Write the JSON by hand. Keep replies short and deterministic. `cargo test --lib testkit`
   validates every file here (format, provider-specific kinds, unique ids).
2. Or record a real answer, which is opt-in and never runs in CI or in the guarded run:
   `XIAODAI_ALLOW_RECORDING=1 tools/regression/record_llm_fixture.py --help`.
   The key is read from the environment variable you name and is never written.
   Review the output and trim it before moving it here.
3. Bump the format version only for an incompatible change, and update `testkit::FORMAT`.
