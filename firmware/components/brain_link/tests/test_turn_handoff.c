/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include "../turn_handoff.h"
int main(void)
{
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
    return 0;
}
