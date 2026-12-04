/* Driver-free Kconfig defaults, kept out of bot_audio.c so host tests can lock them. */
#include "bot_audio.h"
#include "sdkconfig.h"

bot_audio_config_t bot_audio_default_config(void)
{
    return (bot_audio_config_t){
        .wake_model_name = CONFIG_BOT_AUDIO_WAKE_MODEL_NAME,
        .model_partition = CONFIG_BOT_AUDIO_MODEL_PARTITION,
        .output_volume = CONFIG_BOT_AUDIO_OUTPUT_VOLUME,
        .microphone_gain_db = CONFIG_BOT_AUDIO_MIC_GAIN_DB,
        .wake_debounce_ms = CONFIG_BOT_AUDIO_WAKE_DEBOUNCE_MS,
        .playback_tail_ms = CONFIG_BOT_AUDIO_PLAYBACK_TAIL_MS,
    };
}
