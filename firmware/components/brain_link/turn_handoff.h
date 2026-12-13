/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>
#include <stddef.h>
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
    /* A partial record cannot be abandoned in place or replayed. Allow
     * one additional nominal backoff, never a sliding deadline. */
    BRAIN_PCM_PARTIAL_MS = BRAIN_PCM_WRITE_MS + 3000,
    BRAIN_PCM_POLL_MS = 50,
    BRAIN_PCM_QUEUE_FRAMES = (800 + BRAIN_PCM_PARTIAL_MS + 200) / 10,
};

static inline int64_t brain_pcm_remaining_us(size_t sent, int64_t elapsed_us)
{
    int64_t limit = (sent ? BRAIN_PCM_PARTIAL_MS : BRAIN_PCM_WRITE_MS) * 1000LL;
    return elapsed_us < 0 || elapsed_us >= limit ? 0 : limit - elapsed_us;
}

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

/* Negotiated variable-length PCM uses the authenticated TCP end marker.
 * Short packets are terminal. Neither an empty stream nor a missing frame
 * can be reported as a completed utterance. */
static inline bool brain_pcm_frame_fits(bool variable, uint32_t received, uint32_t limit, size_t bytes)
{
    return bytes && bytes <= 640 && !(bytes % 2) && received % 640 == 0 &&
        received <= limit && bytes <= limit - received &&
        (variable || bytes == 640 || bytes == limit - received);
}
static inline bool brain_pcm_complete(bool variable, uint32_t received, uint32_t limit, uint32_t frames)
{
    return received && received <= limit && !(received % 2) && frames == (received+639)/640 &&
        (variable || received == limit);
}

/* A server endpoint is valid only at the live upload frontier. Older
 * suggestions may refer to silence before a resumption or a stalled write. */
static inline bool brain_endpoint_fresh(bool speaking, uint32_t sent, uint32_t observed,
                                       int64_t age_us)
{
    return speaking && observed && observed <= sent && sent - observed <= 4 &&
        age_us >= 0 && age_us < 80000;
}
