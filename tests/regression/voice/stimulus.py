"""Validate actual synthesized PCM before counting an acoustic trial."""
from array import array
import math
from pathlib import Path
import subprocess
import sys
import wave


def chinese_voice(name):
    if name in ('Tingting', 'Eddy', 'Flo'):
        return name + ' (Chinese (China mainland))'
    return name


def inspect_pcm(path, text):
    with wave.open(str(path), 'rb') as audio:
        if audio.getsampwidth() != 2 or audio.getnchannels() != 1 or audio.getframerate() != 16000:
            raise ValueError('Expected mono 16-bit 16 kHz PCM')
        data = audio.readframes(audio.getnframes())
    pcm = array('h', data)
    if sys.byteorder != 'little': pcm.byteswap()
    duration = len(pcm)/16000
    # Conservative lower bound catches a whole Chinese sentence silently dropped
    # by an incorrectly selected language. Not an intelligibility assertion.
    minimum = max(.15, sum(c.isalnum() for c in text)*.035)
    rms = math.sqrt(sum(int(v)*v for v in pcm)/max(1,len(pcm)))
    voiced = sum(abs(v)>164 for v in pcm)/16000
    stats = dict(duration_ms=round(duration*1000), rms_dbfs=round(20*math.log10(max(rms,1)/32768),1),
                 peak=max(map(abs,pcm),default=0), above_minus46db_ms=round(voiced*1000))
    if duration < minimum or rms < 58 or voiced < .04:
        raise ValueError(f'Invalid acoustic stimulus: {stats}; minimum duration {minimum:.3f}s')
    return stats


def synthesize(text, voice, rate, path):
    path = Path(path)
    voice = chinese_voice(voice)
    subprocess.run(['/usr/bin/say','-v',voice,'-r',str(rate),'-o',str(path),text],check=True,timeout=30)
    pcm = path.with_suffix('.wav')
    subprocess.run(['/usr/bin/afconvert','-f','WAVE','-d','LEI16@16000','-c','1',str(path),str(pcm)],check=True,timeout=30)
    return dict(voice=voice,rate=rate,**inspect_pcm(pcm,text))
