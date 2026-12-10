/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Quarantine a known incomplete utterance across token/AFE resets. A retry
 * token alone cannot turn its suffix into a new question. Count observed quiet
 * samples, never time spent stalled or resetting the audio pipeline. */
typedef struct { bool blocked; size_t quiet_samples; int64_t last_us; } bot_incomplete_input_t;
static inline void bot_incomplete_input_latch(bot_incomplete_input_t *s)
{
    *s=(bot_incomplete_input_t){.blocked=true};
}
static inline bool bot_incomplete_input_step(bot_incomplete_input_t *s, int64_t now,
                                             bool fresh, bool vad_speech, bool raw_speech,
                                             size_t samples)
{
    if (!s->blocked) return false;
    if (!fresh || vad_speech || raw_speech || !samples || samples>4096 || now<=0) {
        s->quiet_samples=0;s->last_us=0;return true;
    }
    if (s->last_us && (now<=s->last_us || now-s->last_us>96000)) s->quiet_samples=0;
    s->last_us=now;
    s->quiet_samples+=samples;
    if (s->quiet_samples>=4800) *s=(bot_incomplete_input_t){0}; /* 300 ms at 16 kHz */
    return s->blocked;
}
