#!/usr/bin/env python3
"""Opt-in acoustic stress runner. Requires the supervised USB JSONL collector.

Only one board/client may run. Receipt timings are NOT air-to-air latency.
Never infer semantic success from turn.understood or an old completion.
"""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import time
from stimulus import synthesize


class Tail:
    def __init__(self, path):
        self.path = path
        self.file = path.open()
        self.file.seek(0, 2)
        self.rows = []

    def collect(self):
        try:
            current = self.path.stat()
        except FileNotFoundError:
            return self.rows  # Atomic log rotation can briefly remove the path.
        if (current.st_dev, current.st_ino) != (os.fstat(self.file.fileno()).st_dev, os.fstat(self.file.fileno()).st_ino):
            # Drain the old file first; then follow the new generation from byte 0.
            self._drain()
            self.file.close()
            self.file = self.path.open()
            self.rows.append(dict(kind='probe.log_rotated',at_ms=time.time()*1000))
        elif current.st_size < self.file.tell():
            self.file.seek(0)
            self.rows.append(dict(kind='probe.log_truncated',at_ms=time.time()*1000))
        return self._drain()

    def _drain(self):
        while True:
            pos = self.file.tell()
            line = self.file.readline()
            if not line.endswith('\n'):
                self.file.seek(pos)
                return self.rows
            raw = json.loads(line)
            if raw.get('kind') == 'event':
                raw = dict(raw['event'], host_monotonic=raw['host_monotonic'])
            # Content-free public telemetry only. The source file stays private.
            keys = ('kind', 'at_ms', 'host_monotonic', 'device_ms', 'phase', 'status',
                    'code', 'stage', 'elapsed_ms', 'reason', 'dropped_logs',
                    'device_commit_to_write_ms','device_vad_end_to_write_ms','server_commit_to_report_ms')
            self.rows.append({k: raw[k] for k in keys if k in raw})


def device_delta(rows, start, end):
    a = next((r for r in rows if r.get('kind') == start), None)
    b = next((r for r in rows if a and r.get('kind') in end and
              r.get('device_ms', -1) >= a.get('device_ms', 0)), None)
    if a and b and 'device_ms' in a and 'device_ms' in b:
        return b['device_ms'] - a['device_ms']
    return None


def assess(scene, server, device, stimuli):
    questions = [s for s in stimuli if s['role'] == 'question']
    inserts = [s for s in stimuli if s['role'] == 'interrupt']
    result = {'id': scene['id'], 'semantic_review': 'not_run', 'passed': False,
              'interrupt_requested': bool(scene.get('insert')),
              'interrupt_delivered': bool(inserts), 'metrics': {}, 'failures': []}
    if not questions:
        result['failures'].append('question_not_delivered')
        return result
    # A cancelled receipt is expected on interruption. Failed playback is not.
    result['failures'] += [r.get('code', r.get('status', 'turn_failed')) for r in server
                           if r.get('kind') == 'device.turn.failed' or
                           (r.get('kind') == 'device.audio' and r.get('status') in ('failed', 'unconfirmed'))]
    if any(r.get('kind') == 'touch.wake' for r in device):
        result['failures'].append('manual_touch_during_trial')
    barge = [r for r in device if r.get('kind') == 'barge.in']
    before = not inserts or any(r.get('host_monotonic', math.inf) < inserts[0]['start_mono'] for r in barge)
    if barge and before:
        result['failures'].append('self_barge_or_preexisting_input')
    if scene.get('insert') and not inserts:
        result['failures'].append('overlap_precondition_not_reached')
    boundary = inserts[-1] if inserts else questions[-1]
    # Commit must belong to an input begun after this stimulus started. ASR can
    # finish during the player's trailing silence; process exit is not speech
    # end. Conversely a delayed ASR of a previously committed question must not
    # be counted as the response to an interruption.
    after = [r for r in server if r.get('at_ms', 0) >= boundary['end_ms']]
    commit = next((r for r in server if r.get('kind') == 'device.turn.started' and
                   r.get('at_ms', 0) >= boundary['start_ms']), None)
    current = [r for r in server if commit and r.get('at_ms', 0) >= commit['at_ms']]
    understood = next((r for r in current if r.get('kind') == 'turn.understood'), None)
    audio = next((r for r in current if understood and r.get('kind') == 'device.audio' and
                  r.get('status') == 'started' and r['at_ms'] >= understood['at_ms']), None)
    done = next((r for r in current if audio and r.get('kind') == 'device.turn.completed' and
                 r['at_ms'] >= audio['at_ms']), None)
    result['asr_before_player_exit'] = bool(understood and understood['at_ms'] < boundary['end_ms'])
    result['response_candidate'] = bool(understood and audio and done)
    if understood:
        result['metrics']['input_end_to_understood_receipt_ms'] = understood['at_ms'] - boundary['end_ms']
    if audio:
        result['metrics']['input_end_to_new_audio_receipt_ms'] = audio['at_ms'] - boundary['end_ms']
    if inserts:
        later = [r for r in barge if r.get('host_monotonic', 0) >= inserts[0]['start_mono']]
        if later:
            result['metrics']['insert_start_to_barge_receipt_ms'] = round(1000 * (later[0]['host_monotonic'] - inserts[0]['start_mono']))
        else:
            result['failures'].append('no_barge_observed')
        delta = device_delta([r for r in device if r.get('host_monotonic', 0) >= inserts[0]['start_mono']],
                             'barge.in', ('playback.failed', 'playback.done'))
        if delta is not None:
            result['metrics']['device_barge_to_playback_end_ms'] = delta
    if scene.get('stop_only'):
        # Must observe cancelled playback and no resumption for the whole window.
        stopped = [r for r in after if r.get('kind') == 'device.audio' and r.get('status') == 'cancelled']
        # Cancellation may happen while the short Stop is still being spoken.
        stopped += [r for r in server if inserts and r.get('at_ms', 0) >= inserts[0]['start_ms'] and
                    r.get('kind') == 'device.audio' and r.get('status') == 'cancelled']
        resumed = any(r.get('kind') == 'device.audio' and r.get('status') == 'started' for r in after)
        result['transport_candidate'] = bool(stopped) and not resumed and not result['failures']
        if not result['transport_candidate']:
            result['failures'].append('stop_not_confirmed_or_resumed')
    else:
        if not result['response_candidate']:
            result['failures'].append('no_complete_new_response')
        # A completed model response or an ACK is not proof that the last
        # answer finished playing and the device accepted the next question.
        starts = [r for r in current if r.get('kind') == 'device.audio' and r.get('status') == 'started']
        last_start = max((r['at_ms'] for r in starts), default=None)
        finished = next((r for r in current if last_start is not None and
                         r.get('kind') == 'device.audio' and r.get('status') == 'finished' and
                         r.get('at_ms', 0) >= last_start), None)
        listening = next((r for r in current if done and finished and
                          r.get('kind') == 'device.activity' and r.get('phase') == 'listening' and
                          r.get('at_ms', 0) >= max(done['at_ms'], finished['at_ms'])), None)
        result['final_playback_finished'] = finished is not None
        result['followup_ready_after_playback'] = listening is not None
        if not finished:
            result['failures'].append('final_playback_not_finished')
        if not listening:
            result['failures'].append('followup_not_ready_after_playback')
        result['transport_candidate'] = result['response_candidate'] and not result['failures']
    result['stage_receipts'] = [r for r in current if r.get('kind') == 'turn.stage_completed']
    return result


def activation_ready(server, device):
    # A transport-level listening event alone cannot establish microphone readiness.
    return (any(r.get('kind') == 'device.activity' and r.get('phase') == 'listening' for r in server)
            and any(r.get('kind') == 'capture.ready' for r in device))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--run-live', action='store_true')
    p.add_argument('--scenes', type=Path, default=Path(__file__).with_name('interrupt_scenes.json'))
    p.add_argument('--server-log', type=Path, default=Path.home()/'Xiaodai_Server/runtime/logs/server.jsonl')
    p.add_argument('--device-events', type=Path, required=True)
    p.add_argument('--device-control', type=Path, required=True)
    p.add_argument('--output', type=Path, required=True)
    p.add_argument('--limit', type=int)
    p.add_argument('--timeout', type=float, default=45)
    args = p.parse_args()
    scenes = json.loads(args.scenes.read_text())[:args.limit]
    if not args.run_live:
        print(json.dumps(scenes, ensure_ascii=False, indent=2)); return 0
    if args.output.resolve().is_relative_to(Path(__file__).resolve().parents[3]):
        p.error('Live artifacts must stay outside the repository')
    os.umask(0o077)
    args.output.mkdir(parents=True, exist_ok=False)
    (args.output/'scenes.json').write_text(json.dumps(scenes, ensure_ascii=False, indent=2))
    # Pre-generate every input before starting any measured conversation.
    input_checks = {}
    for scene in scenes:
        lines = [('question', scene['question'], scene['voice'])]
        lines += [(f'insert-{i}', part['text'], part.get('voice', scene['voice']))
                  for i, part in enumerate(scene.get('insert', []))]
        for label, text, voice in lines:
            input_checks[f"{scene['id']}-{label}"] = synthesize(text,voice,scene['rate'],args.output/f"{scene['id']}-{label}.aiff")
    (args.output/'input-checks.json').write_text(json.dumps(input_checks,ensure_ascii=False,indent=2))
    server, device = Tail(args.server_log), Tail(args.device_events)
    results = []
    def cmd(value):
        with args.device_control.open('a') as f:
            f.write(json.dumps({'cmd': value})+'\n')
    def play(scene, label, role, stimuli):
        s = {'role': role, 'label': label, 'start_ms': time.time()*1000, 'start_mono': time.monotonic()}
        proc = subprocess.Popen(['/usr/bin/afplay', '-v', '1.1', str(args.output/f"{scene['id']}-{label}.aiff")])
        try:
            while proc.poll() is None:
                server.collect(); device.collect(); time.sleep(.03)
                if time.monotonic()-s['start_mono'] > 40:
                    raise TimeoutError('input playback exceeded 40 s')
            if proc.returncode: raise RuntimeError(f'input player exited {proc.returncode}')
        finally:
            if proc.poll() is None: proc.terminate(); proc.wait(timeout=5)
        s.update(end_ms=time.time()*1000, end_mono=time.monotonic()); stimuli.append(s)
    recovery = True
    last_group = None
    try:
        for scene in scenes:
            si, di = len(server.collect()), len(device.collect())
            actions, stimuli = [], []
            if recovery or scene['group'] != last_group:
                actions.append('initial_activation' if scene['group'] != last_group else 'failure_recovery_stop_wake')
                cmd('stop'); time.sleep(2); cmd('wake')
                until = time.monotonic()+12
                while time.monotonic()<until:
                    fresh = server.collect()[si:]
                    if activation_ready(fresh, device.collect()[di:]): break
                    time.sleep(.05)
                else:
                    results.append(dict(id=scene['id'], passed=False, failures=['activation_or_capture_ready_missing'], actions=actions))
                    print(json.dumps(results[-1]), flush=True); continue
                # Both receipts were observed; retain the setup gap.
                # Fast follow-up gaps remain explicit and are not silently extended.
                time.sleep(2)
            else:
                actions.append('continued_without_wake'); time.sleep(scene.get('gap', .8))
            # Separate setup/failed prior turn from this actual stimulus window.
            setup = server.collect()[si:]
            si, di = len(server.rows), len(device.collect())
            play(scene, 'question', 'question', stimuli)
            start = time.monotonic(); delivered = False; window_missed = False
            while time.monotonic()-start < args.timeout:
                sr, dr = server.collect()[si:], device.collect()[di:]
                starts = [r for r in sr if r.get('kind')=='device.audio' and r.get('status')=='started']
                if scene.get('insert') and not delivered and len(starts)>=scene.get('playback_ordinal',1):
                    target = starts[scene.get('playback_ordinal',1)-1]
                    if time.time()*1000 >= target['at_ms']+scene['offset_ms']:
                        end = any(r.get('kind')=='device.audio' and r.get('status') in ('finished','cancelled','failed') and
                                  r['at_ms']>target['at_ms'] for r in sr)
                        if end:
                            window_missed = True; break
                        for i, part in enumerate(scene['insert']):
                            if i: time.sleep(part.get('pause', .3))
                            play(scene, f'insert-{i}', 'interrupt', stimuli)
                        delivered = True
                assessment = assess(scene, sr, dr, stimuli)
                if scene.get('stop_only') and delivered and time.monotonic()-stimuli[-1]['end_mono']>=6: break
                if (not scene.get('insert') or delivered) and assessment.get('response_candidate'):
                    # Allow the next-listening receipt, but do not wait away failures.
                    if any(r.get('phase')=='listening' and r.get('at_ms',0)>stimuli[-1]['end_ms'] for r in sr): break
                if any(r.get('kind')=='device.turn.failed' for r in sr) and (delivered or not starts):
                    time.sleep(2); break
                time.sleep(.03)
            time.sleep(.4)
            sr, dr = server.collect()[si:], device.collect()[di:]
            result = assess(scene, sr, dr, stimuli)
            result.update(actions=actions, stimuli=stimuli, window_missed=window_missed,
                          setup_events=setup, events=sr, device_events=dr)
            # Recovery is explicit, never silently skip to a different trial.
            latest_phase = next((r.get('phase') for r in reversed(sr) if r.get('kind')=='device.activity'), None)
            recovery = not result['transport_candidate'] or latest_phase!='listening' or scene.get('stop_only',False)
            last_group=scene['group']; results.append(result)
            (args.output/f"{scene['id']}.json").write_text(json.dumps(result, ensure_ascii=False, indent=2))
            with args.device_control.open('a') as f: f.write(json.dumps({'capture':scene['id']})+'\n')
            print(json.dumps({k:v for k,v in result.items() if k not in ('events','device_events','setup_events','stimuli')},ensure_ascii=False),flush=True)
    finally:
        cmd('stop'); server.file.close(); device.file.close()
        summary={'planned':len(scenes),'executed':len(results),'passed':False,
                 'semantic_review':'not_run','scope':'synthetic acoustic stimuli; host receipt proxies, not air-to-air latency',
                 'transport_candidates':sum(r.get('transport_candidate',False) for r in results),
                 'results':results}
        (args.output/'report.json').write_text(json.dumps(summary,ensure_ascii=False,indent=2))
    return 2 if all(r.get('transport_candidate') for r in results) else 1


if __name__ == '__main__':
    raise SystemExit(main())
