# Fake model processes

`local-models/worker.py` and `local-models/memory_extract.py` speak the same
contracts as `server/bot-server/local-models/worker.py` and `memory_extract.py`, but
they answer from `tests/fixtures/llm/local_models.json`. They load no model and never
touch the network.

- Worker (JSONL on stdin/stdout, `{"id","op","payload"}` → `{"id","ok","result"|"error"}`):
  - `health`
  - `transcribe`: the decoded WAV bytes carry an ASCII marker `tag:<name>`, which
    is matched by `when.audio_tag`. For example, `tag:greeting` gives "小呆你好"
    and `tag:silence` gives `no_speech`.
  - `tts`: deterministic 16 kHz mono silence, 60 ms per character.
  - `unload`
- Memory extractor: `python -B memory_extract.py <model_dir>` reads one JSON payload on
  stdin and prints the fixture's `extraction` value.
- Fixture lookup order: `<model_dir>/fixture.json`, then `$XIAODAI_FAKE_MODELS_FIXTURE`,
  then the repo default.

The Rust tests point `BrainConfig.models.script` at the fake worker. The brain finds
the extractor as the worker's sibling. Contract tests:
`python3 -m unittest discover -s tests/fakes/local-models -p 'test_*.py'`.
