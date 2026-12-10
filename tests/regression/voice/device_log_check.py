"""Assess real USB boot logs; a synthetic fixture validates only this checker."""
import argparse
import json
from pathlib import Path
import re


def assess_boot(text, minimum_uptime_ms=60000, require_aec=True):
    lines=[]
    for line in text.splitlines():
        if line.startswith('{'):
            row=json.loads(line)
            line=row.get('detail','')
        lines.append(line)
    text='\n'.join(lines)
    errors=[]
    if re.search(r'Guru Meditation|panic.ed|Assertion failed|abort\(\)',text):
        errors.append('device_crashed')
    boots=re.findall(r'Boot reset_reason=(\d+)',text)
    if len(boots)!=1 or boots[0]!='1': errors.append('boot_not_single_clean_reset')
    uptime=max([int(x) for x in re.findall(r'I \((\d+)\)',text)] or [0])
    if uptime<minimum_uptime_ms: errors.append('observation_too_short')
    for worker in ('capture','vision'):
        stacks=re.findall(r'PIE '+worker+r' stack=0x([0-9a-fA-F]+)',text)
        if not stacks or any(not 0x2f000000<=int(p,16)<0x2f080000 for p in stacks):
            errors.append(worker+'_stack_not_internal_dma_ram')
        cores=re.findall(r'PIE '+worker+r' stack=0x[0-9a-fA-F]+ core=(\d+)',text)
        if not cores or any(c!='1' for c in cores):errors.append(worker+'_not_on_simd_core')
    if require_aec and not re.search(r'audio aec=1',text):errors.append('aec_not_running')
    if require_aec and (not re.search(r'AEC\(FD_LOW_COST,',text) or 'NLP_OFF' in text):
        errors.append('full_duplex_echo_suppression_not_configured')
    quiet=False; saturated=0
    for line in text.splitlines():
        raw=re.search(r'means=\((\d+),(\d+)\)',line)
        if raw: quiet=max(map(int,raw.groups()))<128
        output=re.search(r'keyword runs=.*dbfs=([-\d.]+) input_peak=(\d+)',line)
        if output:
            saturated=saturated+1 if quiet and float(output[1])>-6 and int(output[2])>30000 else 0
            if saturated>=3:
                errors.append('afe_saturated_while_raw_input_quiet');break
    frames=[int(x) for x in re.findall(r'afe_frames=(\d+)',text)]
    if len(frames)<2 or frames[-1]<=frames[0]:errors.append('afe_not_advancing')
    fmt=re.search(r'AFE format: feed=(\d+)/\d+ channels fetch=(\d+)/',text)
    flow=[tuple(map(int,x)) for x in re.findall(r'audio_capture=(\d+) afe_frames=(\d+)',text)]
    if fmt and len(flow)>=2:
        inputs=(flow[-1][0]-flow[0][0])*int(fmt[1])
        outputs=(flow[-1][1]-flow[0][1])*int(fmt[2])
        if inputs>16000 and outputs<inputs*.7:errors.append('afe_output_not_keeping_up')
    else:errors.append('afe_flow_evidence_missing')
    camera=[int(x) for x in re.findall(r'vision=capturing[^\n]* frames=(\d+)',text)]
    if len(camera)<2 or camera[-1]<=camera[0]:errors.append('camera_not_advancing')
    return {'passed':not errors,'errors':errors,'observed_uptime_ms':uptime,
            'scope':'boot, stack placement and concurrent progress; not acoustic acceptance'}


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('log',type=Path)
    args=parser.parse_args()
    result=assess_boot(args.log.read_text())
    print(json.dumps(result,ensure_ascii=False,indent=2))
    raise SystemExit(0 if result['passed'] else 1)
