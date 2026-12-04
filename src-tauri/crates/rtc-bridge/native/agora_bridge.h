#pragma once

#include "share_bridge.h"
#include "volc_bridge.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    const char* app_id;
    const char* room;
    const char* uid;
    const char* token;
} agora_voice;

typedef struct {
    int32_t pushing;
    int32_t watching;
    int32_t voice_active;
    uint32_t voice_uid;
    int32_t voice_rtt_ms;
    int32_t voice_tx_kbps;
    int32_t voice_rx_kbps;
    int32_t voice_tx_loss;
    int32_t voice_rx_loss;
    uint64_t voice_pcm_in_frames;
    uint64_t voice_pcm_out_frames;
    int32_t push_kbps;
    int32_t push_fps;
    int32_t watch_kbps;
} agora_telemetry_snapshot;

typedef void (*agora_voice_pcm_fn)(void* user, uint32_t uid, const int16_t* pcm, int32_t samples, int32_t sample_rate,
                                   int32_t channels);
typedef void (*agora_voice_data_fn)(void* user, uint32_t uid, int32_t stream_id, const uint8_t* data, int32_t len);

int32_t agora_load(const uint16_t* dir, uint32_t* win32_error);

const char* agora_version(void);

void agora_log(const char* file);

int32_t agora_watch_start(const volc_watch* watch, volc_event_fn cb, volc_frame_fn frame, share_peer_fn peer_cb,
                          agora_voice_data_fn data_cb, void* user, int32_t* sdk_rc);

int32_t agora_watch_rejoin(int32_t* sdk_rc);

int32_t agora_watch_token(const char* token, int32_t* sdk_rc);

int32_t agora_watch_volume(int32_t volume, int32_t* sdk_rc);

int32_t agora_watch_send_data(const uint8_t* data, int32_t len, int32_t* sdk_rc);

void agora_watch_stop(void);

int32_t agora_live_start(const volc_live* live, volc_event_fn cb, share_peer_fn peer_cb, agora_voice_data_fn data_cb,
                         void* user, int32_t* sdk_rc);

int32_t agora_publish(int32_t* sdk_rc);

int32_t agora_encoder(int32_t width, int32_t height, int32_t frame_rate, int32_t max_kbps, int32_t* sdk_rc);

int32_t agora_token(const char* token, int32_t* sdk_rc);

int32_t agora_pause(int32_t paused, int32_t* sdk_rc);

int32_t agora_live_send_data(const uint8_t* data, int32_t len, int32_t* sdk_rc);

void agora_live_stop(void);

int32_t agora_push_audio(const int16_t* pcm, int32_t frames, int32_t* sdk_rc);

int32_t agora_own_start(volc_event_fn cb, volc_frame_fn frame, void* user, int32_t* sdk_rc);

int32_t agora_own_key_frame(void);

void agora_own_stop(void);

int32_t agora_voice_join(const agora_voice* cfg, volc_event_fn cb, agora_voice_pcm_fn pcm_cb,
                         agora_voice_data_fn data_cb, void* user, int32_t* sdk_rc);

void agora_voice_leave(void);

int32_t agora_voice_token(const char* token, int32_t* sdk_rc);

int32_t agora_voice_push_pcm(const int16_t* pcm, int32_t samples, int32_t* sdk_rc);

int32_t agora_voice_set_mic_mute(int32_t muted, int32_t* sdk_rc);

int32_t agora_voice_set_deafen(int32_t deafened, int32_t* sdk_rc);

int32_t agora_voice_send_data(const uint8_t* data, int32_t len, int32_t* sdk_rc);

void agora_telemetry(agora_telemetry_snapshot* out);

#ifdef __cplusplus
}
#endif
