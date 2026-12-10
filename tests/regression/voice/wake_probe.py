#!/usr/bin/env python3
"""Opt-in wake matrix; requires the supervised private USB JSONL collector.

No `wake` command is sent. Stop/light select a passive precondition only.
No pre-wake microphone recording is saved. Synthetic recall is not human recall.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import time
from stimulus import synthesize


def matrix():
    rows=[]
    for state in ('idle','sleeping'):
        for voice in ('Tingting','Eddy','Flo'):
            for rate in (145,165,185):
                rows.append(dict(state=state,voice=voice,rate=rate,text='小呆小呆',expected=True))
        for text in ('小呆','小明小明','今天我们一起搭积木'):
            rows.append(dict(state=state,voice='Tingting',rate=165,text=text,expected=False))
    return [dict(id=f'wake-{i+1:02}',**row) for i,row in enumerate(rows)]


def assess(scene, rows, passive_observed):
    logs='\n'.join(r.get('detail','') for r in rows)
    events=[r.get('event',r) for r in rows]
    keyword=[int(n) for n in re.findall(r'keyword runs=(\d+)',logs)]
    manual=any(r.get('kind')=='touch.wake' for r in events) or any(r.get('kind')=='test.action' and r.get('action',{}).get('cmd','').startswith(('wake','touch ')) for r in rows)
    wakes=sum(r.get('kind')=='wake.detected' for r in events)
    active=bool(re.search(r'mode=(engaged|waking)\b',logs))
    advancing=len(keyword)>1 and keyword[-1]>keyword[0]
    failures=[]
    if manual:failures.append('manual_activation_contaminated_trial')
    if scene['expected']:
        if not wakes:failures.append('no_keyword_event')
        if not active:failures.append('no_runtime_activation')
    elif wakes or active:failures.append('unexpected_activation')
    # A negative without inference is not evidence that the phrase was rejected.
    elif not advancing:failures.append('keyword_inference_not_observed')
    return dict(id=scene['id'],state=scene['state'],voice=scene['voice'],rate=scene['rate'],
                expected=scene['expected'],wake_events=wakes,activated=active,
                keyword_advancing=advancing,failures=failures,
                result='not_run' if not passive_observed or manual else ('fail' if failures else 'pass'))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--run-live',action='store_true')
    p.add_argument('--state',choices=('idle','sleeping'))
    p.add_argument('--negative-only',action='store_true')
    p.add_argument('--start',type=int,default=1)
    p.add_argument('--device-events',type=Path,required=True)
    p.add_argument('--device-control',type=Path,required=True)
    p.add_argument('--output',type=Path,required=True)
    args=p.parse_args();scenes=[s for s in matrix()[max(0,args.start-1):] if (not args.state or s['state']==args.state) and (not args.negative_only or not s['expected'])]
    if not args.run_live:print(json.dumps(scenes,ensure_ascii=False,indent=2));return 0
    if args.output.resolve().is_relative_to(Path(__file__).resolve().parents[3]):p.error('Keep live evidence outside the repository')
    os.umask(0o077);args.output.mkdir(parents=True,exist_ok=False)
    def cmd(s):
        with args.device_control.open('a') as f:f.write(json.dumps({'cmd':s})+'\n')
    def logs():return args.device_events.read_text()
    for s in scenes:s['pcm']=synthesize(s['text'],s['voice'],s['rate'],args.output/(s['id']+'.aiff'))
    results=[]
    try:
        for s in scenes:
            before_setup=len(logs());cmd('stop');cmd('light test '+('255' if s['state']=='idle' else '0'))
            time.sleep(3);start=len(logs());deadline=time.monotonic()+50;ready=False
            while time.monotonic()<deadline:
                fresh=logs()[start:]
                states=re.findall(r'mode=(\w+) conversation=(\w+)',fresh)
                if states and states[-1]==(s['state'],'none'):ready=True;break
                time.sleep(.25)
            setup=logs()[before_setup:];(args.output/(s['id']+'-setup.jsonl')).write_text(setup)
            begin=len(logs());start_mono=time.monotonic()
            if ready:
                subprocess.run(['/usr/bin/afplay',str(args.output/(s['id']+'.aiff'))],check=True,timeout=30)
                # Sleeping diagnostics are every 15 s; negatives need two samples.
                time.sleep(32 if s['state']=='sleeping' and not s['expected'] else 7)
            raw=logs()[begin:];(args.output/(s['id']+'-events.jsonl')).write_text(raw)
            rows=[json.loads(line) for line in raw.splitlines() if line.strip()]
            result=assess(s,rows,ready);result.update(scene=s,start_monotonic=start_mono)
            results.append(result);print(json.dumps(result,ensure_ascii=False),flush=True)
            (args.output/'results.json').write_text(json.dumps(results,ensure_ascii=False,indent=2))
    finally:
        cmd('stop');cmd('light test off')
        (args.output/'results.json').write_text(json.dumps(results,ensure_ascii=False,indent=2))
    return 0 if all(r['result']=='pass' for r in results) else 1


if __name__=='__main__':raise SystemExit(main())
