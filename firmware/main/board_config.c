#include "board_config.h"
#include "sdkconfig.h"

bot_board_config_t bot_board_config(const bot_voice_settings_t *loaded_voice)
{
    bot_board_config_t board = { .runtime = bot_runtime_default_config(), .audio = bot_audio_default_config() };
    if (loaded_voice) board.runtime.voice_settings = *loaded_voice;
    board.runtime.automatic_followup = true; /* One wake authorizes a bounded conversation. */
    board.runtime.allow_audio_uplink = true; /* runtime still requires authenticated WSS and explicit activation */
#if CONFIG_BOT_AUDIO_AEC_BARGE_IN
    board.runtime.allow_barge_in = true; /* audio owner still requires live hardware reference gates */
#else
    board.runtime.allow_barge_in = false;
#endif
    board.audio.output_volume = board.runtime.voice_settings.muted ? 0 : board.runtime.voice_settings.volume_percent;
    return board;
}

bot_audio_session_plan_t bot_audio_session_options_from_state(const bot_audio_session_state_t *state)
{
    const bool listening = state->conversation == BOT_CONVERSATION_LISTENING ||
                           state->conversation == BOT_CONVERSATION_WAITING;
    const bool mac_session_possible = state->link_connected && state->link_authenticated && state->link_encrypted;
    const bool waiting_for_reply = state->conversation == BOT_CONVERSATION_SUBMITTED ||
                                   state->conversation == BOT_CONVERSATION_THINKING;
    const bot_audio_session_options_t options = {
        /* After VAD release, drain the existing network queue and retain a
         * bounded same-token onset locally if speech resumes before commit. */
        .deliver_pcm = listening && state->utterance_active && state->audio_uplink_permitted && state->brain_uplink,
        /* No pending network utterance exists when the Mac is offline. Keep
         * local commands enabled without an irrelevant 800 ms overflow limit. */
        .retain_start = listening && state->audio_session_requested && mac_session_possible,
        .require_onset_energy = state->followup_armed ||
            (!state->supplement_turn && (state->activation == BOT_ACTIVATION_WAKE_WORD ||
                                         state->activation == BOT_ACTIVATION_TOUCH)),
        .local_commands = listening && state->audio_session_requested,
        .allow_wait_supplement = state->live_turns && waiting_for_reply,
        .stop_only = state->audio_session_requested && !state->playback_id && waiting_for_reply,
    };
    /* An unprompted line (§12.2) gets a speaker-only lease: same token for
     * playback, but retain_start/deliver_pcm/local_commands all false, so
     * bot_audio runs no session capture, VAD or PCM delivery for it. */
    const bool proactive = state->proactive_active && !state->audio_session_requested;
    bot_audio_session_plan_t plan = { .open = state->audio_session_requested || proactive };
    if (plan.open && !proactive) plan.options = options;
    return plan;
}
