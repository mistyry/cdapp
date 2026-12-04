#include "agora_internal.h"

#include <cstdio>
#include <cstring>

using namespace agora;
using namespace agora::rtc;
using namespace agora::media;

namespace {

char g_push_token[1024] = {0};
char g_push_channel[256] = {0};
uid_t g_push_uid = 0;
bool g_capturing = false;
bool g_paused = false;
bool g_pause_dirty = false;
track_id_t g_track = agora_internal::kInvalidTrack;
ScreenCaptureParameters g_cap;

volc_event_fn g_push_cb = nullptr;
share_peer_fn g_push_peer_cb = nullptr;
agora_voice_data_fn g_push_data_cb = nullptr;
void* g_push_user = nullptr;
bool g_audio = false;
int g_push_stream_id = 0;
bool g_push_stream_ready = false;

SRWLOCK g_ocb_lock = SRWLOCK_INIT;
bool g_own = false;
volc_event_fn g_ocb = nullptr;
volc_frame_fn g_oframe = nullptr;
void* g_ouser = nullptr;
uint8_t* g_obuf = nullptr;
size_t g_ocap = 0;
int64_t g_olast = 0;

void oemit(int32_t kind, int32_t a = 0, int32_t b = 0) {
    AcquireSRWLockShared(&g_ocb_lock);
    if (g_ocb) g_ocb(g_ouser, kind, a, b, 0, 0);
    ReleaseSRWLockShared(&g_ocb_lock);
}

void set_ocb(volc_event_fn cb, volc_frame_fn frame, void* user) {
    AcquireSRWLockExclusive(&g_ocb_lock);
    g_ocb = cb;
    g_oframe = frame;
    g_ouser = user;
    g_olast = 0;
    if (!frame && g_obuf) {
        HeapFree(GetProcessHeap(), 0, g_obuf);
        g_obuf = nullptr;
        g_ocap = 0;
    }
    ReleaseSRWLockExclusive(&g_ocb_lock);
}

void copy_plane(uint8_t* dst, const uint8_t* src, int stride, int w, int h, int step) {
    for (int y = 0; y < h; y++) {
        const uint8_t* s = src + static_cast<size_t>(y) * step * stride;
        uint8_t* d = dst + static_cast<size_t>(y) * w;
        if (step == 1) {
            CopyMemory(d, s, w);
        } else {
            for (int x = 0; x < w; x++) d[x] = s[x * step];
        }
    }
}

void pemit(int32_t kind, int32_t a = 0, int32_t b = 0, int32_t c = 0, int32_t d = 0) {
    AcquireSRWLockShared(&agora_internal::g_cb_lock);
    if (g_push_cb) g_push_cb(g_push_user, kind, a, b, c, d);
    ReleaseSRWLockShared(&agora_internal::g_cb_lock);
}

void pemit_peer(int32_t joined, uid_t uid) {
    char buf[16];
    snprintf(buf, sizeof buf, "%u", static_cast<unsigned int>(uid));
    AcquireSRWLockShared(&agora_internal::g_cb_lock);
    if (g_push_peer_cb) g_push_peer_cb(g_push_user, joined, buf);
    ReleaseSRWLockShared(&agora_internal::g_cb_lock);
}

void pemit_data(uid_t uid, int stream_id, const char* data, size_t len) {
    if (!data || len == 0) return;
    AcquireSRWLockShared(&agora_internal::g_cb_lock);
    if (g_push_data_cb)
        g_push_data_cb(g_push_user, static_cast<uint32_t>(uid), static_cast<int32_t>(stream_id),
                       reinterpret_cast<const uint8_t*>(data), static_cast<int32_t>(len));
    ReleaseSRWLockShared(&agora_internal::g_cb_lock);
}

void set_push_cb(volc_event_fn cb, share_peer_fn peer_cb, agora_voice_data_fn data_cb, void* user) {
    AcquireSRWLockExclusive(&agora_internal::g_cb_lock);
    g_push_cb = cb;
    g_push_peer_cb = peer_cb;
    g_push_data_cb = data_cb;
    g_push_user = user;
    g_audio = false;
    ReleaseSRWLockExclusive(&agora_internal::g_cb_lock);
}

bool is_screen(VIDEO_SOURCE_TYPE s) { return s == VIDEO_SOURCE_SCREEN_PRIMARY; }

void handle_local_video_stats(VIDEO_SOURCE_TYPE source, const LocalVideoStats& s) {
    if (!is_screen(source)) return;
    InterlockedExchange(&agora_internal::g_push_kbps, static_cast<LONG>(s.sentBitrate));
    InterlockedExchange(&agora_internal::g_push_fps, static_cast<LONG>(s.encoderOutputFrameRate));
    pemit(SHARE_EV_STATS, s.sentBitrate, s.encoderOutputFrameRate, s.encodedFrameWidth, s.encodedFrameHeight);
}

struct InitHandler : IRtcEngineEventHandler {
    void onFirstLocalVideoFrame(VIDEO_SOURCE_TYPE source, int width, int height, int) override {
        if (is_screen(source)) pemit(SHARE_EV_FIRST_FRAME, width, height);
    }
    void onVideoSizeChanged(VIDEO_SOURCE_TYPE source, uid_t uid, int width, int height, int) override {
        if (uid == 0 && is_screen(source)) pemit(SHARE_EV_SIZE_CHANGED, width, height);
    }
    void onLocalVideoStateChanged(VIDEO_SOURCE_TYPE source, LOCAL_VIDEO_STREAM_STATE state,
                                  LOCAL_VIDEO_STREAM_REASON reason) override {
        if (!is_screen(source)) return;
        if (reason == LOCAL_VIDEO_STREAM_REASON_SCREEN_CAPTURE_WINDOW_CLOSED) pemit(SHARE_EV_SOURCE_GONE);
        if (reason == LOCAL_VIDEO_STREAM_REASON_SCREEN_CAPTURE_WINDOW_MINIMIZED) pemit(SHARE_EV_PAUSED, 1);
        if (reason == LOCAL_VIDEO_STREAM_REASON_SCREEN_CAPTURE_WINDOW_RECOVER_FROM_MINIMIZED) pemit(SHARE_EV_PAUSED, 0);
        pemit(SHARE_EV_VIDEO_STATE, state, reason);
    }
    void onLocalVideoStats(VIDEO_SOURCE_TYPE source, const LocalVideoStats& s) override {
        handle_local_video_stats(source, s);
    }
} g_init_handler;

struct PushHandler : IRtcEngineEventHandler {
    void onJoinChannelSuccess(const char*, uid_t, int) override { pemit(SHARE_EV_ROOM_STATE, 0); }
    void onRejoinChannelSuccess(const char*, uid_t, int) override { pemit(SHARE_EV_ROOM_STATE, 0); }
    void onError(int err, const char*) override { pemit(SHARE_EV_ERROR, err); }
    void onTokenPrivilegeWillExpire(const char*) override { pemit(SHARE_EV_TOKEN_WILL_EXPIRE); }
    void onUserJoined(uid_t uid, int) override { pemit_peer(1, uid); }
    void onUserOffline(uid_t uid, USER_OFFLINE_REASON_TYPE) override { pemit_peer(0, uid); }
    void onStreamMessage(uid_t uid, int streamId, const char* data, size_t length, uint64_t) override {
        pemit_data(uid, streamId, data, length);
    }
    void onLocalVideoStats(VIDEO_SOURCE_TYPE source, const LocalVideoStats& s) override {
        handle_local_video_stats(source, s);
    }
    void onConnectionStateChanged(CONNECTION_STATE_TYPE state, CONNECTION_CHANGED_REASON_TYPE reason) override {
        if (state == CONNECTION_STATE_FAILED) pemit(SHARE_EV_ROOM_STATE, -10000 - static_cast<int32_t>(reason));
    }
} g_push_handler;

constexpr int kOwnMaxWidth = 1280;
constexpr int64_t kOwnIntervalMs = 66;

struct OwnFrameObserver : IVideoFrameObserver {
    bool onCaptureVideoFrame(VIDEO_SOURCE_TYPE, VideoFrame&) override { return true; }
    bool onPreEncodeVideoFrame(VIDEO_SOURCE_TYPE source, VideoFrame& f) override {
        if (!is_screen(source) || f.type != media::base::VIDEO_PIXEL_I420 || !f.yBuffer || !f.uBuffer || !f.vBuffer ||
            f.width <= 0 || f.height <= 0)
            return true;
        AcquireSRWLockExclusive(&g_ocb_lock);
        if (g_oframe && (g_olast == 0 || f.renderTimeMs - g_olast >= kOwnIntervalMs || f.renderTimeMs < g_olast)) {
            const int step = (f.width + kOwnMaxWidth - 1) / kOwnMaxWidth;
            const int w = (f.width / step) & ~1, h = (f.height / step) & ~1;
            const size_t size = static_cast<size_t>(w) * h * 3 / 2;
            if (size > g_ocap) {
                if (g_obuf) HeapFree(GetProcessHeap(), 0, g_obuf);
                g_obuf = static_cast<uint8_t*>(HeapAlloc(GetProcessHeap(), 0, size));
                g_ocap = g_obuf ? size : 0;
            }
            if (g_obuf && w > 0 && h > 0) {
                uint8_t* y = g_obuf;
                uint8_t* u = y + static_cast<size_t>(w) * h;
                uint8_t* v = u + static_cast<size_t>(w / 2) * (h / 2);
                copy_plane(y, f.yBuffer, f.yStride, w, h, step);
                copy_plane(u, f.uBuffer, f.uStride, w / 2, h / 2, step);
                copy_plane(v, f.vBuffer, f.vStride, w / 2, h / 2, step);
                g_olast = f.renderTimeMs;
                g_oframe(g_ouser, g_obuf, static_cast<int32_t>(size), SHARE_FRAME_I420, 1, w, h,
                         static_cast<int64_t>(f.renderTimeMs) * 1000);
            }
        }
        ReleaseSRWLockExclusive(&g_ocb_lock);
        return true;
    }
    bool onMediaPlayerVideoFrame(VideoFrame&, int) override { return true; }
    bool onRenderVideoFrame(const char*, uid_t, VideoFrame&) override { return true; }
    bool onTranscodedVideoFrame(VideoFrame&) override { return true; }
    VIDEO_FRAME_PROCESS_MODE getVideoFrameProcessMode() override { return PROCESS_MODE_READ_ONLY; }
    media::base::VIDEO_PIXEL_FORMAT getVideoFormatPreference() override { return media::base::VIDEO_PIXEL_I420; }
    uint32_t getObservedFramePosition() override { return media::base::POSITION_PRE_ENCODER; }
} g_own_observer;

void end_own() {
    if (!g_own) return;
    oemit(SHARE_WEV_ENDED);
    g_own = false;
    if (agora_internal::g_media) agora_internal::g_media->registerVideoFrameObserver(nullptr);
    set_ocb(nullptr, nullptr, nullptr);
}

RtcConnection push_conn() { return RtcConnection(g_push_channel, g_push_uid); }

void stop_push() {
    end_own();
    set_push_cb(nullptr, nullptr, nullptr, nullptr);
    if (agora_internal::g_engine) {
        if (g_capturing) agora_internal::g_engine->stopScreenCapture();
        if (agora_internal::g_pushing) agora_internal::g_engine->leaveChannelEx(push_conn());
        if (g_track != agora_internal::kInvalidTrack && agora_internal::g_media)
            agora_internal::g_media->destroyCustomAudioTrack(g_track);
    }
    g_capturing = false;
    g_paused = false;
    g_pause_dirty = false;
    g_track = agora_internal::kInvalidTrack;
    g_push_stream_id = 0;
    g_push_stream_ready = false;
    agora_internal::g_pushing = false;
    g_push_channel[0] = 0;
    g_push_uid = 0;
    InterlockedExchange(&agora_internal::g_push_kbps, 0);
    InterlockedExchange(&agora_internal::g_push_fps, 0);
    SecureZeroMemory(g_push_token, sizeof g_push_token);
    agora_internal::release_if_idle();
}

struct MonitorMeta {
    uint64_t hmon = 0;
    rtc::Rectangle rect;
    char device[64] = {0};
    bool primary = false;
};

bool monitor_meta(uint64_t id, MonitorMeta* out) {
    MONITORINFOEXW mi;
    ZeroMemory(&mi, sizeof mi);
    mi.cbSize = sizeof mi;
    if (!GetMonitorInfoW(reinterpret_cast<HMONITOR>(id), &mi)) return false;
    out->hmon = id;
    out->rect = rtc::Rectangle(mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right - mi.rcMonitor.left,
                               mi.rcMonitor.bottom - mi.rcMonitor.top);
    out->primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0;
    out->device[0] = 0;
    WideCharToMultiByte(CP_UTF8, 0, mi.szDevice, -1, out->device, static_cast<int>(sizeof out->device), nullptr,
                        nullptr);
    return true;
}

const char* base_name(const char* s) {
    if (!s) return "";
    const char* p = strrchr(s, '\\');
    return p ? p + 1 : s;
}

bool find_display_id(const MonitorMeta& mon, int64_t* out_id) {
    if (!agora_internal::g_engine) return false;
    const ::SIZE thumb_sz = {1, 1};
    IScreenCaptureSourceList* list = agora_internal::g_engine->getScreenCaptureSources(thumb_sz, thumb_sz, true);
    if (!list) return false;
    int best_rank = 99;
    int64_t best_id = 0;
    int non_primary_count = 0;
    int64_t only_non_primary_id = 0;
    const char* mon_tail = base_name(mon.device);
    const unsigned int n = list->getCount();
    for (unsigned int i = 0; i < n; i++) {
        ScreenCaptureSourceInfo info = list->getSourceInfo(i);
        if (info.type != ScreenCaptureSourceType_Screen) continue;
        if (!info.primaryMonitor) {
            non_primary_count++;
            only_non_primary_id = info.sourceId;
        }
        int rank = 99;
        if (info.sourceId == static_cast<int64_t>(mon.hmon)) {
            rank = 1;
        } else if (info.sourceName && mon.device[0] &&
                   (_stricmp(info.sourceName, mon.device) == 0 ||
                    _stricmp(base_name(info.sourceName), mon_tail) == 0)) {
            rank = 2;
        } else if (info.position.x == mon.rect.x && info.position.y == mon.rect.y &&
                   info.position.width == mon.rect.width && info.position.height == mon.rect.height) {
            rank = 3;
        } else if (info.position.x == mon.rect.x && info.position.y == mon.rect.y) {
            rank = 4;
        } else if (mon.primary && info.primaryMonitor) {
            rank = 5;
        }
        if (rank < best_rank) {
            best_rank = rank;
            best_id = info.sourceId;
        }
    }
    list->release();
    if (best_rank < 99) {
        *out_id = best_id;
        return true;
    }
    if (!mon.primary && non_primary_count == 1) {
        *out_id = only_non_primary_id;
        return true;
    }
    return false;
}

}

namespace agora_internal {

bool g_pushing = false;
volatile LONG g_push_kbps = 0;
volatile LONG g_push_fps = 0;

IRtcEngineEventHandler* init_handler() { return &g_init_handler; }

}

extern "C" int32_t agora_live_start(const volc_live* live, volc_event_fn cb, share_peer_fn peer_cb,
                                    agora_voice_data_fn data_cb, void* user, int32_t* sdk_rc) {
    int32_t rc = SHARE_OK;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    uid_t uid = 0;
    MonitorMeta mon;
    const bool window = live->source_kind == 1;
    if (agora_internal::g_pushing) {
        rc = SHARE_ERR_STATE;
    } else if (!agora_internal::parse_uid(live->uid, &uid) || (!window && !monitor_meta(live->source_id, &mon))) {
        rc = SHARE_ERR_SOURCE;
    } else {
        g_push_uid = uid;
        g_push_stream_id = 0;
        g_push_stream_ready = false;
        agora_internal::copy_str(g_push_token, sizeof g_push_token, live->token);
        agora_internal::copy_str(g_push_channel, sizeof g_push_channel, live->room);
        rc = agora_internal::ensure_engine(live->app_id, &raw);
        if (rc != SHARE_OK) {
            stop_push();
        } else {
            set_push_cb(cb, peer_cb, data_cb, user);
            if (live->audio && agora_internal::g_media) {
                AudioTrackConfig tc;
                tc.enableLocalPlayback = false;
                g_track = agora_internal::g_media->createCustomAudioTrack(AUDIO_TRACK_MIXABLE, tc);
            }
            ChannelMediaOptions o;
            o.clientRoleType = CLIENT_ROLE_BROADCASTER;
            o.autoSubscribeAudio = false;
            o.autoSubscribeVideo = false;
            o.publishCameraTrack = false;
            o.publishMicrophoneTrack = false;
            o.publishScreenTrack = false;
            raw = agora_internal::g_engine->joinChannelEx(g_push_token, push_conn(), o, &g_push_handler);
            if (raw != 0) {
                stop_push();
                rc = SHARE_ERR_JOIN;
            } else {
                agora_internal::g_pushing = true;
                int sid = 0;
                if (agora_internal::g_engine->createDataStreamEx(&sid, true, true, push_conn()) == 0) {
                    g_push_stream_id = sid;
                    g_push_stream_ready = true;
                }
                g_cap = ScreenCaptureParameters();
                g_cap.dimensions = VideoDimensions(live->width, live->height);
                g_cap.frameRate = live->frame_rate;
                g_cap.bitrate = live->max_kbps;
                g_cap.captureMouseCursor = true;
                g_cap.enableHighLight = true;
                g_cap.highLightColor = 0xFFFFD700;
                g_cap.highLightWidth = 5;
                if (window) {
                    raw = agora_internal::g_engine->startScreenCaptureByWindowId(
                        static_cast<int64_t>(live->source_id), rtc::Rectangle(), g_cap);
                } else {
                    int64_t display_id = 0;
                    if (find_display_id(mon, &display_id)) {
                        raw = agora_internal::g_engine->startScreenCaptureByDisplayId(display_id, rtc::Rectangle(),
                                                                                       g_cap);
                    } else {
                        raw = agora_internal::g_engine->startScreenCaptureByScreenRect(mon.rect, rtc::Rectangle(),
                                                                                         g_cap);
                    }
                }
                if (raw != 0) {
                    stop_push();
                    rc = SHARE_ERR_CAPTURE;
                } else {
                    g_capturing = true;
                }
            }
        }
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_publish(int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_pushing) {
        ChannelMediaOptions o;
        o.publishScreenTrack = true;
        if (g_track != agora_internal::kInvalidTrack) {
            o.publishCustomAudioTrack = true;
            o.publishCustomAudioTrackId = static_cast<int>(g_track);
        }
        raw = agora_internal::g_engine->updateChannelMediaOptionsEx(o, push_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_PUBLISH;
        if (raw == 0 && g_track != agora_internal::kInvalidTrack) {
            AcquireSRWLockExclusive(&agora_internal::g_cb_lock);
            g_audio = true;
            ReleaseSRWLockExclusive(&agora_internal::g_cb_lock);
        }
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_encoder(int32_t width, int32_t height, int32_t frame_rate, int32_t max_kbps, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_pushing && g_capturing) {
        g_cap.dimensions = VideoDimensions(width, height);
        g_cap.frameRate = frame_rate;
        g_cap.bitrate = max_kbps;
        raw = agora_internal::g_engine->updateScreenCaptureParameters(g_cap);
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_ENCODER;
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_token(const char* token, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_pushing) {
        agora_internal::copy_str(g_push_token, sizeof g_push_token, token);
        ChannelMediaOptions o;
        o.token = g_push_token;
        raw = agora_internal::g_engine->updateChannelMediaOptionsEx(o, push_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_TOKEN;
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void agora_live_stop(void) {
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_pushing) stop_push();
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
}

extern "C" int32_t agora_pause(int32_t paused, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_pushing) {
        rc = SHARE_OK;
        if ((paused != 0) != g_paused || g_pause_dirty) {
            const bool next = paused != 0;
            g_pause_dirty = true;
            const RtcConnection conn = push_conn();
            raw = agora_internal::g_engine->muteLocalVideoStreamEx(next, conn);
            if (raw == 0) {
                raw = agora_internal::g_engine->muteLocalAudioStreamEx(next, conn);
                if (raw != 0) {
                    const int rollback = agora_internal::g_engine->muteLocalVideoStreamEx(g_paused, conn);
                    if (rollback != 0) raw = rollback;
                }
            }
            if (raw != 0) {
                rc = SHARE_ERR_PUBLISH;
            } else {
                g_paused = next;
                g_pause_dirty = false;
                if (g_own) oemit(SHARE_WEV_PAUSED, g_paused ? 1 : 0);
            }
        }
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_own_start(volc_event_fn cb, volc_frame_fn frame, void* user, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (!g_own && agora_internal::g_engine && agora_internal::g_media && agora_internal::g_pushing && g_capturing) {
        set_ocb(cb, frame, user);
        raw = agora_internal::g_media->registerVideoFrameObserver(&g_own_observer);
        if (raw != 0) {
            set_ocb(nullptr, nullptr, nullptr);
            rc = SHARE_ERR_ENGINE;
        } else {
            g_own = true;
            oemit(SHARE_WEV_ROOM_STATE, 0);
            oemit(SHARE_WEV_PUBLISH, 1);
            if (g_paused) oemit(SHARE_WEV_PAUSED, 1);
            rc = SHARE_OK;
        }
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_own_key_frame(void) {
    AcquireSRWLockShared(&agora_internal::g_lock);
    const int32_t rc = g_own ? SHARE_OK : SHARE_ERR_STATE;
    ReleaseSRWLockShared(&agora_internal::g_lock);
    return rc;
}

extern "C" void agora_own_stop(void) {
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (g_own) {
        g_own = false;
        if (agora_internal::g_media) agora_internal::g_media->registerVideoFrameObserver(nullptr);
        set_ocb(nullptr, nullptr, nullptr);
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
}

extern "C" int32_t agora_live_send_data(const uint8_t* data, int32_t len, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    if (!data || len <= 0) {
        if (sdk_rc) *sdk_rc = raw;
        return rc;
    }
    bool need_create = false;
    AcquireSRWLockShared(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_pushing) {
        if (g_push_stream_ready) {
            const RtcConnection conn = push_conn();
            raw = agora_internal::g_engine->sendStreamMessageEx(
                g_push_stream_id, reinterpret_cast<const char*>(data), static_cast<size_t>(len), conn);
            rc = raw == 0 ? SHARE_OK : SHARE_ERR_DATA_STREAM;
        } else {
            need_create = true;
        }
    }
    ReleaseSRWLockShared(&agora_internal::g_lock);
    if (need_create) {
        AcquireSRWLockExclusive(&agora_internal::g_lock);
        if (agora_internal::g_engine && agora_internal::g_pushing) {
            const RtcConnection conn = push_conn();
            if (!g_push_stream_ready) {
                int sid = 0;
                raw = agora_internal::g_engine->createDataStreamEx(&sid, true, true, conn);
                if (raw == 0) {
                    g_push_stream_id = sid;
                    g_push_stream_ready = true;
                } else {
                    rc = SHARE_ERR_DATA_STREAM;
                }
            }
            if (g_push_stream_ready) {
                raw = agora_internal::g_engine->sendStreamMessageEx(
                    g_push_stream_id, reinterpret_cast<const char*>(data), static_cast<size_t>(len), conn);
                rc = raw == 0 ? SHARE_OK : SHARE_ERR_DATA_STREAM;
            }
        }
        ReleaseSRWLockExclusive(&agora_internal::g_lock);
    }
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_push_audio(const int16_t* pcm, int32_t frames, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    if (TryAcquireSRWLockShared(&agora_internal::g_lock)) {
        AcquireSRWLockShared(&agora_internal::g_cb_lock);
        const bool on = g_audio;
        ReleaseSRWLockShared(&agora_internal::g_cb_lock);
        if (on && agora_internal::g_media && agora_internal::g_pushing && g_track != agora_internal::kInvalidTrack) {
            IAudioFrameObserverBase::AudioFrame f;
            f.type = IAudioFrameObserverBase::FRAME_TYPE_PCM16;
            f.samplesPerChannel = frames;
            f.bytesPerSample = TWO_BYTES_PER_SAMPLE;
            f.channels = 2;
            f.samplesPerSec = 48000;
            f.buffer = const_cast<int16_t*>(pcm);
            raw = agora_internal::g_media->pushAudioFrame(&f, g_track);
            rc = raw == 0 ? SHARE_OK : SHARE_ERR_AUDIO;
        }
        ReleaseSRWLockShared(&agora_internal::g_lock);
    }
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}
