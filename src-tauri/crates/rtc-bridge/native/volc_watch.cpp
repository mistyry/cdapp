#include "volc_internal.h"

using namespace bytertc;

namespace {

char g_watch_room_id[128] = {0};
char g_liver[64] = {0};
int g_watch_volume = 100;

SRWLOCK g_wcb_lock = SRWLOCK_INIT;
volc_event_fn g_wcb = nullptr;
volc_frame_fn g_wframe = nullptr;
share_peer_fn g_wpeer_cb = nullptr;
void* g_wuser = nullptr;

void wemit(int32_t kind, int32_t a = 0, int32_t b = 0, int32_t c = 0, int32_t d = 0) {
    AcquireSRWLockShared(&g_wcb_lock);
    if (g_wcb) g_wcb(g_wuser, kind, a, b, c, d);
    ReleaseSRWLockShared(&g_wcb_lock);
}

void wemit_peer(int32_t joined, const char* uid) {
    if (!uid || !*uid) return;
    AcquireSRWLockShared(&g_wcb_lock);
    if (g_wpeer_cb) g_wpeer_cb(g_wuser, joined, uid);
    ReleaseSRWLockShared(&g_wcb_lock);
}

void set_wcb(volc_event_fn cb, volc_frame_fn frame, share_peer_fn peer_cb, void* user) {
    AcquireSRWLockExclusive(&g_wcb_lock);
    g_wcb = cb;
    g_wframe = frame;
    g_wpeer_cb = peer_cb;
    g_wuser = user;
    ReleaseSRWLockExclusive(&g_wcb_lock);
}

SRWLOCK g_ocb_lock = SRWLOCK_INIT;
volc_event_fn g_ocb = nullptr;
volc_frame_fn g_oframe = nullptr;
void* g_ouser = nullptr;

void set_ocb(volc_event_fn cb, volc_frame_fn frame, void* user) {
    AcquireSRWLockExclusive(&g_ocb_lock);
    g_ocb = cb;
    g_oframe = frame;
    g_ouser = user;
    ReleaseSRWLockExclusive(&g_ocb_lock);
}

struct LocalEncodedObserver : ILocalEncodedVideoFrameObserver {
    void onLocalEncodedVideoFrame(StreamIndex index, const IEncodedVideoFrame& f) override {
        if (index != kStreamIndexScreen) return;
        AcquireSRWLockShared(&g_ocb_lock);
        if (g_oframe)
            g_oframe(g_ouser, f.data(), f.dataSize(), static_cast<int32_t>(f.codecType()),
                     f.pictureType() == kVideoPictureTypeI ? 1 : 0, f.width(), f.height(), f.timestampUs());
        ReleaseSRWLockShared(&g_ocb_lock);
    }
} g_local_observer;

bool is_watched(const char* room, const char* uid, StreamIndex index) {
    return index == kStreamIndexScreen && uid && room && lstrcmpA(uid, g_liver) == 0 &&
           lstrcmpA(room, g_watch_room_id) == 0;
}

struct EncodedObserver : IRemoteEncodedVideoFrameObserver {
    void onRemoteEncodedVideoFrame(const RemoteStreamKey& k, const IEncodedVideoFrame& f) override {
        AcquireSRWLockShared(&g_wcb_lock);
        if (g_wframe && is_watched(k.room_id, k.user_id, k.stream_index))
            g_wframe(g_wuser, f.data(), f.dataSize(), static_cast<int32_t>(f.codecType()),
                     f.pictureType() == kVideoPictureTypeI ? 1 : 0, f.width(), f.height(), f.timestampUs());
        ReleaseSRWLockShared(&g_wcb_lock);
    }
} g_encoded_observer;

struct WatchRoomHandler : IRTCRoomEventHandler {
    void onRoomStateChanged(const char*, const char*, int state, const char*) override {
        wemit(SHARE_WEV_ROOM_STATE, state);
    }
    void onTokenWillExpire() override { wemit(SHARE_WEV_TOKEN_WILL_EXPIRE); }
    void onUserJoined(const UserInfo& info, int) override { wemit_peer(1, info.uid); }
    void onUserLeave(const char* uid, UserOfflineReason) override { wemit_peer(0, uid); }
    void onUserPublishScreen(const char* uid, MediaStreamType) override {
        if (uid && lstrcmpA(uid, g_liver) == 0) wemit(SHARE_WEV_PUBLISH, 1);
    }
    void onUserUnpublishScreen(const char* uid, MediaStreamType, StreamRemoveReason reason) override {
        if (uid && lstrcmpA(uid, g_liver) == 0) wemit(SHARE_WEV_PUBLISH, 0, reason);
    }
    void onRemoteStreamStats(const RemoteStreamStats& s) override {
        const RemoteVideoStats& v = s.video_stats;
        if (!v.is_screen || !s.uid || lstrcmpA(s.uid, g_liver) != 0) return;
        wemit(SHARE_WEV_STATS, v.received_kbitrate, v.width, v.height, v.stall_duration);
    }
    void onRoomMessageReceived(const char* uid, const char* message) override { on_message(uid, message); }
    void onUserMessageReceived(const char* uid, const char* message) override { on_message(uid, message); }
    static void on_message(const char* uid, const char* message) {
        if (!uid || !message || lstrcmpA(uid, g_liver) != 0) return;
        if (lstrcmpA(message, volc_internal::kMuteVideo) == 0) wemit(SHARE_WEV_PAUSED, 1);
        else if (lstrcmpA(message, volc_internal::kUnmuteVideo) == 0) wemit(SHARE_WEV_PAUSED, 0);
    }
} g_watch_handler;

RemoteStreamKey watch_key() { return RemoteStreamKey{g_watch_room_id, g_liver, kStreamIndexScreen}; }

int apply_watch_volume() {
    return volc_internal::g_video->setRemoteAudioPlaybackVolume(g_watch_room_id, g_liver, g_watch_volume);
}

}

namespace volc_internal {

IRTCRoom* g_watch_room = nullptr;
bool g_own = false;

IRemoteEncodedVideoFrameObserver* encoded_observer() { return &g_encoded_observer; }

ILocalEncodedVideoFrameObserver* local_observer() { return &g_local_observer; }

void oemit(int32_t kind, int32_t a, int32_t b) {
    AcquireSRWLockShared(&g_ocb_lock);
    if (g_ocb) g_ocb(g_ouser, kind, a, b, 0, 0);
    ReleaseSRWLockShared(&g_ocb_lock);
}

void end_own() {
    if (!g_own) return;
    oemit(SHARE_WEV_ENDED);
    g_own = false;
    if (g_video) g_video->registerLocalEncodedVideoFrameObserver(nullptr);
    set_ocb(nullptr, nullptr, nullptr);
}

void watch_teardown() {
    if (g_watch_room) {
        g_watch_room->leaveRoom();
        g_watch_room->destroy();
        g_watch_room = nullptr;
    }
    set_wcb(nullptr, nullptr, nullptr, nullptr);
    g_watch_room_id[0] = 0;
    g_liver[0] = 0;
    release_engine();
}

}

extern "C" int32_t volc_watch_start(const volc_watch* w, volc_event_fn cb, volc_frame_fn frame, share_peer_fn peer_cb,
                                    void* user, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (volc_internal::g_watch_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        volc_internal::close_preview();
        if (!volc_internal::engine_for(w->app_id)) {
            volc_internal::release_engine();
            rc = SHARE_ERR_ENGINE;
            return;
        }
        lstrcpynA(g_watch_room_id, w->room, sizeof g_watch_room_id);
        lstrcpynA(g_liver, w->liver, sizeof g_liver);
        g_watch_volume = w->volume;
        set_wcb(cb, frame, peer_cb, user);
        volc_internal::g_watch_room = volc_internal::g_video->createRTCRoom(w->room);
        if (!volc_internal::g_watch_room) {
            volc_internal::watch_teardown();
            rc = SHARE_ERR_ENGINE;
            return;
        }
        volc_internal::g_watch_room->setRTCRoomEventHandler(&g_watch_handler);
        raw = volc_internal::g_video->setVideoDecoderConfig(watch_key(), kVideoDecoderConfigEncode);
        if (raw != 0) {
            volc_internal::watch_teardown();
            rc = SHARE_ERR_ENGINE;
            return;
        }
        UserInfo ui;
        ui.uid = w->uid;
        RTCRoomConfig rcfg;
        rcfg.room_profile_type = kRoomProfileTypeCommunication;
        rcfg.is_auto_publish = false;
        rcfg.is_auto_subscribe_audio = false;
        rcfg.is_auto_subscribe_video = false;
        raw = volc_internal::g_watch_room->joinRoom(w->token, ui, rcfg);
        if (raw != 0) {
            volc_internal::watch_teardown();
            rc = SHARE_ERR_JOIN;
            return;
        }
        rc = SHARE_OK;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t volc_watch_subscribe(int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_watch_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        raw = volc_internal::g_watch_room->subscribeScreen(g_liver, kMediaStreamTypeBoth);
        if (raw == 0) apply_watch_volume();
        rc = raw == 0 ? SHARE_OK : VOLC_ERR_SUBSCRIBE;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t volc_watch_key_frame(int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_watch_room || !volc_internal::g_video) {
            rc = SHARE_ERR_STATE;
            return;
        }
        raw = volc_internal::g_video->requestRemoteVideoKeyFrame(watch_key());
        rc = raw == 0 ? SHARE_OK : VOLC_ERR_SUBSCRIBE;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t volc_watch_token(const char* token, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_watch_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        raw = volc_internal::g_watch_room->updateToken(token);
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_TOKEN;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t volc_watch_volume(int32_t volume, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_watch_room || !volc_internal::g_video) {
            rc = SHARE_ERR_STATE;
            return;
        }
        g_watch_volume = volume;
        raw = apply_watch_volume();
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_VOLUME;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void volc_watch_stop(void) {
    auto f = [] { volc_internal::watch_teardown(); };
    volc_internal::on_sdk(f);
}

extern "C" int32_t volc_own_start(volc_event_fn cb, volc_frame_fn frame, void* user) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    auto f = [&] {
        if (volc_internal::g_own || !volc_internal::g_video || !volc_internal::g_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        set_ocb(cb, frame, user);
        volc_internal::g_own = true;
        volc_internal::g_video->registerLocalEncodedVideoFrameObserver(&g_local_observer);
        volc_internal::oemit(SHARE_WEV_ROOM_STATE, 0);
        if (volc_internal::g_published) volc_internal::oemit(SHARE_WEV_PUBLISH, 1);
        if (volc_internal::g_paused) volc_internal::oemit(SHARE_WEV_PAUSED, 1);
        rc = SHARE_OK;
    };
    volc_internal::on_sdk(f);
    return rc;
}

extern "C" int32_t volc_own_key_frame(int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    int32_t raw = 0;
    auto f = [&] {
        if (!volc_internal::g_own || !volc_internal::g_video || !volc_internal::g_room) {
            rc = SHARE_ERR_STATE;
            return;
        }
        ScreenVideoEncoderConfig shrunk = volc_internal::g_enc;
        if (shrunk.width > 64 && shrunk.height > 64) {
            shrunk.width -= 16;
            shrunk.height -= 16;
            volc_internal::g_video->setScreenVideoEncoderConfig(shrunk);
            Sleep(100);
        }
        raw = volc_internal::g_video->setScreenVideoEncoderConfig(volc_internal::g_enc);
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_ENCODER;
    };
    volc_internal::on_sdk(f);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void volc_own_stop(void) {
    auto f = [] {
        if (!volc_internal::g_own) return;
        volc_internal::g_own = false;
        if (volc_internal::g_video) volc_internal::g_video->registerLocalEncodedVideoFrameObserver(nullptr);
        set_ocb(nullptr, nullptr, nullptr);
    };
    volc_internal::on_sdk(f);
}
