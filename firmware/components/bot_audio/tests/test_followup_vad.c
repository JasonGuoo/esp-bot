/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include "../followup_vad.h"

static bool loud_block(const int16_t *pcm, size_t count)
{
    return bot_audio_pcm_level(pcm, count) == BOT_PCM_LOUD;
}

int main(void)
{
    /* An explicit supplement still uses the original VAD. */
    assert(bot_audio_speech_frame(true, false, false, false, 0));
    assert(!bot_audio_speech_frame(false, true, false, false, 0));

    /* Post-AGC VAD may classify amplified room noise as speech. Authorization
     * uses the actual ADC energy; exact integer boundary and full-scale input
     * remain safe for either native feed size. */
    const int16_t quiet[] = {100, -100, 100, -100};
    const int16_t below[] = {260, -260};
    const int16_t above[] = {261, -261};
    const int16_t loud[] = {INT16_MIN, INT16_MAX};
    const int16_t offset[] = {900, 950, 925, 945};
    assert(!loud_block(offset, 4));
    assert(!loud_block(NULL, 4));
    assert(!loud_block(above, 0));
    assert(!loud_block(above, 4097));
    assert(!loud_block(quiet, 4));
    assert(!loud_block(below, 2));
    assert(loud_block(above, 2));
    assert(loud_block(loud, 2));

    /* A single click used to buy 320 ms of permission for noisy VAD.
     * A later isolated click must not combine with the first one. */
    bot_onset_energy_t onset = {0};
    bot_audio_observe_loud_block(&onset, 10000, 160);
    assert(onset.raw_until_us == 330000 && !onset.qualified_until_us);
    for (int i = 0; i < 5; ++i)
        bot_audio_observe_loud_block(&onset, 190000 + i * 10000, 160);
    assert(!onset.qualified_until_us);
    bot_audio_observe_loud_block(&onset, 350000, 160);
    assert(onset.qualified_until_us == 670000);
    bot_audio_observe_loud_block(&onset, 680000, 160);
    assert(!bot_audio_speech_frame(true, 680000 <= onset.qualified_until_us, true, false, 0));
    onset = (bot_onset_energy_t){0};
    bot_audio_observe_loud_block(&onset, 690000, 512);
    assert(!onset.qualified_until_us);
    bot_audio_observe_loud_block(&onset, 722000, 512);
    assert(onset.qualified_until_us == 1042000);

    /* Immediately after a spoken wake, AGC can make room noise look like an
     * utterance. Leave that wake available for the user's real question. */
    assert(!bot_audio_speech_frame(true, loud_block(quiet, 4), true, false, 0));
    assert(!bot_audio_speech_frame(true, loud_block(below, 2), true, false, 0));
    assert(bot_audio_speech_frame(true, loud_block(above, 2), true, false, 0));

    /* The same gate protects a compatibility follow-up. Once speech starts,
     * preserve a soft suffix and the original VAD end timing. */
    bool speaking = false;
    assert(!bot_audio_speech_frame(true, false, true, speaking, 0));
    assert(!bot_audio_speech_frame(false, true, true, speaking, 0));
    speaking = bot_audio_speech_frame(true, true, true, speaking, 0);
    assert(speaking);
    speaking = bot_audio_speech_frame(true, false, true, speaking, 0);
    assert(speaking);
    speaking = bot_audio_speech_frame(false, true, true, speaking, 0);
    assert(!speaking);
    assert(!bot_audio_speech_frame(true, false, true, speaking, 0));
    /* Real question ended, but VAD stayed high for another 4.2 s.
     * A 550 ms pause and a soft tail must not force a premature END. */
    const int16_t soft[] = {131, -131};
    const int16_t low[] = {130, -130};
    assert(bot_audio_pcm_level(soft, 2) == BOT_PCM_SOFT);
    assert(bot_audio_pcm_level(low, 2) == BOT_PCM_QUIET);
    bot_tail_window_t w = {0};
    for (int i = 0; i < 55; ++i)
        assert(!bot_audio_tail_quiet(&w, true, BOT_PCM_QUIET, 160));
    for (int i = 0; i < 41; ++i)
        assert(!bot_audio_tail_quiet(&w, true, BOT_PCM_SOFT, 160));
    /* A soft tail remains protected even with a mostly silent window. */
    for (int i = 0; i < 93; ++i)
        bot_audio_tail_quiet(&w, true, BOT_PCM_QUIET, 160);
    for (int i = 0; i < 3; ++i)
        assert(!bot_audio_tail_quiet(&w, true, BOT_PCM_SOFT, 160));
    assert(!bot_audio_tail_quiet(&w, true, BOT_PCM_QUIET, 160));
    assert(w.total == 3 && w.recent == 3);
    assert(!bot_audio_tail_quiet(&w, false, BOT_PCM_QUIET, 160));
    assert(!w.total && !w.filled && !w.recent);
    /* Isolated 10 ms noise every 120 ms previously prevented END forever. */
    for (int i = 0; i < 420; ++i) {
        bool spike = i % 12 == 0;
        bool quiet_tail = bot_audio_tail_quiet(&w, true, spike ? BOT_PCM_LOUD : BOT_PCM_QUIET, 160);
        assert(quiet_tail == (i >= 95 && !spike));
        assert(bot_audio_speech_frame(true, false, true, true, quiet_tail) == !quiet_tail);
    }
    assert(bot_audio_speech_frame(true, false, false, true, true)); /* supplement */
    assert(!bot_audio_speech_frame(true, false, true, false, true)); /* no reopen */
    w = (bot_tail_window_t){0};
    for (int i = 1; i <= 30; ++i)
        assert(bot_audio_tail_quiet(&w, true, BOT_PCM_QUIET, 512) == (i == 30));
    assert(!bot_audio_tail_quiet(&w, true, BOT_PCM_SOFT, 80));
    assert(!bot_audio_tail_quiet(&w, false, BOT_PCM_QUIET, 80));
    assert(!w.partial && !w.partial_active);
    /* S31 incident: 400 ms voice, 900 ms low level, then a soft
     * continuation. The AFE stays high through the entire pause. */
    for (int scenario = 0; scenario < 5; ++scenario) {
        bot_onset_energy_t gate = {0};
        bool active = false;
        int edges = 0, ends = 0;
        for (int ms = 10; ms <= 2400; ms += 10) {
            int amplitude = ms <= 400 ? 300 : (ms > 1300 && ms <= 1800 ? 200 : 100);
            if (scenario == 1) amplitude = ms <= 500 ? 200 : 100;
            if (scenario == 2) amplitude = ms % 120 == 0 ? 400 : 100;
            int16_t samples[] = {amplitude, -amplitude};
            bot_pcm_level_t level = bot_audio_pcm_level(samples, 2);
            int64_t now = ms * 1000;
            bot_audio_observe_input(&gate, level, active, now, 160);
            if (ms % 30) continue;
            bool vad = scenario != 3 && !(scenario == 4 && ms >= 1050 && ms < 1410);
            bool next = bot_audio_endpoint(&gate, vad, true, active, now);
            edges += next && !active;
            ends += !next && active;
            active = next;
            if (scenario == 0 && ms >= 300 && ms <= 1800) assert(active);
            if (scenario == 4 && ms == 1500) assert(active);
        }
        if (scenario == 2 || scenario == 3) assert(!edges);
        else assert(edges == 1);
        if (scenario == 1) assert(ends == 1);
    }
    return 0;
}
