/* SPDX-License-Identifier: MIT */
#pragma once
#include <stdbool.h>
#include <stdint.h>

typedef enum {
    BOT_AUDIO_WAKE_ELIGIBLE = 0,
    BOT_AUDIO_WAKE_REJECT_NOT_READY,   /* not running, capture unhealthy or recognizer not READY */
    BOT_AUDIO_WAKE_REJECT_GATE_EPOCH,  /* permission gate changed during inference */
    BOT_AUDIO_WAKE_REJECT_PLAYBACK,    /* speaker playback requested */
    BOT_AUDIO_WAKE_REJECT_ECHO_TAIL,   /* inside the post-playback tail */
    BOT_AUDIO_WAKE_REJECT_AFE_FENCE,   /* AFE reset or RX discard frames pending */
    BOT_AUDIO_WAKE_REJECT_DEBOUNCE,    /* audio-layer wake debounce still running */
} bot_audio_wake_reject_t;

typedef struct {
    int64_t now_us, echo_tail_until_us, last_wake_us;
    uint32_t wake_debounce_ms;
    uint32_t echo_discard_frames;
    uint32_t detection_gate_epoch, current_gate_epoch;
    bool run, capture_good, wake_ready, playback_requested, echo_reset_pending;
} bot_audio_wake_inputs_t;

/* Playback/tail/fence part of the wake decision. */
static inline bot_audio_wake_reject_t bot_audio_echo_reject_reason(
    bool playback_requested, int64_t now_us, int64_t echo_tail_until_us,
    bool echo_reset_pending, uint32_t echo_discard_frames)
{
    if (playback_requested) return BOT_AUDIO_WAKE_REJECT_PLAYBACK;
    if (now_us < echo_tail_until_us) return BOT_AUDIO_WAKE_REJECT_ECHO_TAIL;
    if (echo_reset_pending || echo_discard_frames != 0) return BOT_AUDIO_WAKE_REJECT_AFE_FENCE;
    return BOT_AUDIO_WAKE_ELIGIBLE;
}

static inline bot_audio_wake_reject_t bot_audio_wake_eligible(const bot_audio_wake_inputs_t *in)
{
    if (!in->run || !in->capture_good || !in->wake_ready) return BOT_AUDIO_WAKE_REJECT_NOT_READY;
    if (in->detection_gate_epoch != in->current_gate_epoch) return BOT_AUDIO_WAKE_REJECT_GATE_EPOCH;
    bot_audio_wake_reject_t echo = bot_audio_echo_reject_reason(
        in->playback_requested, in->now_us, in->echo_tail_until_us,
        in->echo_reset_pending, in->echo_discard_frames);
    if (echo != BOT_AUDIO_WAKE_ELIGIBLE) return echo;
    if (in->last_wake_us && in->now_us - in->last_wake_us < (int64_t)in->wake_debounce_ms * 1000)
        return BOT_AUDIO_WAKE_REJECT_DEBOUNCE;
    return BOT_AUDIO_WAKE_ELIGIBLE;
}

/* The MultiNet policy is re-applied only when the gate epoch or command mode
 * differs from the last attempt, even if that attempt failed: no per-frame
 * retry and no time-based backoff exist today (the design's "bounded backoff"
 * is not implemented). recover_afe() zeroes the stored epoch, which makes the
 * next fetch due again. */
static inline bool bot_audio_policy_retry_due(bool keyword_loaded, uint32_t applied_epoch,
                                              uint32_t gate_epoch, int applied_mode, int wanted_mode)
{
    return keyword_loaded && (applied_epoch != gate_epoch || applied_mode != wanted_mode);
}
