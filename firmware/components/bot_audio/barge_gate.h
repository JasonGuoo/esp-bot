/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct { uint32_t voiced, gap; } bot_barge_gate_t;
typedef struct { uint32_t generation; bool speech, lost; } bot_interrupt_prefix_t;

/* A speech span already in progress when a lease appears, or while capture
 * is unavailable, cannot become a complete question merely by keeping its tail. */
static inline bool bot_interrupt_prefix_step(bot_interrupt_prefix_t *s, uint32_t generation,
                                              bool capture_available, bool speech)
{
    bool changed=s->generation!=generation;
    if (changed) {s->generation=generation;s->lost=s->speech;}
    if (!capture_available && speech) s->lost=true;
    else if (capture_available && speech && !s->speech && !changed) s->lost=false;
    s->speech=speech;
    return s->lost;
}

/* FD residual is attenuated relative to ADC speech. On the S31 comparison,
 * double talk reached -46 dBFS while echo-only output stayed below -50 dBFS.
 * This provisional -48 dBFS boundary requires acoustic acceptance, not just
 * VAD. Permit brief consonants/gaps, never accumulate unrelated noise bursts. */
static inline bool bot_barge_gate_step(bot_barge_gate_t *gate, bool allowed,
                                      bool speech, const int16_t *pcm, size_t count)
{
    if (!allowed || !speech || !pcm || !count || count > 4096) {
        *gate = (bot_barge_gate_t){0};
        return false;
    }
    uint64_t squares = 0;
    for (size_t i=0; i<count; ++i) {
        int64_t sample=pcm[i]; squares+=(uint64_t)(sample*sample);
    }
    if (squares >= UINT64_C(17019)*count) {
        if (gate->voiced < 3200) gate->voiced += (uint32_t)count;
        gate->gap=0;
    } else {
        gate->gap += (uint32_t)count;
        if (gate->gap > 1536) gate->voiced=0; /* 96 ms at 16 kHz */
        if (gate->gap > 1536) gate->gap=1537;
    }
    return gate->voiced >= 3200; /* 200 ms of actual residual speech */
}
