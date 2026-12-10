import unittest
from device_log_check import assess_boot


class DeviceLogCheckTests(unittest.TestCase):
    def fixture(self):
        return """I (2335) Boot reset_reason=1
I (4000) PIE capture stack=0x2f040100 core=1
I (4100) PIE vision stack=0x2f044100 core=1
I (4500) AFE Pipeline: |AEC(FD_LOW_COST, NLP_AGGR)|
I (5000) audio aec=1
I (4400) AFE format: feed=512/4 channels fetch=512/1 channels rate=16000
I (5000) audio_capture=30 afe_frames=30
I (5000) vision=capturing frames=1
I (65000) audio_capture=1900 afe_frames=1900
I (65000) vision=capturing frames=500
"""
    def test_real_crash_stack_cannot_pass_even_with_aec_running(self):
        log=self.fixture().replace('0x2f044100','0x2e001f60')
        result=assess_boot(log+"Guru Meditation Error: Core 1 panic'ed (Load access fault).")
        self.assertFalse(result['passed'])
        self.assertIn('vision_stack_not_internal_dma_ram',result['errors'])
        self.assertIn('device_crashed',result['errors'])

    def test_requires_both_progress_lanes_and_sufficient_observation(self):
        self.assertTrue(assess_boot(self.fixture())['passed'])
        self.assertFalse(assess_boot(self.fixture().replace('afe_frames=1900','afe_frames=400'))['passed'])
        agc=self.fixture().replace('feed=512/4','feed=160/1').replace('audio_capture=30','audio_capture=96').replace('audio_capture=1900','audio_capture=6080')
        self.assertTrue(assess_boot(agc,require_aec=False)['passed'])
        self.assertFalse(assess_boot(self.fixture().replace('core=1','core=0'))['passed'])
        self.assertFalse(assess_boot(self.fixture().replace('FD_LOW_COST, NLP_AGGR','SR_LOW_COST, NLP_OFF'))['passed'])
        self.assertFalse(assess_boot(self.fixture().replace('65000','5500'))['passed'])
        self.assertFalse(assess_boot(self.fixture().replace('afe_frames=1900','afe_frames=30'))['passed'])
        self.assertFalse(assess_boot(self.fixture().replace('frames=500','frames=1'))['passed'])
        self.assertFalse(assess_boot(self.fixture()+'I (2000) Boot reset_reason=4')['passed'])

    def test_rejects_observed_fd_constant_output_counterexample(self):
        corrupt=("I (70000) audio_capture=3795 means=(64,63)\n"
                 "I (70000) keyword runs=3794 dbfs=-3.6 input_peak=32085\n")*3
        result=assess_boot(self.fixture()+corrupt)
        self.assertIn('afe_saturated_while_raw_input_quiet',result['errors'])
        self.assertTrue(assess_boot(self.fixture()+corrupt.replace('dbfs=-3.6','dbfs=-52.0'))['passed'])
