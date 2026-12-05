/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include "../wake_policy.h"

#define MS 1000

static bot_audio_wake_inputs_t base(void)
{
    /* Playback ended at t=10 s; 800 ms tail; 2000 ms debounce; last wake long ago. */
    return (bot_audio_wake_inputs_t){
        .now_us = 20000 * MS, .echo_tail_until_us = 10800 * MS, .last_wake_us = 0,
        .wake_debounce_ms = 2000, .detection_gate_epoch = 3, .current_gate_epoch = 3,
        .run = true, .capture_good = true, .wake_ready = true};
}

int main(void)
{
    struct { const char *name; int64_t now_ms; int64_t last_wake_ms; bot_audio_wake_reject_t want; } rows[] = {
        {"inside tail", 10500, 0, BOT_AUDIO_WAKE_REJECT_ECHO_TAIL},
        {"after tail, inside debounce", 11000, 9500, BOT_AUDIO_WAKE_REJECT_DEBOUNCE},
        {"after tail and debounce", 12000, 9500, BOT_AUDIO_WAKE_ELIGIBLE},
        {"exact tail end", 10800, 0, BOT_AUDIO_WAKE_ELIGIBLE},
        {"exact debounce end", 11500, 9500, BOT_AUDIO_WAKE_ELIGIBLE},
    };
    for (unsigned i = 0; i < sizeof rows / sizeof *rows; ++i) {
        bot_audio_wake_inputs_t in = base();
        in.now_us = rows[i].now_ms * MS;
        in.last_wake_us = rows[i].last_wake_ms * MS;
        assert(bot_audio_wake_eligible(&in) == rows[i].want);
    }

    bot_audio_wake_inputs_t in = base();
    in.playback_requested = true; assert(bot_audio_wake_eligible(&in) == BOT_AUDIO_WAKE_REJECT_PLAYBACK);
    in = base(); in.echo_reset_pending = true; assert(bot_audio_wake_eligible(&in) == BOT_AUDIO_WAKE_REJECT_AFE_FENCE);
    in = base(); in.echo_discard_frames = 2; assert(bot_audio_wake_eligible(&in) == BOT_AUDIO_WAKE_REJECT_AFE_FENCE);
    in = base(); in.run = false; assert(bot_audio_wake_eligible(&in) == BOT_AUDIO_WAKE_REJECT_NOT_READY);
    in = base(); in.capture_good = false; assert(bot_audio_wake_eligible(&in) == BOT_AUDIO_WAKE_REJECT_NOT_READY);
    in = base(); in.wake_ready = false; assert(bot_audio_wake_eligible(&in) == BOT_AUDIO_WAKE_REJECT_NOT_READY);
    in = base(); in.current_gate_epoch = 4; assert(bot_audio_wake_eligible(&in) == BOT_AUDIO_WAKE_REJECT_GATE_EPOCH);
    in = base(); assert(bot_audio_wake_eligible(&in) == BOT_AUDIO_WAKE_ELIGIBLE);
    return 0;
}
