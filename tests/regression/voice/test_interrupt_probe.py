import unittest
from array import array
from pathlib import Path
import math
import tempfile
import wave
from stimulus import chinese_voice, inspect_pcm
from interrupt_probe import assess, device_delta, Tail, activation_ready
import json


class InterruptProbeTests(unittest.TestCase):
    def test_follows_rotated_server_log_without_accepting_old_history(self):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)/'server.jsonl';p.write_text('{"kind":"old"}\n')
            tail=Tail(p)
            try:
                self.assertEqual(tail.collect(),[])
                with p.open('a') as f:f.write('{"kind":"before_rotation"}\n')
                p.rename(p.with_suffix('.old'))
                p.write_text('{"kind":"after_rotation","at_ms":1}\n')
                self.assertEqual([r['kind'] for r in tail.collect()],['before_rotation','probe.log_rotated','after_rotation'])
                with p.open('a') as f:f.write('{"kind":"part')
                self.assertEqual(len(tail.collect()),3)
                with p.open('a') as f:f.write('ial"}\n')
                self.assertEqual(tail.collect()[-1]['kind'],'partial')
            finally:tail.file.close()

    def test_rejects_silent_or_truncated_chinese_stimulus(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/'input.wav'
            for count,amplitude,valid in [(184,1000,False),(16000,0,False),(16000,3000,True)]:
                with wave.open(str(path),'wb') as w:
                    w.setnchannels(1);w.setsampwidth(2);w.setframerate(16000)
                    pcm=array('h',(round(amplitude*math.sin(i*.2)) for i in range(count)))
                    import sys
                    if sys.byteorder!='little':pcm.byteswap()
                    w.writeframes(pcm.tobytes())
                if valid:self.assertEqual(inspect_pcm(path,'这里有一整句中文')['duration_ms'],1000)
                else:
                    with self.assertRaises(ValueError):inspect_pcm(path,'这里有一整句中文')

    def test_voice_selects_explicit_chinese_locale(self):
        self.assertEqual(chinese_voice('Eddy'),'Eddy (Chinese (China mainland))')
        self.assertEqual(chinese_voice('Flo'),'Flo (Chinese (China mainland))')

    def setUp(self):
        self.scene = dict(id='test', insert=[dict(text='换个问题')])
        self.stimuli = [dict(role='question', start_ms=0, end_ms=100, start_mono=0),
                        dict(role='interrupt', start_ms=1000, end_ms=2000, start_mono=1)]
        self.server = [dict(kind='device.turn.started', at_ms=2050),
                       dict(kind='turn.understood', at_ms=2100),
                       dict(kind='device.audio', status='started', at_ms=2300, device_vad_end_to_write_ms=400),
                       dict(kind='device.audio', status='finished', at_ms=2900),
                       dict(kind='device.turn.completed', at_ms=3000),
                       dict(kind='device.activity', phase='listening', at_ms=3050),
                       dict(kind='device.capture_ready', at_ms=3090)]
        self.device = [dict(kind='barge.in', host_monotonic=1.2, device_ms=99900),
                       dict(kind='playback.failed', host_monotonic=1.3, device_ms=100010)]

    def test_ack_only_cannot_pass_as_answer(self):
        self.server[2].pop("device_vad_end_to_write_ms")
        self.assertFalse(assess(self.scene,self.server,self.device,self.stimuli)["response_candidate"])

    def test_initial_activation_requires_both_transport_and_microphone(self):
        listening = [{'kind': 'device.activity', 'phase': 'listening'}]
        capture = [{'kind': 'capture.ready'}]
        self.assertFalse(activation_ready(listening, []))
        self.assertFalse(activation_ready([], capture))
        self.assertTrue(activation_ready(listening, capture))

    def test_completed_model_without_finished_audio_or_followup_is_not_success(self):
        rows = [r for r in self.server if r.get('status') != 'finished' and r.get('phase') != 'listening']
        result = assess({'id': 'plain'}, rows, [], self.stimuli[:1])
        self.assertTrue(result['response_candidate'])
        self.assertFalse(result['transport_candidate'])
        self.assertIn('final_playback_not_finished', result['failures'])
        self.assertIn('followup_not_ready_after_playback', result['failures'])

    def test_ack_finish_and_old_listening_cannot_complete_later_answer(self):
        rows = list(self.server)
        rows += [dict(kind='device.audio', status='started', at_ms=3100)]
        result = assess({'id': 'plain'}, rows, [], self.stimuli[:1])
        self.assertFalse(result['transport_candidate'])
        rows += [dict(kind='device.audio', status='finished', at_ms=3200)]
        result = assess({'id': 'plain'}, rows, [], self.stimuli[:1])
        self.assertFalse(result['transport_candidate'])
        rows += [dict(kind='device.activity', phase='listening', at_ms=3300)]
        self.assertFalse(assess({'id':'plain'}, rows, [], self.stimuli[:1])['transport_candidate'])
        rows += [dict(kind='device.capture_ready', at_ms=3350)]
        result = assess({'id': 'plain'}, rows, [], self.stimuli[:1])
        self.assertTrue(result['transport_candidate'])

    def test_touch_during_trial_cannot_pass_automatic_response(self):
        r=assess(self.scene,self.server,self.device+[dict(kind='touch.wake')],self.stimuli)
        self.assertFalse(r['transport_candidate'])
        self.assertIn('manual_touch_during_trial',r['failures'])

    def test_old_completion_cannot_pass_interruption(self):
        old = [dict(kind='turn.understood', at_ms=200),
               dict(kind='device.audio', status='started', at_ms=500),
               dict(kind='device.turn.completed', at_ms=4000)]
        r = assess(self.scene, old, self.device, self.stimuli)
        self.assertFalse(r['transport_candidate'])
        self.assertFalse(r['response_candidate'])

    def test_delayed_old_asr_cannot_become_new_input(self):
        sr = [dict(kind='device.turn.started',at_ms=900)] + self.server[1:]
        self.assertFalse(assess(self.scene,sr,self.device,self.stimuli)['response_candidate'])

    def test_asr_during_player_trailing_silence_is_not_lost(self):
        sr = [dict(kind='device.turn.started',at_ms=1800),dict(kind='turn.understood',at_ms=1900)] + self.server[2:]
        r=assess(self.scene,sr,self.device,self.stimuli)
        self.assertTrue(r['response_candidate'])
        self.assertTrue(r['asr_before_player_exit'])
        self.assertFalse(r['passed'])  # Still requires actual transcript review.

    def test_false_barge_remains_failure_after_recovery(self):
        d = [dict(kind='barge.in', host_monotonic=.8, device_ms=98000)] + self.device
        r = assess(self.scene, self.server, d, self.stimuli)
        self.assertTrue(r['response_candidate'])
        self.assertIn('self_barge_or_preexisting_input', r['failures'])
        self.assertFalse(r['transport_candidate'])

    def test_no_response_is_failure_not_missing_latency(self):
        r = assess(self.scene, [], [], self.stimuli)
        self.assertIn('no_complete_new_response', r['failures'])
        self.assertIn('no_barge_observed', r['failures'])
        self.assertEqual(r['metrics'], {})

    def test_device_clock_is_not_subtracted_from_host_clock(self):
        r = assess(self.scene, self.server, self.device, self.stimuli)
        self.assertEqual(r['metrics']['device_barge_to_playback_end_ms'], 110)
        self.assertEqual(r['metrics']['insert_start_to_barge_receipt_ms'], 200)
        self.assertEqual(r['metrics']['input_end_to_new_audio_receipt_ms'], 300)
        self.assertIsNone(device_delta([dict(kind='barge.in',host_monotonic=1)], 'barge.in', ('playback.done',)))

    def test_semantics_never_pass_from_receipts(self):
        r = assess(self.scene, self.server, self.device, self.stimuli)
        self.assertTrue(r['transport_candidate'])
        self.assertFalse(r['passed'])
        self.assertEqual(r['semantic_review'], 'not_run')

    def test_missed_overlap_is_not_a_successful_test(self):
        r = assess(self.scene, self.server, [], self.stimuli[:1])
        self.assertIn('overlap_precondition_not_reached',r['failures'])
        self.assertFalse(r['transport_candidate'])

    def test_last_of_two_interruptions_must_receive_new_response(self):
        s = self.stimuli + [dict(role='interrupt',start_ms=2500,end_ms=3500,start_mono=2.5)]
        self.assertFalse(assess(self.scene,self.server,self.device,s)['response_candidate'])

    def test_stop_cannot_pass_if_playback_resumes(self):
        sr = [dict(kind='device.audio',status='cancelled',at_ms=1500)] + self.server
        r = assess(dict(self.scene,stop_only=True),sr,self.device,self.stimuli)
        self.assertFalse(r['transport_candidate'])


if __name__ == '__main__':
    unittest.main()
