/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>

/* A terminal playback receipt releases the DAC, not necessarily the Mac's
 * foreground producer. Keep cancellation sticky across a fast input retry. */
static inline bool brain_handoff_receipt(bool pending_cancel, bool current, bool finished)
{
    return pending_cancel || (current && !finished);
}
static inline bool brain_handoff_needs_cancel(bool wait_next, bool followup_armed,
                                               bool pending_cancel)
{
    return !wait_next || !followup_armed || pending_cancel;
}
