/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include "../barge_gate.h"
#include "../reference_gate.h"
#include "../incomplete_input.h"
static void incomplete_retry(void)
{
    bot_incomplete_input_t s={0};
    assert(!bot_incomplete_input_step(&s,1,true,true,true,512));
    bot_incomplete_input_latch(&s);
    int64_t now=1000;
    /* New tokens and reset VAD's initial silence do not authorize the tail. */
    for(unsigned i=0;i<100;i++,now+=32000)
        assert(bot_incomplete_input_step(&s,now,true,false,true,512));
    for(unsigned i=0;i<100;i++,now+=32000)
        assert(bot_incomplete_input_step(&s,now,false,false,false,512));
    for(unsigned i=0;i<8;i++,now+=32000)
        assert(bot_incomplete_input_step(&s,now,true,false,false,512));
    assert(bot_incomplete_input_step(&s,now,true,true,false,512));now+=32000;
    assert(s.quiet_samples==0); /* short pause inside the same sentence */
    for(unsigned i=0;i<9;i++,now+=32000)
        assert(bot_incomplete_input_step(&s,now,true,false,false,512));
    now+=1000000; /* a stalled pipeline is not observed silence */
    assert(bot_incomplete_input_step(&s,now,true,false,false,512));
    assert(s.quiet_samples==512);now+=32000;
    assert(bot_incomplete_input_step(&s,now,true,false,false,0));now+=32000;
    assert(s.quiet_samples==0);
    for(unsigned i=0;i<9;i++,now+=32000)
        assert(bot_incomplete_input_step(&s,now,true,false,false,512));
    assert(!bot_incomplete_input_step(&s,now,true,false,false,512));
    assert(!bot_incomplete_input_step(&s,now+32000,true,true,true,512));
    bot_incomplete_input_latch(&s);
    assert(bot_incomplete_input_step(&s,now,true,false,false,4097));
    assert(s.quiet_samples==0);
}
static void reference_onset(void)
{
    bot_reference_gate_t reference={0};
    bot_interrupt_prefix_t prefix={0};
    assert(!bot_interrupt_prefix_step(&prefix,1,false,false));
    bot_reference_observe(&reference,1000,true,true,false,200);
    assert(bot_reference_recent(&reference,1000));
    assert(!bot_reference_settled(&reference,1000));
    /* User speaks before the 300 ms confirmation gate. Capture already has
     * its future lease and a healthy reference: keep the complete onset. */
    bot_reference_observe(&reference,101000,true,true,false,200);
    assert(!bot_interrupt_prefix_step(&prefix,1,bot_reference_recent(&reference,101000),true));
    assert(!bot_reference_settled(&reference,101000));
    bot_reference_observe(&reference,201000,true,true,false,200);
    bot_reference_observe(&reference,301000,true,true,false,200);
    assert(bot_reference_settled(&reference,301000));
    assert(!bot_interrupt_prefix_step(&prefix,1,bot_reference_recent(&reference,301000),true));
    /* Clipping cannot be hidden by the fresh timestamp of an older frame. */
    bot_reference_observe(&reference,302000,true,true,true,32767);
    assert(!bot_reference_recent(&reference,302000));
    assert(bot_interrupt_prefix_step(&prefix,1,false,true));
    bot_reference_observe(&reference,303000,true,true,false,200);
    assert(!bot_reference_settled(&reference,303000));
    assert(bot_interrupt_prefix_step(&prefix,1,true,true));
    assert(!bot_reference_recent(&reference,503001));
    bot_reference_observe(&reference,503001,true,true,false,200);
    assert(!bot_reference_settled(&reference,503001));
    bot_reference_observe(&reference,504000,true,false,false,200);
    assert(!bot_reference_recent(&reference,504000));
    bot_reference_observe(&reference,505000,true,true,false,200);
    bot_reference_observe(&reference,506000,false,true,false,200);
    assert(!bot_reference_recent(&reference,506000));
    bot_reference_observe(&reference,507000,true,true,false,31);
    assert(!bot_reference_recent(&reference,507000));
    bot_reference_observe(&reference,508000,true,true,false,32);
    assert(bot_reference_recent(&reference,708000));
    bot_reference_observe(&reference,507999,true,true,false,200);
    assert(!bot_reference_recent(&reference,508000));
}
int main(void)
{
    bot_speech_probe_t p={.id=7,.playback=42,.generation=3,.onset=1000,.sent=910000};
    assert(!bot_probe_approved(p,0,42,3,1000,930000,true));
    assert(!bot_probe_approved(p,6,42,3,1000,930000,true));
    assert(!bot_probe_approved(p,7,43,3,1000,930000,true));
    assert(!bot_probe_approved(p,7,42,4,1000,930000,true));
    assert(!bot_probe_approved(p,7,42,3,2000,930000,true));
    assert(!bot_probe_approved(p,7,42,3,1000,930000,false));
    assert(!bot_probe_approved(p,7,42,3,1000,1710000,true));
    assert(bot_probe_approved(p,7,42,3,1000,1709999,true));
    reference_onset();
    incomplete_retry();
    bot_interrupt_prefix_t prefix={0};
    assert(bot_interrupt_prefix_step(&prefix,0,false,true));
    assert(bot_interrupt_prefix_step(&prefix,1,true,true)); /* lease arrived mid-question */
    assert(bot_interrupt_prefix_step(&prefix,1,true,false));
    assert(!bot_interrupt_prefix_step(&prefix,1,true,true)); /* fresh complete onset */
    assert(bot_interrupt_prefix_step(&prefix,1,false,true)); /* lost capture mid-span */
    assert(bot_interrupt_prefix_step(&prefix,1,true,true));
    assert(bot_interrupt_prefix_step(&prefix,2,true,true)); /* segment/lease changed */
    assert(bot_interrupt_prefix_step(&prefix,2,true,false));
    assert(!bot_interrupt_prefix_step(&prefix,2,true,true));
    bot_probe_window_t window={0};
    /* S31: 28 valid frames just before the short segment finished. Do not
     * require a 29th frame or strong energy on the last syllable. */
    assert(!bot_probe_ready(&window,true,1000,865000,27*512,true,false));
    assert(bot_probe_ready(&window,true,1000,897000,28*512,true,false));
    assert(!bot_probe_ready(&window,true,2000000,2512000,8192,true,true));
    assert(bot_probe_ready(&window,true,2000000,2544000,8192,false,false));
    assert(!bot_probe_ready(&window,true,3000000,3544000,8192,false,false));
    assert(!bot_probe_ready(&window,true,3000000,3750000,7999,false,true));
    assert(!bot_probe_ready(&window,false,3000000,3800000,14336,true,true));
    assert(!bot_probe_ready(&window,true,3000000,3900000,8192,false,false));
    assert(!bot_probe_ready(&window,true,3000000,4200001,14336,true,true));
    assert(!bot_probe_ready(&window,true,3000000,4200000,19201,true,true));
    bot_barge_gate_t gate={0};
    int16_t speech[512],echo[512],low[512];
    for(unsigned i=0;i<512;i++){speech[i]=i%2?165:-165;echo[i]=i%2?90:-90;low[i]=130;}
    for(unsigned i=0;i<10000;i++)assert(!bot_barge_gate_step(&gate,true,true,echo,512));
    assert(!gate.voiced);
    for(unsigned i=0;i<6;i++)assert(!bot_barge_gate_step(&gate,true,true,speech,512));
    assert(!bot_barge_gate_step(&gate,true,true,low,512));
    assert(bot_barge_gate_step(&gate,true,true,speech,512));
    assert(!bot_barge_gate_step(&gate,false,true,speech,512));
    assert(!gate.voiced);
    for(unsigned burst=0;burst<20;burst++){
        for(unsigned i=0;i<3;i++)assert(!bot_barge_gate_step(&gate,true,true,speech,512));
        for(unsigned i=0;i<4;i++)assert(!bot_barge_gate_step(&gate,true,true,echo,512));
    }
    assert(!bot_barge_gate_step(&gate,true,false,speech,512));
    assert(!bot_barge_gate_step(&gate,true,true,NULL,512));
    assert(!bot_barge_gate_step(&gate,true,true,speech,4097));
    return 0;
}
