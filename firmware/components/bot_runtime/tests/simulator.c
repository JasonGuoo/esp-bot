// Driver-free, line-oriented adapter. All behavior decisions belong to bot_runtime.
#include "host_bus.h"
#include "board_config.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void json_string(const char *s)
{
    putchar('"');
    for (; *s; ++s) {
        unsigned char c = (unsigned char)*s;
        if (c == '"' || c == '\\') putchar('\\');
        if (c < 32) printf("\\u%04x", c);
        else putchar(c);
    }
    putchar('"');
}

static void snapshot(const bot_runtime_snapshot_t *s, uint32_t now)
{
    printf("{\"ms\":%u,\"behavior\":\"%s\",\"conversation\":\"%s\","
           "\"runtime\":{\"epoch\":%u,\"session_id\":%u,\"turn_id\":%u,\"focus_generation\":%u},"
           "\"uplink\":%s,\"followup\":%s,\"rejected\":%u,\"reading\":",
           now, bot_behavior_name(s->behavior), bot_conversation_name(s->conversation),
           s->token.epoch, s->token.session_id, s->token.turn_id, s->token.focus_generation,
           s->audio_uplink_permitted ? "true" : "false", s->followup_armed ? "true" : "false",
           s->rejected_commands);
    json_string(s->reading_text);
    printf(",\"supplement\":%s}\n", s->supplement_turn ? "true" : "false");
    fflush(stdout);
}

/* Renders one snapshot field exactly as snapshot() prints it; false for an unknown key. */
static bool field_value(const bot_runtime_snapshot_t *s, const char *key, char *out, size_t size)
{
    if (!strcmp(key, "behavior")) snprintf(out, size, "%s", bot_behavior_name(s->behavior));
    else if (!strcmp(key, "conversation")) snprintf(out, size, "%s", bot_conversation_name(s->conversation));
    else if (!strcmp(key, "uplink")) snprintf(out, size, "%s", s->audio_uplink_permitted ? "true" : "false");
    else if (!strcmp(key, "followup")) snprintf(out, size, "%s", s->followup_armed ? "true" : "false");
    else if (!strcmp(key, "supplement")) snprintf(out, size, "%s", s->supplement_turn ? "true" : "false");
    else if (!strcmp(key, "rejected")) snprintf(out, size, "%u", s->rejected_commands);
    else if (!strcmp(key, "epoch")) snprintf(out, size, "%u", s->token.epoch);
    else if (!strcmp(key, "session_id")) snprintf(out, size, "%u", s->token.session_id);
    else if (!strcmp(key, "turn_id")) snprintf(out, size, "%u", s->token.turn_id);
    else if (!strcmp(key, "focus_generation")) snprintf(out, size, "%u", s->token.focus_generation);
    else if (!strcmp(key, "reading")) snprintf(out, size, "%s", s->reading_text);
    else return false;
    return true;
}

#define EXPECT_MAX_PAIRS 16

/* "key=value ... within <ms>": 0 matched, 1 timed out, 2 malformed. */
static int run_expect(bot_runtime_t *runtime, char *args, uint32_t *now, bot_runtime_snapshot_t *state)
{
    char *keys[EXPECT_MAX_PAIRS], *values[EXPECT_MAX_PAIRS];
    int count = 0;
    long within = -1;
    char *save, *token = strtok_r(args, " ", &save);
    while (token) {
        if (!strcmp(token, "within")) {
            char *ms = strtok_r(NULL, " ", &save), *end;
            if (!ms || strtok_r(NULL, " ", &save)) return 2;
            within = strtol(ms, &end, 10);
            if (end == ms || *end || within < 0 || within > 600000) return 2;
            break;
        }
        char *eq = strchr(token, '=');
        if (!eq || eq == token || count == EXPECT_MAX_PAIRS) return 2;
        *eq = 0;
        keys[count] = token; values[count++] = eq + 1;
        token = strtok_r(NULL, " ", &save);
    }
    if (!count || within < 0) return 2;
    char current[sizeof(state->reading_text) + 1];
    long waited = 0;
    for (;;) {
        bot_runtime_get_snapshot(runtime, state);
        int mismatch = -1;
        for (int i = 0; i < count; ++i) {
            if (!field_value(state, keys[i], current, sizeof(current))) return 2;
            if (strcmp(current, values[i])) { mismatch = i; break; }
        }
        if (mismatch < 0) return 0;
        if (waited >= within) {
            field_value(state, keys[mismatch], current, sizeof(current));
            fprintf(stderr, "FAIL expect %s=%s within %ldms: got %s\n", keys[mismatch], values[mismatch], within, current);
            return 1;
        }
        *now += 20; waited += 20;
        bot_runtime_step(runtime, *now);
    }
}

int main(void)
{
    bot_bus_t bus = {0};
    bot_runtime_t *runtime = NULL;
    // The production board path, so a default change shows up in scenarios.
    const bot_board_config_t board = bot_board_config(NULL);
    bot_runtime_config_t config = board.runtime;
    const char *followup = getenv("ESPBOT_SIM_AUTOMATIC_FOLLOWUP");
    if (followup) config.automatic_followup = !strcmp(followup, "1");
    uint32_t now = 1000;
    if (bot_runtime_create(&bus, &config, NULL, NULL, now, &runtime) != ESP_OK) return 1;
    bot_session_token_t thinking_token = {0};
    bot_runtime_snapshot_t state;
    char line[1024];
    int status = 0;
    while (fgets(line, sizeof(line), stdin)) {
        if (!strchr(line, '\n') && !feof(stdin)) { status=2; break; }
        line[strcspn(line, "\r\n")] = 0;
        if (line[0] == '#') continue;
        bot_runtime_get_snapshot(runtime, &state);
        now += 20;
        bot_event_t event = {.observed_ms=now, .token=state.token};
        if (!strcmp(line, "touch") || !strcmp(line, "supplement")) {
            event.kind=BOT_EVENT_TOUCH_WAKE; event.source=BOT_SOURCE_LOCAL_UI;
            event.data.touch.intentional=true;
            event.data.touch.supplement=!strcmp(line,"supplement");
        } else if (!strcmp(line,"wake")) {
            if (state.wake_status != BOT_WAKE_READY) {
                bus.event=(bot_event_t){.kind=BOT_EVENT_WAKE_STATUS,.source=BOT_SOURCE_AUDIO,
                    .observed_ms=now,.data.wake_status.status=BOT_WAKE_READY};
                bus.has_event=true;
                bot_runtime_step(runtime,now);
                now+=20;
                event.observed_ms=now;
            }
            event.kind=BOT_EVENT_WAKE_DETECTED; event.source=BOT_SOURCE_AUDIO;
            event.data.wake.phrase=BOT_WAKE_PHRASE_XIAODAI_XIAODAI; event.data.wake.echo_safe=true;
        } else if (!strcmp(line,"submit")) {
            event.kind=BOT_EVENT_TURN_SUBMITTED; event.source=BOT_SOURCE_LINK;
        } else if (!strncmp(line,"playback-start ",15) || !strncmp(line,"playback-done ",14)) {
            const bool start=!strncmp(line,"playback-start ",15);
            char *end;
            unsigned long id=strtoul(line+(start ? 15 : 14),&end,10);
            if (end==line+(start ? 15 : 14) || *end || id==0 || id>UINT32_MAX) { status=2; break; }
            event.kind=start ? BOT_EVENT_PLAYBACK_STARTED : BOT_EVENT_PLAYBACK_DONE;
            event.source=BOT_SOURCE_AUDIO;
            event.data.playback.id=(uint32_t)id; event.data.playback.purpose=BOT_PLAYBACK_FINAL;
        } else if (!strncmp(line,"expect ",7)) {
            int result=run_expect(runtime,line+7,&now,&state);
            if (result==2) { status=2; break; }
            if (result==1) { snapshot(&state,now); status=1; break; }
        } else if (!strcmp(line,"sound")) {
            event.kind=BOT_EVENT_SOUND_ACTIVITY; event.source=BOT_SOURCE_AUDIO;
        } else if (!strcmp(line,"audio-ready")) {
            event.kind=BOT_EVENT_AUDIO_HEALTH; event.source=BOT_SOURCE_AUDIO;
            event.data.health.available=true;
        } else if (!strcmp(line,"wake-ready")) {
            event.kind=BOT_EVENT_WAKE_STATUS; event.source=BOT_SOURCE_AUDIO;
            event.data.wake_status.status=BOT_WAKE_READY;
        } else if (!strcmp(line,"link") || !strcmp(line,"disconnect")) {
            event.kind=BOT_EVENT_LINK_STATE; event.source=BOT_SOURCE_LINK;
            bool connected=!strcmp(line,"link");
            event.data.link.connected=event.data.link.authenticated=event.data.link.encrypted=connected;
        } else if (!strcmp(line,"onset") || !strcmp(line,"end")) {
            event.kind=!strcmp(line,"onset") ? BOT_EVENT_UTTERANCE_STARTED : BOT_EVENT_UTTERANCE_ENDED;
            event.source=BOT_SOURCE_AUDIO;
        } else if (!strcmp(line,"server-sleep") || !strcmp(line,"stale-server-sleep")) {
            event.kind=BOT_EVENT_SESSION_END;event.source=BOT_SOURCE_SYSTEM;
            event.data.session_end.code=BOT_SESSION_END_SLEEP;
            if (!strcmp(line,"stale-server-sleep")) event.token=thinking_token;
        } else if (!strcmp(line,"stop")) {
            bus.signals=(bot_bus_signals_t){.local_stop=true,.observed_ms=now};
        } else if (!strcmp(line,"thinking") || !strncmp(line,"reply ",6)) {
            bool thinking=!strcmp(line,"thinking");
            if (thinking) thinking_token=state.token;
            bus.command=(bot_command_t){.kind=thinking ? BOT_COMMAND_THINKING : BOT_COMMAND_REPLY_DONE,
                .received_ms=now,.token=thinking_token};
            if (!thinking) {
                if (strlen(line+6) >= sizeof(bus.command.data.caption)) { status=2; break; }
                strcpy(bus.command.data.caption,line+6);
            }
            bus.has_command=true;
        } else if (!strncmp(line,"tick ",5)) {
            char *end;
            long ms=strtol(line+5,&end,10);
            if (end==line+5 || *end || ms<1 || ms>600000) { status=2; break; }
            now-=20; // Virtual time, with the same nominal owner cadence as the board.
            while (ms>20) { now+=20; bot_runtime_step(runtime,now); ms-=20; }
            now+=(uint32_t)ms;
        } else if (strcmp(line,"state")) {
            status=2; break;
        }
        if (event.source != BOT_SOURCE_PLATFORM) { bus.event=event; bus.has_event=true; }
        bot_runtime_step(runtime,now);
        bot_runtime_get_snapshot(runtime,&state);
        snapshot(&state,now);
    }
    bot_runtime_destroy(runtime);
    if (status==1) return 1;
    if (status) fputs("Invalid simulator input. Run tools/sim-bot --help.\n",stderr);
    return status || ferror(stdin) ? 2 : 0;
}
