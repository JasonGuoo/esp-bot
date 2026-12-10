/* Real onset ring: token-bound partial VAD cache, immutable copies, overflow. */
#include "bot_audio_start_buffer.h"
#include "esp_heap_caps.h"
#include <assert.h>
#include <stdlib.h>
void *heap_caps_calloc(size_t n,size_t size,uint32_t caps) {(void)caps;return calloc(n,size);}
int main(void) {
    bot_audio_start_buffer_t b={0};
    assert(bot_audio_start_buffer_open(&b,512,300)==ESP_OK);
    int16_t prefix[123];for(unsigned i=0;i<123;i++)prefix[i]=(int16_t)i;
    bot_audio_pcm_t f={.samples=prefix,.sample_count=123,.observed_us=1000,
        .token={.epoch=2,.session_id=9,.turn_id=3},.enhanced=true,.echo_cancelled=true};
    bool lost=false;
    assert(bot_audio_start_buffer_push(&b,&f,1000,&lost)==0 && !lost);
    prefix[1]=999;
    const bot_audio_pcm_t *p=bot_audio_start_buffer_peek(&b);
    assert(p->samples[1]==1 && p->sample_count==123 && p->token.epoch==2 && p->token.turn_id==3);
    assert(p->echo_cancelled && p->enhanced);
    for(size_t i=1;i<b.capacity;i++) {f.observed_us++;bot_audio_start_buffer_push(&b,&f,1000,&lost);assert(!lost);}
    assert(bot_audio_start_buffer_push(&b,&f,1000,&lost)==123 && lost);
    bot_audio_start_buffer_clear(&b);
    assert(!b.count && !bot_audio_start_buffer_peek(&b));
    for(size_t i=0;i<b.capacity*b.frame_samples;i++)assert(b.samples[i]==0);
    f.sample_count=513;bot_audio_start_buffer_push(&b,&f,0,&lost);assert(!b.count);
    f.sample_count=0;bot_audio_start_buffer_push(&b,&f,0,&lost);assert(!b.count);
    bot_audio_start_buffer_close(&b);assert(!b.samples && !b.frames && !b.capacity);
    return 0;
}
