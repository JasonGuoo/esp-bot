/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include "../wake_policy.h"

int main(void)
{
    /* State after one (possibly failed) attempt at epoch 5, mode 1. */
    uint32_t applied_epoch = 5;
    int applied_mode = 1;

    /* A failed attempt is not retried on any later frame. */
    for (int frame = 0; frame < 100; ++frame)
        assert(!bot_audio_policy_retry_due(true, applied_epoch, 5, applied_mode, 1));

    struct { bool loaded; uint32_t gate; int mode; bool due; } rows[] = {
        {true, 6, 1, true},   /* gate epoch changed */
        {true, 5, 2, true},   /* command mode changed */
        {true, 6, 2, true},
        {false, 6, 2, false}, /* no recognizer loaded */
    };
    for (unsigned i = 0; i < sizeof rows / sizeof *rows; ++i)
        assert(bot_audio_policy_retry_due(rows[i].loaded, applied_epoch, rows[i].gate, applied_mode, rows[i].mode) == rows[i].due);

    /* recover_afe() zeroes the stored epoch: next fetch retries once. */
    applied_epoch = 0;
    assert(bot_audio_policy_retry_due(true, applied_epoch, 5, applied_mode, 1));
    applied_epoch = 5;
    assert(!bot_audio_policy_retry_due(true, applied_epoch, 5, applied_mode, 1));
    return 0;
}
