/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>
#include <stdint.h>

/* Hardware observations only. Presence authorizes candidate retention inside
 * an existing future lease; settling is an additional confirmation condition.
 * Neither observation proves echo cancellation or grants a session. */
typedef struct { int64_t since_us, seen_us; } bot_reference_gate_t;
static inline bool bot_reference_recent(const bot_reference_gate_t *s, int64_t now)
{
    return s->seen_us > 0 && now >= s->seen_us && now - s->seen_us <= 200000;
}
static inline bool bot_reference_settled(const bot_reference_gate_t *s, int64_t now)
{
    return bot_reference_recent(s, now) && s->since_us > 0 && now - s->since_us >= 300000;
}
static inline void bot_reference_observe(bot_reference_gate_t *s, int64_t now,
                                         bool playing, bool timely, bool clipped, uint16_t peak)
{
    if (!playing || !timely || clipped || now <= 0 || now < s->seen_us) {
        *s = (bot_reference_gate_t){0};
        return;
    }
    if (!bot_reference_recent(s, now)) *s = (bot_reference_gate_t){0};
    if (peak >= 32) {
        if (!s->since_us) s->since_us = now;
        s->seen_us = now;
    }
}
