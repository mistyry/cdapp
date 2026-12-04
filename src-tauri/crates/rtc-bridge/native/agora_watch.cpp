#include "agora_internal.h"

#include <cstdio>

using namespace agora;
using namespace agora::rtc;
using namespace agora::media;

namespace {

char g_watch_token[1024] = {0};
char g_watch_channel[256] = {0};
uid_t g_watch_uid = 0;
volatile LONG g_liver = 0;
volatile LONG g_frozen = 0;
volatile LONG g_watch_volume = 100;

volc_event_fn g_watch_cb = nullptr;
volc_frame_fn g_frame = nullptr;
share_peer_fn g_watch_peer_cb = nullptr;
agora_voice_data_fn g_watch_data_cb = nullptr;
void* g_watch_user = nullptr;
char g_frame_channel[256] = {0};
int g_watch_stream_id = 0;
bool g_watch_stream_ready = false;
bool g_watch_rejoining = false;

SRWLOCK g_watch_vol_lock = SRWLOCK_INIT;
IRtcEngineEx* g_watch_vol_engine = nullptr;
char g_watch_vol_channel[256] = {0};
uid_t g_watch_vol_uid = 0;

uid_t liver() { return static_cast<uid_t>(InterlockedCompareExchange(&g_liver, 0, 0)); }

void wemit(int32_t kind, int32_t a = 0, int32_t b = 0, int32_t c = 0, int32_t d = 0) {
    AcquireSRWLockShared(&agora_internal::g_cb_lock);
    if (g_watch_cb) g_watch_cb(g_watch_user, kind, a, b, c, d);
    ReleaseSRWLockShared(&agora_internal::g_cb_lock);
}

void wemit_peer(int32_t joined, uid_t uid) {
    char buf[16];
    snprintf(buf, sizeof buf, "%u", static_cast<unsigned int>(uid));
    AcquireSRWLockShared(&agora_internal::g_cb_lock);
    if (!g_watch_rejoining && g_watch_peer_cb) g_watch_peer_cb(g_watch_user, joined, buf);
    ReleaseSRWLockShared(&agora_internal::g_cb_lock);
}

void set_watch_rejoining(bool v) {
    AcquireSRWLockExclusive(&agora_internal::g_cb_lock);
    g_watch_rejoining = v;
    ReleaseSRWLockExclusive(&agora_internal::g_cb_lock);
}

void wemit_data(uid_t uid, int stream_id, const char* data, size_t len) {
    if (!data || len == 0) return;
    AcquireSRWLockShared(&agora_internal::g_cb_lock);
    if (!g_watch_rejoining && g_watch_data_cb && data && len > 0)
        g_watch_data_cb(g_watch_user, static_cast<uint32_t>(uid), static_cast<int32_t>(stream_id),
                        reinterpret_cast<const uint8_t*>(data), static_cast<int32_t>(len));
    ReleaseSRWLockShared(&agora_internal::g_cb_lock);
}

void set_watch_cb(volc_event_fn cb, volc_frame_fn frame, share_peer_fn peer_cb, agora_voice_data_fn data_cb,
                  void* user, const char* channel) {
    AcquireSRWLockExclusive(&agora_internal::g_cb_lock);
    g_watch_cb = cb;
    g_frame = frame;
    g_watch_peer_cb = peer_cb;
    g_watch_data_cb = data_cb;
    g_watch_user = user;
    g_watch_rejoining = false;
    agora_internal::copy_str(g_frame_channel, sizeof g_frame_channel, channel);
    ReleaseSRWLockExclusive(&agora_internal::g_cb_lock);
}

void apply_watch_volume(int32_t why) {
    int raw = 0;
    bool applied = false;
    const LONG v = InterlockedCompareExchange(&g_watch_volume, 0, 0);
    const uid_t lv = liver();
    AcquireSRWLockShared(&g_watch_vol_lock);
    if (g_watch_vol_engine && g_watch_vol_channel[0] && lv != 0) {
        const RtcConnection conn(g_watch_vol_channel, g_watch_vol_uid);
        raw = g_watch_vol_engine->adjustUserPlaybackSignalVolumeEx(lv, static_cast<int>(v), conn);
        applied = true;
    }
    ReleaseSRWLockShared(&g_watch_vol_lock);
    if (applied) wemit(SHARE_WEV_VOLUME, raw, static_cast<int32_t>(v), why);
}

struct WatchHandler : IRtcEngineEventHandler {
    void onJoinChannelSuccess(const char*, uid_t, int) override {
        set_watch_rejoining(false);
        wemit(SHARE_WEV_ROOM_STATE, 0);
        apply_watch_volume(0);
    }
    void onUserJoined(uid_t uid, int) override {
        if (uid == liver()) apply_watch_volume(1);
        wemit_peer(1, uid);
    }
    void onRejoinChannelSuccess(const char*, uid_t, int) override {
        set_watch_rejoining(false);
        wemit(SHARE_WEV_ROOM_STATE, 0);
    }
    void onError(int err, const char*) override { wemit(SHARE_WEV_ROOM_STATE, -err); }
    void onTokenPrivilegeWillExpire(const char*) override { wemit(SHARE_WEV_TOKEN_WILL_EXPIRE); }
    void onConnectionStateChanged(CONNECTION_STATE_TYPE state, CONNECTION_CHANGED_REASON_TYPE reason) override {
        if (state == CONNECTION_STATE_FAILED) wemit(SHARE_WEV_ROOM_STATE, -10000 - static_cast<int32_t>(reason));
    }
    void onUserOffline(uid_t uid, USER_OFFLINE_REASON_TYPE reason) override {
        if (uid == liver()) wemit(SHARE_WEV_PUBLISH, 0, static_cast<int32_t>(reason));
        wemit_peer(0, uid);
    }
    void onStreamMessage(uid_t uid, int streamId, const char* data, size_t length, uint64_t) override {
        wemit_data(uid, streamId, data, length);
    }
    void onUserMuteVideo(uid_t uid, bool muted) override {
        if (uid == liver()) wemit(SHARE_WEV_PAUSED, muted ? 1 : 0);
    }
    void onRemoteVideoStateChanged(uid_t uid, REMOTE_VIDEO_STATE state, REMOTE_VIDEO_STATE_REASON reason,
                                   int) override {
        if (uid != liver()) return;
        if (state == REMOTE_VIDEO_STATE_STARTING || state == REMOTE_VIDEO_STATE_DECODING)
            wemit(SHARE_WEV_PUBLISH, 1);
        else if (state == REMOTE_VIDEO_STATE_STOPPED && reason == REMOTE_VIDEO_STATE_REASON_REMOTE_MUTED)
            wemit(SHARE_WEV_PUBLISH, 0, static_cast<int32_t>(reason));
    }
    void onRemoteVideoStats(const RemoteVideoStats& s) override {
        if (s.uid != liver()) return;
        InterlockedExchange(&agora_internal::g_watch_kbps, static_cast<LONG>(s.receivedBitrate));
        const LONG total = s.totalFrozenTime > 0 ? s.totalFrozenTime : 0;
        const LONG prev = InterlockedExchange(&g_frozen, total);
        wemit(SHARE_WEV_STATS, s.receivedBitrate, s.width, s.height, total >= prev ? total - prev : total);
    }
} g_watch_handler;

struct EncodedObserver : IVideoEncodedFrameObserver {
    bool onEncodedVideoFrameReceived(const char* channel, uid_t uid, const uint8_t* data, size_t length,
                                     const EncodedVideoFrameInfo& info) override {
        if (uid != liver()) return true;
        int32_t codec = 0;
        switch (info.codecType) {
            case VIDEO_CODEC_H264: codec = 1; break;
            case VIDEO_CODEC_H265: codec = 2; break;
            case VIDEO_CODEC_AV1: codec = 3; break;
            case VIDEO_CODEC_VP8: codec = 4; break;
            case VIDEO_CODEC_VP9: codec = 5; break;
            default: break;
        }
        AcquireSRWLockShared(&agora_internal::g_cb_lock);
        if (g_frame && channel && lstrcmpA(channel, g_frame_channel) == 0)
            g_frame(g_watch_user, data, static_cast<int32_t>(length), codec,
                    info.frameType == VIDEO_FRAME_TYPE_KEY_FRAME ? 1 : 0, info.width, info.height,
                    static_cast<int64_t>(info.captureTimeMs) * 1000);
        ReleaseSRWLockShared(&agora_internal::g_cb_lock);
        return true;
    }
} g_encoded;

RtcConnection watch_conn() { return RtcConnection(g_watch_channel, g_watch_uid); }

void clear_watch_vol_target() {
    AcquireSRWLockExclusive(&g_watch_vol_lock);
    g_watch_vol_engine = nullptr;
    g_watch_vol_channel[0] = 0;
    g_watch_vol_uid = 0;
    ReleaseSRWLockExclusive(&g_watch_vol_lock);
}

int join_watch() {
    g_watch_stream_id = 0;
    g_watch_stream_ready = false;
    ChannelMediaOptions o;
    o.clientRoleType = CLIENT_ROLE_BROADCASTER;
    o.autoSubscribeAudio = true;
    o.autoSubscribeVideo = true;
    o.publishCameraTrack = false;
    o.publishMicrophoneTrack = false;
    o.publishScreenTrack = false;
    InterlockedExchange(&g_frozen, 0);
    AcquireSRWLockExclusive(&g_watch_vol_lock);
    g_watch_vol_engine = agora_internal::g_engine;
    agora_internal::copy_str(g_watch_vol_channel, sizeof g_watch_vol_channel, g_watch_channel);
    g_watch_vol_uid = g_watch_uid;
    ReleaseSRWLockExclusive(&g_watch_vol_lock);
    const int raw = agora_internal::g_engine->joinChannelEx(g_watch_token, watch_conn(), o, &g_watch_handler);
    if (raw != 0) {
        clear_watch_vol_target();
        return raw;
    }
    int sid = 0;
    if (agora_internal::g_engine->createDataStreamEx(&sid, true, true, watch_conn()) == 0) {
        g_watch_stream_id = sid;
        g_watch_stream_ready = true;
    }
    VideoSubscriptionOptions so;
    so.encodedFrameOnly = true;
    so.type = VIDEO_STREAM_HIGH;
    agora_internal::g_engine->setRemoteVideoSubscriptionOptionsEx(liver(), so, watch_conn());
    apply_watch_volume(2);
    return 0;
}

void stop_watch() {
    clear_watch_vol_target();
    set_watch_cb(nullptr, nullptr, nullptr, nullptr, nullptr, nullptr);
    if (agora_internal::g_engine && agora_internal::g_watching)
        agora_internal::g_engine->leaveChannelEx(watch_conn());
    AcquireSRWLockExclusive(&g_watch_vol_lock);
    ReleaseSRWLockExclusive(&g_watch_vol_lock);
    g_watch_stream_id = 0;
    g_watch_stream_ready = false;
    agora_internal::g_watching = false;
    g_watch_channel[0] = 0;
    g_watch_uid = 0;
    InterlockedExchange(&g_liver, 0);
    InterlockedExchange(&agora_internal::g_watch_kbps, 0);
    SecureZeroMemory(g_watch_token, sizeof g_watch_token);
    agora_internal::release_if_idle();
}

}

namespace agora_internal {

bool g_watching = false;
volatile LONG g_watch_kbps = 0;

IVideoEncodedFrameObserver* encoded_observer() { return &g_encoded; }

}

extern "C" int32_t agora_watch_start(const volc_watch* w, volc_event_fn cb, volc_frame_fn frame, share_peer_fn peer_cb,
                                     agora_voice_data_fn data_cb, void* user, int32_t* sdk_rc) {
    int32_t rc = SHARE_OK;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    uid_t uid = 0, lv = 0;
    if (agora_internal::g_watching) {
        rc = SHARE_ERR_STATE;
    } else if (!agora_internal::parse_uid(w->uid, &uid) || !agora_internal::parse_uid(w->liver, &lv)) {
        rc = SHARE_ERR_SOURCE;
    } else {
        g_watch_uid = uid;
        InterlockedExchange(&g_liver, static_cast<LONG>(lv));
        agora_internal::copy_str(g_watch_token, sizeof g_watch_token, w->token);
        agora_internal::copy_str(g_watch_channel, sizeof g_watch_channel, w->room);
        InterlockedExchange(&g_watch_volume, static_cast<LONG>(w->volume));
        rc = agora_internal::ensure_engine(w->app_id, &raw);
        if (rc != SHARE_OK) {
            stop_watch();
        } else {
            set_watch_cb(cb, frame, peer_cb, data_cb, user, g_watch_channel);
            raw = join_watch();
            if (raw != 0) {
                stop_watch();
                rc = SHARE_ERR_JOIN;
            } else {
                agora_internal::g_watching = true;
            }
        }
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_watch_rejoin(int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_watching) {
        clear_watch_vol_target();
        set_watch_rejoining(true);
        agora_internal::g_engine->leaveChannelEx(watch_conn());
        set_watch_rejoining(true);
        wemit(SHARE_WEV_PEERS_RESET);
        raw = join_watch();
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_JOIN;
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_watch_token(const char* token, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_watching) {
        agora_internal::copy_str(g_watch_token, sizeof g_watch_token, token);
        ChannelMediaOptions o;
        o.token = g_watch_token;
        raw = agora_internal::g_engine->updateChannelMediaOptionsEx(o, watch_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_TOKEN;
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_watch_volume(int32_t volume, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_watching) {
        InterlockedExchange(&g_watch_volume, static_cast<LONG>(volume));
        raw = agora_internal::g_engine->adjustUserPlaybackSignalVolumeEx(liver(), volume, watch_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_VOLUME;
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_watch_send_data(const uint8_t* data, int32_t len, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    if (!data || len <= 0) {
        if (sdk_rc) *sdk_rc = raw;
        return rc;
    }
    bool need_create = false;
    AcquireSRWLockShared(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_watching) {
        if (g_watch_stream_ready) {
            const RtcConnection conn = watch_conn();
            raw = agora_internal::g_engine->sendStreamMessageEx(
                g_watch_stream_id, reinterpret_cast<const char*>(data), static_cast<size_t>(len), conn);
            rc = raw == 0 ? SHARE_OK : SHARE_ERR_DATA_STREAM;
        } else {
            need_create = true;
        }
    }
    ReleaseSRWLockShared(&agora_internal::g_lock);
    if (need_create) {
        AcquireSRWLockExclusive(&agora_internal::g_lock);
        if (agora_internal::g_engine && agora_internal::g_watching) {
            const RtcConnection conn = watch_conn();
            if (!g_watch_stream_ready) {
                int sid = 0;
                raw = agora_internal::g_engine->createDataStreamEx(&sid, true, true, conn);
                if (raw == 0) {
                    g_watch_stream_id = sid;
                    g_watch_stream_ready = true;
                } else {
                    rc = SHARE_ERR_DATA_STREAM;
                }
            }
            if (g_watch_stream_ready) {
                raw = agora_internal::g_engine->sendStreamMessageEx(
                    g_watch_stream_id, reinterpret_cast<const char*>(data), static_cast<size_t>(len), conn);
                rc = raw == 0 ? SHARE_OK : SHARE_ERR_DATA_STREAM;
            }
        }
        ReleaseSRWLockExclusive(&agora_internal::g_lock);
    }
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void agora_watch_stop(void) {
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_watching) stop_watch();
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
}
