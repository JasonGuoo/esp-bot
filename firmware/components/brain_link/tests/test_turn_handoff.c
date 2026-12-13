/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include "../turn_handoff.h"
int main(void)
{
    assert(brain_probe_can_send(true,true,149999));
    assert(!brain_probe_can_send(true,true,150000));
    assert(!brain_probe_can_send(true,true,-1));
    assert(!brain_probe_can_send(false,true,500));
    assert(!brain_probe_can_send(true,false,500));
    /* Replay up to four authorized 10 ms frames per capture. The first
     * send stalls for its entire budget. No network service in this trace. */
    unsigned buffered=80, queued=0;
    for (unsigned ms=0;ms<BRAIN_PCM_PARTIAL_MS;ms+=10) {
        unsigned replay=buffered<4?buffered:4;
        buffered-=replay;
        queued+=replay;
        if (buffered) ++buffered; else ++queued;
        assert(queued<=BRAIN_PCM_QUEUE_FRAMES);
        if (ms==240) assert(queued>96); /* previous queue already full */
        if (ms==1800) assert(queued>256);
    }
    assert(!buffered && queued==600);
    /* S31 wrote 105 of 377 bytes, then EAGAIN for 43 polls. No restart,
     * no renewed budget for each additional byte, and Stop remains live. */
    assert(brain_pcm_remaining_us(0,2200000)==0);
    assert(brain_pcm_remaining_us(105,2200000)==3000000);
    assert(brain_pcm_poll_us(true,brain_pcm_remaining_us(105,2200000))==50000);
    assert(brain_pcm_poll_us(false,brain_pcm_remaining_us(105,2200000))==0);
    assert(brain_pcm_remaining_us(376,5199999)==1);
    assert(brain_pcm_remaining_us(376,5200000)==0);
    const int64_t budget=BRAIN_PCM_WRITE_MS*1000;
    assert(brain_pcm_poll_us(true,budget-1500000)==50000);
    assert(brain_pcm_poll_us(false,budget-1500000)==0);
    assert(brain_pcm_poll_us(true,budget-2199999)==1);
    assert(brain_pcm_poll_us(true,budget-2200000)==0);
    assert(brain_pcm_poll_us(true,-1)==0);
    assert(!brain_capture_drained(true,0,7,7));
    assert(!brain_capture_drained(false,1,7,7));
    assert(!brain_capture_drained(false,0,7,8));
    assert(brain_capture_drained(false,0,8,8));
    const int64_t end = 1000000;
    /* A TCP write hid END for 430 ms. Do not restart the 200 ms timer,
     * but still wait for a possible resumed syllable in the last 10 ms. */
    const int64_t delayed = end + 430000;
    int64_t anchor = brain_capture_end_at(delayed,end,0);
    assert(anchor==end && brain_capture_can_seal(delayed,anchor,0));
    assert(!brain_capture_can_seal(delayed,anchor,end+190000));
    assert(brain_capture_end_at(delayed,end-1,anchor)==end);
    assert(brain_capture_end_at(delayed,delayed-1,anchor)==delayed-1);
    assert(brain_capture_end_at(delayed,0,0)==delayed);
    assert(brain_capture_end_at(delayed,delayed+1,0)==delayed);
    assert(brain_capture_end_at(delayed+1000,0,delayed)==delayed);
    assert(!brain_capture_can_seal(end+200000,end,0));
    assert(brain_capture_can_seal(end+200001,end,0));
    assert(brain_capture_can_seal(end+210000,end,end-5000));
    assert(!brain_capture_can_seal(end+210000,end,end+190000));
    assert(!brain_capture_can_seal(end+509999,end,end+190000));
    assert(brain_capture_can_seal(end+510000,end,end+190000));
    assert(brain_capture_can_seal(end+520000,end,end+519000));
    bool pending=false;
    /* Normal completion can use the prepared next turn without cancellation. */
    pending=brain_handoff_receipt(pending,true,true);
    assert(!brain_handoff_needs_cancel(true,true,pending));
    /* Physical counterexample: barge -> cancelled receipt -> prefix failure
     * -> runtime prepares a retry before the transport sees the new token. */
    pending=brain_handoff_receipt(pending,true,false);
    assert(brain_handoff_needs_cancel(true,true,pending));
    /* Neither a delayed success nor a stale terminal clears this obligation. */
    pending=brain_handoff_receipt(pending,true,true);
    pending=brain_handoff_receipt(pending,false,true);
    assert(brain_handoff_needs_cancel(true,true,pending));
    /* A failed send does not consume it. The caller clears only after send. */
    assert(brain_handoff_needs_cancel(true,true,pending));
    pending=false;
    assert(!brain_handoff_needs_cancel(true,true,pending));
    pending=brain_handoff_receipt(pending,false,false);
    assert(!pending); /* old playback failure cannot poison the current lease */
    assert(brain_handoff_needs_cancel(false,true,pending));
    assert(brain_handoff_needs_cancel(true,false,pending));
    assert(brain_pcm_frame_fits(true,640,3840000,2));
    assert(!brain_pcm_frame_fits(false,640,3840000,2));
    assert(!brain_pcm_frame_fits(true,642,3840000,640));
    assert(!brain_pcm_complete(true,0,3840000,0));
    assert(!brain_pcm_complete(true,642,3840000,1));
    assert(brain_pcm_complete(true,642,3840000,2));
    assert(!brain_pcm_complete(false,642,3840000,2));
    assert(brain_endpoint_fresh(true,200,196,79000));
    assert(!brain_endpoint_fresh(true,200,195,1000));
    assert(!brain_endpoint_fresh(true,200,200,80000));
    assert(!brain_endpoint_fresh(true,200,201,1000));
    assert(!brain_endpoint_fresh(false,200,200,1000));
    return 0;
}
