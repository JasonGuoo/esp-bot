/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include "../playback_wait.h"

int main(void)
{
    /* S31 follow-up: ready at 43988 ms, received on Mac at 46360 ms.
     * No PCM can be sent before that. Allow another 50 ms for delivery. */
    assert(!bot_playback_starved(true, false, (46360 - 43988 + 50) * 1000));
    assert(!bot_playback_starved(true, false, 3000000));
    assert(bot_playback_starved(true, false, 3000001));
    for (int remote = 0; remote <= 1; ++remote) {
        for (int started = 0; started <= 1; ++started) {
            assert(!bot_playback_starved(remote, started, 0));
            assert(!bot_playback_starved(remote, started, 2000000));
            if (!remote || started)
                assert(bot_playback_starved(remote, started, 2000001));
        }
    }
    return 0;
}
