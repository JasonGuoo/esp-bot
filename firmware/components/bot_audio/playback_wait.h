/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>
#include <stdint.h>

/* Only a remote first frame needs a ready -> Mac -> PCM round trip.
 * This budget never changes the 20 ms queue poll or grants progress. */
static inline bool bot_playback_starved(bool remote, bool started, int64_t idle_us)
{
    return idle_us > (remote && !started ? INT64_C(3000000) : INT64_C(2000000));
}
