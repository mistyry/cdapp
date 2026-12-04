#include "volc_internal.h"

#include <timeapi.h>

using namespace bytertc;

namespace {

MediaStreamType g_media = kMediaStreamTypeVideo;
bool g_timer = false;

SRWLOCK g_cb_lock = SRWLOCK_INIT;
volc_event_fn g_cb = nullptr;
share_peer_fn g_peer_cb = nullptr;
void* g_user = nullptr;

void emit(int32_t kind, int32_t a = 0, int32_t b = 0, int32_t c = 0, int32_t d = 0) {
    AcquireSRWLockShared(&g_cb_lock);
    if (g_cb) g_cb(g_user, kind, a, b, c, d);
    ReleaseSRWLockShared(&g_cb_lock);
}

void emit_peer(int32_t joined, const char* uid) {
    if (!uid || !*uid) return;
    AcquireSRWLockShared(&g_cb_lock);
    if (g_peer_cb) g_peer_cb(g_user, joined, uid);
    ReleaseSRWLockShared(&g_cb_lock);
}

void set_cb(volc_event_fn cb, share_peer_fn peer_cb, void* user) {
    AcquireSRWLockExclusive(&g_cb_lock);
    g_cb = cb;
    g_peer_cb = peer_cb;
    g_user = user;
    ReleaseSRWLockExclusive(&g_cb_lock);
}

struct VideoHandler : IRTCVideoEventHandler {
    void onError(int err) override { emit(SHARE_EV_ERROR, err); }
    void onFirstLocalVideoFrameCaptured(StreamIndex index, VideoFrameInfo info) override {
        if (index == kStreamIndexScreen) emit(SHARE_EV_FIRST_FRAME, info.width, info.height);
    }
    void onLocalVideoSizeChanged(StreamIndex index, const VideoFrameInfo& info) override {
        if (index == kStreamIndexScreen) emit(SHARE_EV_SIZE_CHANGED, info.width, info.height);
    }
    void onLocalVideoStateChanged(StreamIndex index, LocalVideoStreamState state,
                                  LocalVideoStreamError error) override {
        if (index == kStreamIndexScreen) emit(SHARE_EV_VIDEO_STATE, state, error);
    }
    void onVideoDeviceStateChanged(const char*, RTCVideoDeviceType type, MediaDeviceState state,
                                   MediaDeviceError) override {
        if (type != kRTCVideoDeviceTypeScreenCaptureDevice) return;
        if (state == kMediaDeviceStatePaused) emit(SHARE_EV_PAUSED, 1);
        else if (state == kMediaDeviceStateResumed) emit(SHARE_EV_PAUSED, 0);
    }
} g_video_handler;

struct RoomHandler : IRTCRoomEventHandler {
    void onRoomStateChanged(const char*, const char*, int state, const char*) override {
        emit(SHARE_EV_ROOM_STATE, state);
    }
    void onTokenWillExpire() override { emit(SHARE_EV_TOKEN_WILL_EXPIRE); }
    void onUserJoined(const UserInfo& info, int) override {
        if (!info.uid) return;
        emit_peer(1, info.uid);
        const int n = lstrlenA(info.uid) + 1;
        char* uid = static_cast<char*>(HeapAlloc(GetProcessHeap(), 0, n));
        if (!uid) return;
        CopyMemory(uid, info.uid, n);
        const DWORD tid = volc_internal::sdk_thread_id();
        if (!tid || !PostThreadMessageW(tid, volc_internal::WM_VOLC_PEER, 0, reinterpret_cast<LPARAM>(uid)))
            HeapFree(GetProcessHeap(), 0, uid);
    }
    void onUserLeave(const char* uid, UserOfflineReason) override { emit_peer(0, uid); }
    void onLocalStreamStats(const LocalStreamStats& s) override {
        if (!s.is_screen) return;
        const LocalVideoStats& v = s.video_stats;
        emit(SHARE_EV_STATS, v.sent_kbitrate, v.encoder_output_frame_rate, v.encoded_frame_width,
             v.encoded_frame_height);
    }
} g_room_handler;

HWINEVENTHOOK g_hook_destroy = nullptr;
HWINEVENTHOOK g_hook_show = nullptr;
HWND g_source_window = nullptr;

void make_opaque(HWND hwnd) {
    wchar_t cls[64];
    if (!GetClassNameW(hwnd, cls, ARRAYSIZE(cls)) || lstrcmpW(cls, L"ByteRTCTransparentWindow") != 0) return;
    COLORREF key = 0;
    BYTE alpha = 0;
    DWORD flags = 0;
    if (GetLayeredWindowAttributes(hwnd, &key, &alpha, &flags) && alpha != 255)
        SetLayeredWindowAttributes(hwnd, key, 255, flags | LWA_ALPHA);
}

BOOL CALLBACK opaque_existing(HWND hwnd, LPARAM) {
    DWORD pid = 0;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid == GetCurrentProcessId()) make_opaque(hwnd);
    return TRUE;
}

void CALLBACK on_win_event(HWINEVENTHOOK hook, DWORD event, HWND hwnd, LONG obj, LONG, DWORD, DWORD) {
    if (obj != OBJID_WINDOW || !hwnd) return;
    if (hook == g_hook_destroy && event == EVENT_OBJECT_DESTROY && hwnd == g_source_window) {
        g_source_window = nullptr;
        emit(SHARE_EV_SOURCE_GONE);
    } else if (hook == g_hook_show && event == EVENT_OBJECT_SHOW) {
        make_opaque(hwnd);
    }
}

void hook_windows(HWND source) {
    g_source_window = source;
    if (source) {
        DWORD pid = 0;
        GetWindowThreadProcessId(source, &pid);
        g_hook_destroy = SetWinEventHook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY, nullptr, on_win_event, pid, 0,
                                         WINEVENT_OUTOFCONTEXT);
    }
    g_hook_show = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, nullptr, on_win_event, GetCurrentProcessId(),
                                  0, WINEVENT_OUTOFCONTEXT);
    EnumWindows(opaque_existing, 0);
}

void unhook_windows() {
    if (g_hook_destroy) UnhookWinEvent(g_hook_destroy);
    if (g_hook_show) UnhookWinEvent(g_hook_show);
    g_hook_destroy = g_hook_show = nullptr;
    g_source_window = nullptr;
}

}

namespace volc_internal {

IRTCRoom* g_room = nullptr;
ScreenVideoEncoderConfig g_enc{};
bool g_published = false;
bool g_paused = false;

IRTCVideoEventHandler* video_handler() { return &g_video_handler; }

void teardown() {
    unhook_windows();
    end_own();
    if (g_room) {
        if (g_published) g_room->unpublishScreen(g_media);
        g_room->leaveRoom();
        g_room->destroy();
        g_room = nullptr;
    }
    g_paused = false;
    if (g_video) {
        g_video->stopScreenVideoCapture();
        AcquireSRWLockExclusive(&g_engine_lock);
        g_audio = false;
        ReleaseSRWLockExclusive(&g_engine_lock);
    }
    g_published = false;
    if (g_timer) {
        timeEndPeriod(1);
        g_timer = false;
    }
    set_cb(nullptr, nullptr, nullptr);
    release_engine();
}

}

extern "C" int32_t volc_live_start(const volc_live* live, volc_event_fn cb, share_peer_fn peer_cb, void* user,
                                   int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (volc_internal::g_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        volc_internal::close_preview();
        set_cb(cb, peer_cb, user);
        timeBeginPeriod(1);
        g_timer = true;
        if (!volc_internal::engine_for(live->app_id)) {
            volc_internal::teardown();
            rc = SHARE_ERR_ENGINE;
            return;
        }
        volc_internal::g_room = volc_internal::g_video->createRTCRoom(live->room);
        if (!volc_internal::g_room) {
            volc_internal::teardown();
            rc = SHARE_ERR_ENGINE;
            return;
        }
        volc_internal::g_room->setRTCRoomEventHandler(&g_room_handler);
        UserInfo ui;
        ui.uid = live->uid;
        RTCRoomConfig rcfg;
        rcfg.room_profile_type = kRoomProfileTypeCommunication;
        rcfg.is_auto_publish = false;
        rcfg.is_auto_subscribe_audio = false;
        rcfg.is_auto_subscribe_video = false;
        raw = volc_internal::g_room->joinRoom(live->token, ui, rcfg);
        if (raw != 0) {
            volc_internal::teardown();
            rc = SHARE_ERR_JOIN;
            return;
        }
        volc_internal::g_video->setRuntimeParameters(
            "{\"rtc.screen_video_encoder_configs\":[{\"codec_mode\":\"auto\",\"codec_name\":\"auto\"}]}");
        volc_internal::g_enc.width = live->width;
        volc_internal::g_enc.height = live->height;
        volc_internal::g_enc.frame_rate = live->frame_rate;
        volc_internal::g_enc.max_bitrate = live->max_kbps;
        volc_internal::g_enc.min_bitrate = 0;
        volc_internal::g_enc.encoder_preference = kScreenVideoEncodePreferenceFramerate;
        raw = volc_internal::g_video->setScreenVideoEncoderConfig(volc_internal::g_enc);
        if (raw != 0) {
            volc_internal::teardown();
            rc = SHARE_ERR_ENCODER;
            return;
        }
        if (live->audio) {
            volc_internal::g_video->setScreenAudioSourceType(kAudioSourceTypeExternal);
            volc_internal::g_video->setScreenAudioStreamIndex(kStreamIndexScreen);
            g_media = kMediaStreamTypeBoth;
            AcquireSRWLockExclusive(&volc_internal::g_engine_lock);
            volc_internal::g_audio = true;
            ReleaseSRWLockExclusive(&volc_internal::g_engine_lock);
        } else {
            g_media = kMediaStreamTypeVideo;
        }
        ScreenCaptureSourceInfo src;
        src.type = static_cast<ScreenCaptureSourceType>(live->source_kind);
        src.source_id = reinterpret_cast<view_t>(live->source_id);
        ScreenCaptureParameters p;
        p.capture_mouse_cursor = kMouseCursorCaptureStateOn;
        p.highlight_config.enable_highlight = true;
        p.highlight_config.border_color = 0xFFFFD700;
        raw = volc_internal::g_video->startScreenVideoCapture(src, p);
        if (raw != 0) {
            volc_internal::teardown();
            rc = SHARE_ERR_CAPTURE;
            return;
        }
        hook_windows(src.type == kScreenCaptureSourceTypeWindow ? reinterpret_cast<HWND>(src.source_id) : nullptr);
        rc = SHARE_OK;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t volc_publish(int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        raw = volc_internal::g_room->publishScreen(g_media);
        volc_internal::g_published = raw == 0;
        rc = volc_internal::g_published ? SHARE_OK : SHARE_ERR_PUBLISH;
        if (volc_internal::g_published) volc_internal::oemit(SHARE_WEV_PUBLISH, 1);
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t volc_pause(int32_t paused, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        rc = SHARE_OK;
        if ((paused != 0) == volc_internal::g_paused) return;
        const bool next = paused != 0;
        if (next && volc_internal::g_published) {
            raw = volc_internal::g_room->unpublishScreen(g_media);
        } else if (!next && !volc_internal::g_published) {
            raw = volc_internal::g_room->publishScreen(g_media);
        }
        if (raw != 0) {
            rc = SHARE_ERR_PUBLISH;
            return;
        }
        volc_internal::g_published = !next;
        volc_internal::g_paused = next;
        volc_internal::g_room->sendRoomMessage(volc_internal::g_paused ? volc_internal::kMuteVideo
                                                                       : volc_internal::kUnmuteVideo);
        volc_internal::oemit(SHARE_WEV_PAUSED, volc_internal::g_paused ? 1 : 0);
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t volc_encoder(int32_t width, int32_t height, int32_t frame_rate, int32_t max_kbps,
                                int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_video || !volc_internal::g_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        volc_internal::g_enc.width = width;
        volc_internal::g_enc.height = height;
        volc_internal::g_enc.frame_rate = frame_rate;
        volc_internal::g_enc.max_bitrate = max_kbps;
        raw = volc_internal::g_video->setScreenVideoEncoderConfig(volc_internal::g_enc);
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_ENCODER;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t volc_token(const char* token, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        raw = volc_internal::g_room->updateToken(token);
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_TOKEN;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void volc_live_stop(void) {
    auto f = [] { volc_internal::teardown(); };
    volc_internal::on_sdk(f);
}

extern "C" int32_t volc_push_audio(const int16_t* pcm, int32_t frames, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int32_t raw = 0;
    AcquireSRWLockShared(&volc_internal::g_engine_lock);
    if (volc_internal::g_video && volc_internal::g_audio) {
        AudioFrameBuilder b;
        b.sample_rate = kAudioSampleRate48000;
        b.channel = kAudioChannelStereo;
        b.data = reinterpret_cast<uint8_t*>(const_cast<int16_t*>(pcm));
        b.data_size = static_cast<int64_t>(frames) * 2 * sizeof(int16_t);
        b.deep_copy = true;
        IAudioFrame* frame = buildAudioFrame(b);
        if (frame) {
            raw = volc_internal::g_video->pushScreenAudioFrame(frame);
            frame->release();
            rc = raw == 0 ? SHARE_OK : SHARE_ERR_AUDIO;
        } else {
            rc = SHARE_ERR_AUDIO;
        }
    }
    ReleaseSRWLockShared(&volc_internal::g_engine_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}
