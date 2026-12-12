/* Host test: production board configuration and audio session options.
 * The golden file lives in tests/contract; change it only as an explicit diff. */
#include "board_config.h"
#include <assert.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef GOLDEN_PATH
#define GOLDEN_PATH "tests/contract/board_config.golden.json"
#endif

static char json[4096];
static size_t used;

static void put(const char *format, ...) __attribute__((format(printf, 1, 2)));
static void put(const char *format, ...)
{
    va_list args;
    va_start(args, format);
    int n = vsnprintf(json + used, sizeof(json) - used, format, args);
    va_end(args);
    assert(n >= 0 && (size_t)n < sizeof(json) - used);
    used += (size_t)n;
}
#define BOOL(x) ((x) ? "true" : "false")

static void render(const bot_board_config_t *b)
{
    const bot_runtime_config_t *r = &b->runtime;
    const bot_voice_settings_t *v = &r->voice_settings;
    const attention_manager_config_t *f = &r->focus;
    const bot_audio_config_t *a = &b->audio;
    put("{\n  \"runtime\": {\n");
    put("    \"daytime_awake_ms\": %u,\n    \"daytime_drowsy_ms\": %u,\n    \"waking_ms\": %u,\n",
        r->daytime_awake_ms, r->daytime_drowsy_ms, r->waking_ms);
    put("    \"session_timeout_ms\": %u,\n    \"wake_debounce_ms\": %u,\n", r->session_timeout_ms, r->wake_debounce_ms);
    put("    \"event_max_age_ms\": %u,\n    \"command_max_age_ms\": %u,\n", r->event_max_age_ms, r->command_max_age_ms);
    put("    \"max_events_per_step\": %u,\n    \"max_commands_per_step\": %u,\n", r->max_events_per_step, r->max_commands_per_step);
    put("    \"proactive_presence_ms\": %u,\n    \"proactive_speech_quiet_ms\": %u,\n", r->proactive_presence_ms, r->proactive_speech_quiet_ms);
    put("    \"proactive_idle_ms\": %u,\n    \"proactive_min_gap_ms\": %u,\n", r->proactive_idle_ms, r->proactive_min_gap_ms);
    put("    \"allow_audio_uplink\": %s,\n    \"allow_barge_in\": %s,\n", BOOL(r->allow_audio_uplink), BOOL(r->allow_barge_in));
    put("    \"voice_settings\": {\n      \"volume_percent\": %u,\n      \"muted\": %s,\n", v->volume_percent, BOOL(v->muted));
    put("      \"wake_threshold_percent\": %u,\n      \"night_gain_percent\": %u,\n      \"spoken_answers\": %s\n    },\n",
        v->wake_threshold_percent, v->night_gain_percent, BOOL(v->spoken_answers));
    put("    \"focus\": {\n      \"observation_max_age_ms\": %u,\n      \"acquire_dwell_ms\": %u,\n      \"switch_dwell_ms\": %u,\n",
        f->observation_max_age_ms, f->acquire_dwell_ms, f->switch_dwell_ms);
    put("      \"lost_hold_ms\": %u,\n      \"min_face_confidence\": %.6g,\n      \"switch_margin\": %.6g\n    }\n  },\n",
        f->lost_hold_ms, (double)f->min_face_confidence, (double)f->switch_margin);
    put("  \"audio\": {\n    \"wake_model_name\": \"%s\",\n    \"model_partition\": \"%s\",\n", a->wake_model_name, a->model_partition);
    put("    \"output_volume\": %u,\n    \"microphone_gain_db\": %.6g,\n", a->output_volume, (double)a->microphone_gain_db);
    put("    \"wake_debounce_ms\": %u,\n    \"playback_tail_ms\": %u\n  }\n}\n", a->wake_debounce_ms, a->playback_tail_ms);
}

static void test_golden(const char *path)
{
    const bot_board_config_t board = bot_board_config(NULL);
    assert(board.runtime.automatic_followup);
    render(&board);
    FILE *file = fopen(path, "rb");
    if (!file) { fprintf(stderr, "missing golden %s\n", path); exit(1); }
    char expected[sizeof(json)];
    size_t n = fread(expected, 1, sizeof(expected) - 1, file);
    fclose(file);
    expected[n] = 0;
    if (strcmp(expected, json) != 0) {
        fprintf(stderr, "board config differs from %s; current value:\n%s", path, json);
        exit(1);
    }
}

static void test_loaded_voice(void)
{
    bot_voice_settings_t voice = bot_voice_default_settings();
    voice.volume_percent = 23;
    bot_board_config_t board = bot_board_config(&voice);
    assert(board.audio.output_volume == 23 && board.runtime.voice_settings.volume_percent == 23);
    assert(board.runtime.allow_audio_uplink);
    voice.muted = true;
    board = bot_board_config(&voice);
    assert(board.audio.output_volume == 0 && board.runtime.voice_settings.volume_percent == 23);
}

typedef struct { const char *name; bot_audio_session_state_t in; bool open; bot_audio_session_options_t out; } session_case_t;

static bot_audio_session_state_t make(void (*edit)(bot_audio_session_state_t *))
{
    bot_audio_session_state_t s = { .conversation = BOT_CONVERSATION_LISTENING, .audio_session_requested = true };
    if (edit) edit(&s);
    return s;
}
static void listening_plain(bot_audio_session_state_t *s) { (void)s; }
static void listening_connected(bot_audio_session_state_t *s) { s->link_connected = s->link_authenticated = s->link_encrypted = true; }
static void listening_link_unencrypted(bot_audio_session_state_t *s) { s->link_connected = s->link_authenticated = true; }
static void streaming(bot_audio_session_state_t *s) {
    listening_connected(s); s->utterance_active = s->audio_uplink_permitted = s->brain_uplink = true;
}
static void streaming_without_mac_uplink(bot_audio_session_state_t *s) { streaming(s); s->brain_uplink = false; }
static void streaming_not_permitted(bot_audio_session_state_t *s) { streaming(s); s->audio_uplink_permitted = false; }
static void spoken_wake(bot_audio_session_state_t *s) { s->activation = BOT_ACTIVATION_WAKE_WORD; }
static void spoken_supplement(bot_audio_session_state_t *s) { spoken_wake(s); s->supplement_turn = true; }
static void touch_wake(bot_audio_session_state_t *s) { s->activation = BOT_ACTIVATION_TOUCH; }
static void touch_supplement(bot_audio_session_state_t *s) { touch_wake(s); s->supplement_turn = true; }
static void waiting_followup(bot_audio_session_state_t *s) { s->conversation = BOT_CONVERSATION_WAITING; s->followup_armed = true; }
static void thinking(bot_audio_session_state_t *s) { s->conversation = BOT_CONVERSATION_THINKING; }
static void thinking_live(bot_audio_session_state_t *s) { thinking(s); s->live_turns = true; }
static void submitted_live(bot_audio_session_state_t *s) { s->conversation = BOT_CONVERSATION_SUBMITTED; s->live_turns = true; }
static void thinking_playing(bot_audio_session_state_t *s) { thinking_live(s); s->playback_id = 7; }
static void speaking_live(bot_audio_session_state_t *s) { s->conversation = BOT_CONVERSATION_SPEAKING; s->live_turns = true; }
static void thinking_no_session(bot_audio_session_state_t *s) { thinking_live(s); s->audio_session_requested = false; }
static void proactive_only(bot_audio_session_state_t *s) {
    s->audio_session_requested = false; s->proactive_active = true; s->conversation = BOT_CONVERSATION_NONE;
    s->utterance_active = s->audio_uplink_permitted = s->brain_uplink = s->followup_armed = true;
}
static void proactive_during_session(bot_audio_session_state_t *s) { listening_plain(s); s->proactive_active = true; }
static void idle(bot_audio_session_state_t *s) { s->audio_session_requested = false; s->conversation = BOT_CONVERSATION_NONE; }

static void test_session_table(void)
{
    const session_case_t cases[] = {
        { "listening, Mac offline", make(listening_plain), true, { .local_commands = true } },
        { "listening, link not encrypted", make(listening_link_unencrypted), true, { .local_commands = true } },
        { "listening, secure link", make(listening_connected), true, { .retain_start = true, .local_commands = true } },
        { "streaming utterance", make(streaming), true, { .deliver_pcm = true, .retain_start = true, .local_commands = true } },
        { "utterance without Mac uplink", make(streaming_without_mac_uplink), true, { .retain_start = true, .local_commands = true } },
        { "utterance not permitted", make(streaming_not_permitted), true, { .retain_start = true, .local_commands = true } },
        { "spoken wake guards noise onset", make(spoken_wake), true, { .require_onset_energy = true, .local_commands = true } },
        { "explicit supplement retains onset", make(spoken_supplement), true, { .local_commands = true } },
        { "manual wake guards noise onset", make(touch_wake), true, { .require_onset_energy = true, .local_commands = true } },
        { "touch supplement retains onset", make(touch_supplement), true, { .local_commands = true } },
        { "waiting for follow-up", make(waiting_followup), true, { .require_onset_energy = true, .local_commands = true } },
        { "thinking, no live turns", make(thinking), true, { .stop_only = true } },
        { "thinking, live turns", make(thinking_live), true, { .allow_wait_supplement = true, .stop_only = true } },
        { "submitted, live turns", make(submitted_live), true, { .allow_wait_supplement = true, .stop_only = true } },
        { "thinking while playing", make(thinking_playing), true, { .allow_wait_supplement = true } },
        { "speaking, live turns", make(speaking_live), true, { 0 } },
        { "thinking without a session", make(thinking_no_session), false, { 0 } },
        { "proactive speaker-only lease", make(proactive_only), true, { 0 } },
        { "proactive yields to a user session", make(proactive_during_session), true, { .local_commands = true } },
        { "idle", make(idle), false, { 0 } },
    };
    for (size_t i = 0; i < sizeof(cases) / sizeof(cases[0]); ++i) {
        const bot_audio_session_plan_t plan = bot_audio_session_options_from_state(&cases[i].in);
        const bot_audio_session_options_t *want = &cases[i].out, *got = &plan.options;
        if (plan.open != cases[i].open || got->deliver_pcm != want->deliver_pcm || got->retain_start != want->retain_start ||
            got->require_onset_energy != want->require_onset_energy || got->local_commands != want->local_commands ||
            got->allow_wait_supplement != want->allow_wait_supplement || got->stop_only != want->stop_only) {
            fprintf(stderr, "session case failed: %s\n", cases[i].name);
            exit(1);
        }
    }
}

int main(int argc, char **argv)
{
    test_golden(argc > 1 ? argv[1] : GOLDEN_PATH);
    test_loaded_voice();
    test_session_table();
    puts("test_board_config passed");
    return 0;
}
