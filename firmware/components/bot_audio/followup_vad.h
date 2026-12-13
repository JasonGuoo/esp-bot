/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef enum {
    BOT_PCM_QUIET, BOT_PCM_SOFT, BOT_PCM_LOUD
} bot_pcm_level_t;

static inline bot_pcm_level_t bot_audio_pcm_level(const int16_t *pcm, size_t count)
{
    if (!pcm || !count || count > 4096) return BOT_PCM_QUIET;
    uint64_t squares = 0;
    int64_t sum = 0;
    for (size_t i = 0; i < count; ++i) {
        const int32_t sample = pcm[i];
        sum += sample;
        squares += (uint64_t)((int64_t)sample * sample);
    }
    /* AC energy before AGC. At most 4096 samples, including INT16_MIN.
     * Compare against ceil((32768 * 10^(dBFS/20))^2) for -42 and -48. */
    uint64_t ac = squares * count - (uint64_t)(sum * sum);
    if (ac >= UINT64_C(67749) * count * count) return BOT_PCM_LOUD;
    if (ac >= UINT64_C(17018) * count * count) return BOT_PCM_SOFT;
    return BOT_PCM_QUIET;
}

/* 96 ten-millisecond observations, including a 160 ms suffix. Count
 * actual samples, never time spent waiting on the network or scheduler.
 * AFE may still report speech on amplified room noise. Never let an
 * isolated spike reset a whole second of otherwise quiet input. */
#define BOT_TAIL_BLOCKS 96U
#define BOT_TAIL_RECENT 16U
#define BOT_TAIL_UNIT 160U

typedef struct {
    uint8_t active[BOT_TAIL_BLOCKS];
    unsigned cursor, filled, total, recent;
    size_t partial;
    bool partial_active;
} bot_tail_window_t;

static inline bool bot_audio_tail_quiet(bot_tail_window_t *w, bool speaking,
                                        bot_pcm_level_t level, size_t samples)
{
    if (!speaking) {
        if (w->filled || w->partial) *w = (bot_tail_window_t){0};
        return false;
    }
    while (samples) {
        size_t take = BOT_TAIL_UNIT - w->partial;
        if (take > samples) take = samples;
        w->partial += take;
        samples -= take;
        w->partial_active |= level != BOT_PCM_QUIET;
        if (w->partial < BOT_TAIL_UNIT) break;
        unsigned old = (w->cursor + BOT_TAIL_BLOCKS - BOT_TAIL_RECENT) % BOT_TAIL_BLOCKS;
        w->recent -= w->active[old];
        w->total -= w->active[w->cursor];
        w->active[w->cursor] = w->partial_active;
        w->total += w->partial_active;
        w->recent += w->partial_active;
        w->cursor = (w->cursor + 1) % BOT_TAIL_BLOCKS;
        if (w->filled < BOT_TAIL_BLOCKS) ++w->filled;
        w->partial = 0;
        w->partial_active = false;
    }
    /* At least 90% quiet overall, fewer than 30 ms of soft-or-louder
     * input in the suffix, and no new syllable in the current block. */
    return w->filled == BOT_TAIL_BLOCKS && w->total <= 9 && w->recent < 3 &&
           level == BOT_PCM_QUIET && !w->partial_active;
}

/* At 16 kHz, require 60 ms of energetic input within 160 ms. The S31
 * feeds 10 ms blocks. Larger native feeds still need two distinct blocks.
 * Only the capture worker owns this history. Never retain samples here. */
typedef struct {
    int64_t recent[6];
    int64_t qualified_until_us;
    int64_t raw_until_us;
    bot_tail_window_t tail;
    bool quiet_tail;
    unsigned sustained_samples;
    int64_t soft_until_us, pending_end_us, resume_until_us;
} bot_onset_energy_t;

static inline void bot_audio_observe_loud_block(bot_onset_energy_t *state,
                                                int64_t now, size_t samples)
{
    state->raw_until_us = now + 320000; /* AFE onset + delay + fetch */
    for (size_t i = 5; i > 0; --i) state->recent[i] = state->recent[i - 1];
    state->recent[0] = now;
    for (size_t i = 1; i < 6; ++i) {
        if (!state->recent[i] || now - state->recent[i] > 160000) break;
        if ((i + 1) * samples >= 960) {
            state->qualified_until_us = state->raw_until_us;
            break;
        }
    }
}

static inline bool bot_audio_speech_frame(bool vad_speech, bool onset_energy,
                                          bool require_onset_energy, bool already_speaking,
                                          bool quiet_tail)
{
    if (!vad_speech || !require_onset_energy) return vad_speech;
    return already_speaking ? !quiet_tail : onset_energy;
}

/* Keep the authorized PCM path open during a tentative endpoint. A soft
 * onset needs sustained raw signal AND speech from the delayed AFE. A
 * single impulse can neither re-arm capture nor extend a pending pause. */
static inline void bot_audio_observe_input(bot_onset_energy_t *s, bot_pcm_level_t level,
                                          bool speaking, int64_t now, size_t samples)
{
    s->quiet_tail = bot_audio_tail_quiet(&s->tail, speaking, level, samples);
    if (level == BOT_PCM_LOUD) bot_audio_observe_loud_block(s, now, samples);
    if (level == BOT_PCM_QUIET) s->sustained_samples = 0;
    else if (s->sustained_samples < 1920) s->sustained_samples += samples;
    if (s->sustained_samples >= 1920) s->soft_until_us = now + 320000;
    if (s->sustained_samples >= 800) s->resume_until_us = now + 160000;
}

static inline bool bot_audio_endpoint(bot_onset_energy_t *s, bool vad, bool gate,
                                      bool speaking, int64_t now)
{
    bool onset = now <= s->qualified_until_us || now <= s->soft_until_us;
    bool voice = bot_audio_speech_frame(vad, onset, gate, speaking, s->quiet_tail);
    if (!gate || !speaking || voice) {
        s->pending_end_us = 0;
        return voice;
    }
    if (!s->pending_end_us) s->pending_end_us = now;
    int64_t age = now - s->pending_end_us;
    if (age < 320000 || (age < 520000 && now <= s->resume_until_us)) return true;
    s->pending_end_us = 0;
    s->qualified_until_us = s->soft_until_us = 0;
    return false;
}
