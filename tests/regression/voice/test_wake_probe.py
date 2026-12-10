import unittest
from wake_probe import assess, matrix


class WakeProbeTests(unittest.TestCase):
    def setUp(self):
        self.scene=matrix()[0]
        self.rows=[dict(kind='event',event=dict(kind='wake.detected')),
                   dict(kind='serial.log',detail='mode=engaged conversation=listening'),
                   dict(kind='serial.log',detail='keyword runs=10'),
                   dict(kind='serial.log',detail='keyword runs=20')]

    def test_keyword_and_runtime_are_both_required(self):
        self.assertEqual(assess(self.scene,self.rows,True)['result'],'pass')
        self.assertEqual(assess(self.scene,self.rows[1:],True)['result'],'fail')
        self.assertEqual(assess(self.scene,[self.rows[0]],True)['result'],'fail')

    def test_manual_wake_never_counts_as_voice_success(self):
        rows=self.rows+[dict(kind='test.action',action=dict(cmd='wake'))]
        self.assertEqual(assess(self.scene,rows,True)['result'],'not_run')
        physical=self.rows+[dict(kind='event',event=dict(kind='touch.wake'))]
        self.assertEqual(assess(self.scene,physical,True)['result'],'not_run')

    def test_missing_passive_state_is_not_run(self):
        self.assertEqual(assess(self.scene,self.rows,False)['result'],'not_run')

    def test_negative_requires_inference_and_no_activation(self):
        scene=dict(self.scene,expected=False)
        self.assertEqual(assess(scene,self.rows[2:],True)['result'],'pass')
        self.assertEqual(assess(scene,[],True)['result'],'fail')
        self.assertEqual(assess(scene,self.rows,True)['result'],'fail')
