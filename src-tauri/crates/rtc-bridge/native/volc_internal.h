#pragma once

#include "volc_bridge.h"

#include <windows.h>
#include "bytertc_room.h"
#include "bytertc_video.h"

namespace volc_internal {

inline constexpr UINT WM_VOLC_CALL = WM_APP + 1;
inline constexpr UINT WM_VOLC_PEER = WM_APP + 2;
inline constexpr char kMuteVideo[] = "mute-video";
inline constexpr char kUnmuteVideo[] = "unmute-video";

extern SRWLOCK g_engine_lock;
extern bytertc::IRTCVideo* g_video;
extern bytertc::IRTCRoom* g_room;
extern bytertc::ScreenVideoEncoderConfig g_enc;
extern bool g_published;
extern bool g_paused;
extern bool g_audio;
extern bytertc::IRTCRoom* g_watch_room;
extern bool g_own;

DWORD sdk_thread_id();
bool run_on_sdk(void (*fn)(void*), void* ctx);

template <class F>
bool on_sdk(F& f) {
    return run_on_sdk([](void* p) { (*static_cast<F*>(p))(); }, &f);
}

void copy_str(char* dst, size_t cap, const char* src);
void release_engine();
bytertc::IRTCVideo* engine_for(const char* app_id);
void close_preview();

bytertc::IRTCVideoEventHandler* video_handler();
void teardown();

bytertc::IRemoteEncodedVideoFrameObserver* encoded_observer();
bytertc::ILocalEncodedVideoFrameObserver* local_observer();
void oemit(int32_t kind, int32_t a = 0, int32_t b = 0);
void end_own();
void watch_teardown();

}
