/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>
#include <stdint.h>

static inline bool brain_probe_can_send(bool current, bool connected, int64_t age_us)
{
    return current && connected && age_us>=0 && age_us<150000;
}

/* At the S31's 160-sample feed the queue gets one item every 10 ms,
 * even though a wire packet can hold 320 samples. Leave room for the
 * authorized prefix, one bounded write stall and scheduling jitter. */
enum {
    /* S31 starts TCP retransmission at 1500 ms. Leave one slow-timer
     * interval and 200 ms for the ACK, still checking Stop every poll. */
    BRAIN_PCM_WRITE_MS = 1500 + 500 + 200,
    BRAIN_PCM_POLL_MS = 50,
    BRAIN_PCM_QUEUE_FRAMES = (800 + BRAIN_PCM_WRITE_MS + 200) / 10,
};

static inline int64_t brain_pcm_poll_us(bool current, int64_t remaining_us)
{
    if (!current || remaining_us <= 0) return 0;
    const int64_t poll = BRAIN_PCM_POLL_MS * 1000;
    return remaining_us < poll ? remaining_us : poll;
}

static inline bool brain_capture_drained(bool overflow, unsigned callbacks,
                                         uint32_t snapshot, uint32_t current)
{
    return !overflow && !callbacks && snapshot == current;
}

/* VAD and the secure task share esp_timer. A stalled writer can first
 * observe END after the normal drain window has already elapsed. */
static inline int64_t brain_capture_end_at(int64_t now, int64_t observed, int64_t previous)
{
    if (observed > previous && observed <= now) return observed;
    return previous ? previous : now;
}

/* The AFE can report START 128+128 ms after a resumed syllable. Give
 * energy observed in the ordinary drain window one bounded chance to
 * become a real START. Energy alone never uploads or reopens a turn. */
static inline bool brain_capture_can_seal(int64_t now, int64_t end, int64_t energy)
{
    if (now - end <= 200000) return false;
    return energy <= end || now - energy >= 320000 || now - end >= 520000;
}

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
