/* Pure production configuration shared by app_main and host tests. */
#pragma once
#include <stdbool.h>
#include "bot_audio.h"
#include "bot_runtime.h"

typedef struct {
    bot_runtime_config_t runtime;
    bot_audio_config_t audio; /* callbacks and context stay unset; app_main attaches them */
} bot_board_config_t;

/* loaded_voice may be NULL (defaults). Applies the post-default overrides of
 * the production board: audio uplink, barge-in from CONFIG_BOT_AUDIO_AEC_BARGE_IN
 * and output volume from the voice settings. */
bot_board_config_t bot_board_config(const bot_voice_settings_t *loaded_voice);

/* Everything bot_audio_session_options_from_state reads, flattened so the
 * decision stays pure. Callers query brain_secure at the call site. */
typedef struct {
    bot_conversation_t conversation;
    bool utterance_active, audio_uplink_permitted, brain_uplink;
    bool link_connected, link_authenticated, link_encrypted;
    bool audio_session_requested, followup_armed;
    bot_activation_t activation;
    bool supplement_turn;
    uint32_t playback_id;
    bool live_turns;
    bool proactive_active;
} bot_audio_session_state_t;

typedef struct {
    bool open;      /* false: close the audio session */
    bot_audio_session_options_t options; /* all false for a speaker-only proactive lease */
} bot_audio_session_plan_t;

bot_audio_session_plan_t bot_audio_session_options_from_state(const bot_audio_session_state_t *state);
