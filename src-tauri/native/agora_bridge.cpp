#include "agora_bridge.h"

#include <windows.h>
#include "IAgoraRtcEngine.h"
#include "IAgoraRtcEngineEx.h"
#include "IAgoraMediaEngine.h"

using namespace agora;
using namespace agora::rtc;
using namespace agora::media;

namespace {

typedef IRtcEngine*(AGORA_CALL* CreateEngineFn)();
typedef const char*(AGORA_CALL* VersionFn)(int*);
typedef void(__cdecl* ReleaseFn)(void (*)());
CreateEngineFn g_create = nullptr;
VersionFn g_version = nullptr;
ReleaseFn g_release = nullptr;

SRWLOCK g_lock = SRWLOCK_INIT;
IRtcEngineEx* g_engine = nullptr;
IMediaEngine* g_media = nullptr;
char g_engine_app_id[128] = {0};
char g_log_file[MAX_PATH * 3] = {0};

constexpr track_id_t kInvalidTrack = 0xFFFFFFFFu;

bool g_pushing = false;
char g_push_token[1024] = {0};
char g_push_channel[256] = {0};
uid_t g_push_uid = 0;
bool g_capturing = false;
bool g_paused = false;
bool g_pause_dirty = false;
track_id_t g_track = kInvalidTrack;
ScreenCaptureParameters g_cap;

bool g_watching = false;
char g_watch_token[1024] = {0};
char g_watch_channel[256] = {0};
uid_t g_watch_uid = 0;
volatile LONG g_liver = 0;
volatile LONG g_frozen = 0;
volatile LONG g_watch_volume = 100;

bool g_voice_active = false;
volatile LONG g_voice_active_flag = 0;
char g_voice_token[1024] = {0};
char g_voice_channel[256] = {0};
uid_t g_voice_uid = 0;
track_id_t g_voice_track = kInvalidTrack;
int g_voice_stream_id = 0;
bool g_voice_stream_ready = false;
volatile LONG g_voice_muted = 0;
volatile LONG g_voice_deafened = 0;

volatile LONG g_push_kbps = 0;
volatile LONG g_push_fps = 0;
volatile LONG g_watch_kbps = 0;
volatile LONG g_v_rtt = 0;
volatile LONG g_v_tx_kbps = 0;
volatile LONG g_v_rx_kbps = 0;
volatile LONG g_v_tx_loss = 0;
volatile LONG g_v_rx_loss = 0;
volatile LONGLONG g_v_pcm_in = 0;
volatile LONGLONG g_v_pcm_out = 0;

SRWLOCK g_cb_lock = SRWLOCK_INIT;
volc_event_fn g_push_cb = nullptr;
void* g_push_user = nullptr;
bool g_audio = false;
volc_event_fn g_watch_cb = nullptr;
volc_frame_fn g_frame = nullptr;
void* g_watch_user = nullptr;
char g_frame_channel[256] = {0};

SRWLOCK g_vcb_lock = SRWLOCK_INIT;
volc_event_fn g_voice_cb = nullptr;
agora_voice_pcm_fn g_voice_pcm_cb = nullptr;
agora_voice_data_fn g_voice_data_cb = nullptr;
void* g_voice_user = nullptr;
char g_voice_cb_channel[256] = {0};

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

uid_t liver() { return static_cast<uid_t>(InterlockedCompareExchange(&g_liver, 0, 0)); }

void pemit(int32_t kind, int32_t a = 0, int32_t b = 0, int32_t c = 0, int32_t d = 0) {
    AcquireSRWLockShared(&g_cb_lock);
    if (g_push_cb) g_push_cb(g_push_user, kind, a, b, c, d);
    ReleaseSRWLockShared(&g_cb_lock);
}

void wemit(int32_t kind, int32_t a = 0, int32_t b = 0, int32_t c = 0, int32_t d = 0) {
    AcquireSRWLockShared(&g_cb_lock);
    if (g_watch_cb) g_watch_cb(g_watch_user, kind, a, b, c, d);
    ReleaseSRWLockShared(&g_cb_lock);
}

void vemit(int32_t kind, int32_t a = 0, int32_t b = 0, int32_t c = 0, int32_t d = 0) {
    AcquireSRWLockShared(&g_vcb_lock);
    if (g_voice_cb) g_voice_cb(g_voice_user, kind, a, b, c, d);
    ReleaseSRWLockShared(&g_vcb_lock);
}

void copy_str(char* dst, size_t cap, const char* src) { lstrcpynA(dst, src ? src : "", static_cast<int>(cap)); }

void set_push_cb(volc_event_fn cb, void* user) {
    AcquireSRWLockExclusive(&g_cb_lock);
    g_push_cb = cb;
    g_push_user = user;
    g_audio = false;
    ReleaseSRWLockExclusive(&g_cb_lock);
}

void set_watch_cb(volc_event_fn cb, volc_frame_fn frame, void* user, const char* channel) {
    AcquireSRWLockExclusive(&g_cb_lock);
    g_watch_cb = cb;
    g_frame = frame;
    g_watch_user = user;
    copy_str(g_frame_channel, sizeof g_frame_channel, channel);
    ReleaseSRWLockExclusive(&g_cb_lock);
}

void set_voice_cb(volc_event_fn cb, agora_voice_pcm_fn pcm_cb, agora_voice_data_fn data_cb, void* user,
                  const char* channel) {
    AcquireSRWLockExclusive(&g_vcb_lock);
    g_voice_cb = cb;
    g_voice_pcm_cb = pcm_cb;
    g_voice_data_cb = data_cb;
    g_voice_user = user;
    copy_str(g_voice_cb_channel, sizeof g_voice_cb_channel, channel);
    ReleaseSRWLockExclusive(&g_vcb_lock);
}

bool parse_uid(const char* s, uid_t* out) {
    if (!s || !*s) return false;
    unsigned long long v = 0;
    for (; *s; s++) {
        if (*s < '0' || *s > '9') return false;
        v = v * 10 + static_cast<unsigned>(*s - '0');
        if (v > 0xFFFFFFFFull) return false;
    }
    *out = static_cast<uid_t>(v);
    return true;
}

bool is_screen(VIDEO_SOURCE_TYPE s) { return s == VIDEO_SOURCE_SCREEN_PRIMARY; }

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
        if (!is_screen(source)) return;
        InterlockedExchange(&g_push_kbps, static_cast<LONG>(s.sentBitrate));
        InterlockedExchange(&g_push_fps, static_cast<LONG>(s.encoderOutputFrameRate));
        pemit(SHARE_EV_STATS, s.sentBitrate, s.encoderOutputFrameRate, s.encodedFrameWidth, s.encodedFrameHeight);
    }
} g_init_handler;

struct PushHandler : IRtcEngineEventHandler {
    void onJoinChannelSuccess(const char*, uid_t, int) override { pemit(SHARE_EV_ROOM_STATE, 0); }
    void onRejoinChannelSuccess(const char*, uid_t, int) override { pemit(SHARE_EV_ROOM_STATE, 0); }
    void onError(int err, const char*) override { pemit(SHARE_EV_ERROR, err); }
    void onTokenPrivilegeWillExpire(const char*) override { pemit(SHARE_EV_TOKEN_WILL_EXPIRE); }
    void onConnectionStateChanged(CONNECTION_STATE_TYPE state, CONNECTION_CHANGED_REASON_TYPE reason) override {
        if (state == CONNECTION_STATE_FAILED) pemit(SHARE_EV_ROOM_STATE, -10000 - static_cast<int32_t>(reason));
    }
} g_push_handler;

struct VoiceHandler : IRtcEngineEventHandler {
    void onJoinChannelSuccess(const char*, uid_t uid, int) override {
        vemit(AGORA_VEV_JOINED, static_cast<int32_t>(uid));
    }
    void onRejoinChannelSuccess(const char*, uid_t uid, int) override {
        vemit(AGORA_VEV_REJOINED, static_cast<int32_t>(uid));
    }
    void onLeaveChannel(const RtcStats& s) override {
        vemit(AGORA_VEV_LEAVE, static_cast<int32_t>(s.duration));
    }
    void onError(int err, const char*) override { vemit(AGORA_VEV_ERROR, err); }
    void onTokenPrivilegeWillExpire(const char*) override { vemit(AGORA_VEV_TOKEN_WILL_EXPIRE); }
    void onRequestToken() override { vemit(AGORA_VEV_REQUEST_TOKEN); }
    void onConnectionStateChanged(CONNECTION_STATE_TYPE state, CONNECTION_CHANGED_REASON_TYPE reason) override {
        vemit(AGORA_VEV_CONNECTION_STATE, static_cast<int32_t>(state), static_cast<int32_t>(reason));
    }
    void onUserJoined(uid_t uid, int) override {
        vemit(AGORA_VEV_USER_JOINED, static_cast<int32_t>(uid));
    }
    void onUserOffline(uid_t uid, USER_OFFLINE_REASON_TYPE reason) override {
        vemit(AGORA_VEV_USER_OFFLINE, static_cast<int32_t>(uid), static_cast<int32_t>(reason));
    }
    void onAudioVolumeIndication(const AudioVolumeInfo* speakers, unsigned int speakerNumber,
                                 int totalVolume) override {
        if (!speakers) return;
        for (unsigned int i = 0; i < speakerNumber; i++) {
            vemit(AGORA_VEV_VOLUME, static_cast<int32_t>(speakers[i].uid),
                  static_cast<int32_t>(speakers[i].volume), static_cast<int32_t>(speakers[i].vad),
                  static_cast<int32_t>(totalVolume));
        }
    }
    void onRtcStats(const RtcStats& s) override {
        InterlockedExchange(&g_v_rtt, static_cast<LONG>(s.lastmileDelay));
        InterlockedExchange(&g_v_tx_kbps, static_cast<LONG>(s.txAudioKBitRate));
        InterlockedExchange(&g_v_rx_kbps, static_cast<LONG>(s.rxAudioKBitRate));
        InterlockedExchange(&g_v_tx_loss, static_cast<LONG>(s.txPacketLossRate));
        InterlockedExchange(&g_v_rx_loss, static_cast<LONG>(s.rxPacketLossRate));
        vemit(AGORA_VEV_RTC_STATS, static_cast<int32_t>(s.lastmileDelay),
              static_cast<int32_t>(s.txAudioKBitRate), static_cast<int32_t>(s.rxAudioKBitRate),
              static_cast<int32_t>(s.txPacketLossRate));
    }
    void onNetworkQuality(uid_t uid, int txQuality, int rxQuality) override {
        vemit(AGORA_VEV_NETWORK_QUALITY, static_cast<int32_t>(uid), txQuality, rxQuality);
    }
    void onLocalAudioStats(const LocalAudioStats& s) override {
        vemit(AGORA_VEV_LOCAL_AUDIO_STATS, s.sentBitrate, static_cast<int32_t>(s.txPacketLossRate));
    }
    void onRemoteAudioStats(const RemoteAudioStats& s) override {
        vemit(AGORA_VEV_REMOTE_AUDIO_STATS, static_cast<int32_t>(s.uid), s.receivedBitrate,
              s.audioLossRate, s.jitterBufferDelay);
    }
    void onStreamMessage(uid_t uid, int streamId, const char* data, size_t length, uint64_t) override {
        AcquireSRWLockShared(&g_vcb_lock);
        if (g_voice_data_cb && data && length > 0) {
            g_voice_data_cb(g_voice_user, static_cast<uint32_t>(uid), static_cast<int32_t>(streamId),
                            reinterpret_cast<const uint8_t*>(data), static_cast<int32_t>(length));
        }
        ReleaseSRWLockShared(&g_vcb_lock);
    }
} g_voice_handler;

struct AudioObserver : IAudioFrameObserver {
    bool onRecordAudioFrame(const char*, AudioFrame&) override { return true; }
    bool onPlaybackAudioFrame(const char* channelId, AudioFrame& audioFrame) override {
        if (InterlockedCompareExchange(&g_voice_active_flag, 0, 0) == 0 || !channelId || !audioFrame.buffer ||
            audioFrame.samplesPerChannel <= 0 || audioFrame.channels <= 0 || audioFrame.bytesPerSample <= 0) {
            return true;
        }
        bool match = false;
        AcquireSRWLockShared(&g_vcb_lock);
        match = lstrcmpA(channelId, g_voice_cb_channel) == 0;
        ReleaseSRWLockShared(&g_vcb_lock);
        if (match) {
            const size_t bytes = static_cast<size_t>(audioFrame.samplesPerChannel) *
                                 static_cast<size_t>(audioFrame.channels) *
                                 static_cast<size_t>(audioFrame.bytesPerSample);
            SecureZeroMemory(audioFrame.buffer, bytes);
        }
        return true;
    }
    bool onMixedAudioFrame(const char*, AudioFrame&) override { return true; }
    bool onEarMonitoringAudioFrame(AudioFrame&) override { return true; }
    bool onPlaybackAudioFrameBeforeMixing(const char* channelId, rtc::uid_t uid, AudioFrame& audioFrame) override {
        if (InterlockedCompareExchange(&g_voice_active_flag, 0, 0) == 0 ||
            InterlockedCompareExchange(&g_voice_deafened, 0, 0) != 0 || !channelId || !audioFrame.buffer ||
            audioFrame.type != FRAME_TYPE_PCM16 || audioFrame.samplesPerChannel <= 0) {
            return true;
        }
        AcquireSRWLockShared(&g_vcb_lock);
        if (g_voice_pcm_cb && lstrcmpA(channelId, g_voice_cb_channel) == 0) {
            InterlockedIncrement64(&g_v_pcm_out);
            g_voice_pcm_cb(g_voice_user, static_cast<uint32_t>(uid), static_cast<const int16_t*>(audioFrame.buffer),
                           audioFrame.samplesPerChannel, audioFrame.samplesPerSec, audioFrame.channels);
        }
        ReleaseSRWLockShared(&g_vcb_lock);
        return true;
    }
    int getObservedAudioFramePosition() override {
        return AUDIO_FRAME_POSITION_PLAYBACK | AUDIO_FRAME_POSITION_BEFORE_MIXING;
    }
    AudioParams getPlaybackAudioParams() override {
        return AudioParams(48000, 1, RAW_AUDIO_FRAME_OP_MODE_READ_WRITE, 480);
    }
    AudioParams getRecordAudioParams() override {
        return AudioParams(48000, 1, RAW_AUDIO_FRAME_OP_MODE_READ_ONLY, 480);
    }
    AudioParams getMixedAudioParams() override {
        return AudioParams(48000, 1, RAW_AUDIO_FRAME_OP_MODE_READ_ONLY, 480);
    }
    AudioParams getEarMonitoringAudioParams() override {
        return AudioParams(48000, 1, RAW_AUDIO_FRAME_OP_MODE_READ_ONLY, 480);
    }
} g_audio_observer;

SRWLOCK g_watch_vol_lock = SRWLOCK_INIT;
IRtcEngineEx* g_watch_vol_engine = nullptr;
char g_watch_vol_channel[256] = {0};
uid_t g_watch_vol_uid = 0;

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
        wemit(SHARE_WEV_ROOM_STATE, 0);
        apply_watch_volume(0);
    }
    void onUserJoined(uid_t uid, int) override {
        if (uid == liver()) apply_watch_volume(1);
    }
    void onRejoinChannelSuccess(const char*, uid_t, int) override { wemit(SHARE_WEV_ROOM_STATE, 0); }
    void onError(int err, const char*) override { wemit(SHARE_WEV_ROOM_STATE, -err); }
    void onTokenPrivilegeWillExpire(const char*) override { wemit(SHARE_WEV_TOKEN_WILL_EXPIRE); }
    void onConnectionStateChanged(CONNECTION_STATE_TYPE state, CONNECTION_CHANGED_REASON_TYPE reason) override {
        if (state == CONNECTION_STATE_FAILED) wemit(SHARE_WEV_ROOM_STATE, -10000 - static_cast<int32_t>(reason));
    }
    void onUserOffline(uid_t uid, USER_OFFLINE_REASON_TYPE reason) override {
        if (uid == liver()) wemit(SHARE_WEV_PUBLISH, 0, static_cast<int32_t>(reason));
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
        InterlockedExchange(&g_watch_kbps, static_cast<LONG>(s.receivedBitrate));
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
        AcquireSRWLockShared(&g_cb_lock);
        if (g_frame && channel && lstrcmpA(channel, g_frame_channel) == 0)
            g_frame(g_watch_user, data, static_cast<int32_t>(length), codec,
                    info.frameType == VIDEO_FRAME_TYPE_KEY_FRAME ? 1 : 0, info.width, info.height,
                    static_cast<int64_t>(info.captureTimeMs) * 1000);
        ReleaseSRWLockShared(&g_cb_lock);
        return true;
    }
} g_encoded;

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
    if (g_media) g_media->registerVideoFrameObserver(nullptr);
    set_ocb(nullptr, nullptr, nullptr);
}

void release_engine_now() {
    if (!g_engine) return;
    if (g_media) {
        g_media->registerAudioFrameObserver(nullptr);
        g_media->registerVideoEncodedFrameObserver(nullptr);
    }
    g_media = nullptr;
    g_release(nullptr);
    g_engine = nullptr;
    g_engine_app_id[0] = 0;
}

int32_t ensure_engine(const char* app_id, int* raw) {
    if (!app_id || !*app_id || lstrlenA(app_id) >= static_cast<int>(sizeof g_engine_app_id)) {
        return SHARE_ERR_ENGINE;
    }
    if (g_engine) {
        if (lstrcmpA(g_engine_app_id, app_id) == 0) return SHARE_OK;
        if (g_pushing || g_watching || g_voice_active) return SHARE_ERR_ENGINE;
        release_engine_now();
    }
    if (!g_create) return SHARE_ERR_NOT_STARTED;
    g_engine = static_cast<IRtcEngineEx*>(g_create());
    RtcEngineContext ctx;
    ctx.appId = app_id;
    ctx.eventHandler = &g_init_handler;
    ctx.channelProfile = CHANNEL_PROFILE_LIVE_BROADCASTING;
    if (g_log_file[0]) {
        ctx.logConfig.filePath = g_log_file;
        ctx.logConfig.level = commons::LOG_LEVEL::LOG_LEVEL_WARN;
    }
    *raw = g_engine ? g_engine->initialize(ctx) : -1;
    if (*raw != 0) {
        if (g_engine) g_release(nullptr);
        g_engine = nullptr;
        g_engine_app_id[0] = 0;
        return SHARE_ERR_ENGINE;
    }
    copy_str(g_engine_app_id, sizeof g_engine_app_id, app_id);
    g_engine->enableAudio();
    g_engine->enableVideo();
    g_engine->queryInterface(AGORA_IID_MEDIA_ENGINE, reinterpret_cast<void**>(&g_media));
    if (g_media) g_media->registerVideoEncodedFrameObserver(&g_encoded);
    return SHARE_OK;
}

void release_if_idle() {
    if (g_pushing || g_watching || g_voice_active || !g_engine) return;
    release_engine_now();
}

RtcConnection push_conn() { return RtcConnection(g_push_channel, g_push_uid); }

RtcConnection watch_conn() { return RtcConnection(g_watch_channel, g_watch_uid); }

RtcConnection voice_conn() { return RtcConnection(g_voice_channel, g_voice_uid); }

void clear_watch_vol_target() {
    AcquireSRWLockExclusive(&g_watch_vol_lock);
    g_watch_vol_engine = nullptr;
    g_watch_vol_channel[0] = 0;
    g_watch_vol_uid = 0;
    ReleaseSRWLockExclusive(&g_watch_vol_lock);
}

int join_watch() {
    ChannelMediaOptions o;
    o.clientRoleType = CLIENT_ROLE_BROADCASTER;
    o.autoSubscribeAudio = true;
    o.autoSubscribeVideo = true;
    o.publishCameraTrack = false;
    o.publishMicrophoneTrack = false;
    o.publishScreenTrack = false;
    InterlockedExchange(&g_frozen, 0);
    AcquireSRWLockExclusive(&g_watch_vol_lock);
    g_watch_vol_engine = g_engine;
    copy_str(g_watch_vol_channel, sizeof g_watch_vol_channel, g_watch_channel);
    g_watch_vol_uid = g_watch_uid;
    ReleaseSRWLockExclusive(&g_watch_vol_lock);
    const int raw = g_engine->joinChannelEx(g_watch_token, watch_conn(), o, &g_watch_handler);
    if (raw != 0) {
        clear_watch_vol_target();
        return raw;
    }
    VideoSubscriptionOptions so;
    so.encodedFrameOnly = true;
    so.type = VIDEO_STREAM_HIGH;
    g_engine->setRemoteVideoSubscriptionOptionsEx(liver(), so, watch_conn());
    apply_watch_volume(2);
    return 0;
}

void stop_watch() {
    clear_watch_vol_target();
    set_watch_cb(nullptr, nullptr, nullptr, nullptr);
    if (g_engine && g_watching) g_engine->leaveChannelEx(watch_conn());
    AcquireSRWLockExclusive(&g_watch_vol_lock);
    ReleaseSRWLockExclusive(&g_watch_vol_lock);
    g_watching = false;
    g_watch_channel[0] = 0;
    g_watch_uid = 0;
    InterlockedExchange(&g_liver, 0);
    InterlockedExchange(&g_watch_kbps, 0);
    SecureZeroMemory(g_watch_token, sizeof g_watch_token);
    release_if_idle();
}

void stop_push() {
    end_own();
    set_push_cb(nullptr, nullptr);
    if (g_engine) {
        if (g_capturing) g_engine->stopScreenCapture();
        if (g_pushing) g_engine->leaveChannelEx(push_conn());
        if (g_track != kInvalidTrack && g_media) g_media->destroyCustomAudioTrack(g_track);
    }
    g_capturing = false;
    g_paused = false;
    g_pause_dirty = false;
    g_track = kInvalidTrack;
    g_pushing = false;
    g_push_channel[0] = 0;
    g_push_uid = 0;
    InterlockedExchange(&g_push_kbps, 0);
    InterlockedExchange(&g_push_fps, 0);
    SecureZeroMemory(g_push_token, sizeof g_push_token);
    release_if_idle();
}

void cleanup_voice(bool leave) {
    InterlockedExchange(&g_voice_active_flag, 0);
    set_voice_cb(nullptr, nullptr, nullptr, nullptr, nullptr);
    if (g_engine) {
        if (leave) g_engine->leaveChannelEx(voice_conn());
        if (g_media) g_media->registerAudioFrameObserver(nullptr);
        if (g_voice_track != kInvalidTrack && g_media) g_media->destroyCustomAudioTrack(g_voice_track);
    }
    g_voice_track = kInvalidTrack;
    g_voice_stream_id = 0;
    g_voice_stream_ready = false;
    g_voice_active = false;
    g_voice_uid = 0;
    InterlockedExchange(&g_voice_muted, 0);
    InterlockedExchange(&g_voice_deafened, 0);
    InterlockedExchange(&g_v_rtt, 0);
    InterlockedExchange(&g_v_tx_kbps, 0);
    InterlockedExchange(&g_v_rx_kbps, 0);
    InterlockedExchange(&g_v_tx_loss, 0);
    InterlockedExchange(&g_v_rx_loss, 0);
    InterlockedExchange64(&g_v_pcm_in, 0);
    InterlockedExchange64(&g_v_pcm_out, 0);
    SecureZeroMemory(g_voice_token, sizeof g_voice_token);
    SecureZeroMemory(g_voice_channel, sizeof g_voice_channel);
    release_if_idle();
}

void stop_voice() { cleanup_voice(g_voice_active); }

bool monitor_rect(uint64_t id, rtc::Rectangle* out) {
    MONITORINFO mi;
    mi.cbSize = sizeof mi;
    if (!GetMonitorInfoW(reinterpret_cast<HMONITOR>(id), &mi)) return false;
    *out = rtc::Rectangle(mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right - mi.rcMonitor.left,
                          mi.rcMonitor.bottom - mi.rcMonitor.top);
    return true;
}

}

extern "C" int32_t agora_load(const uint16_t* dir, uint32_t* win32_error) {
    const wchar_t* d = reinterpret_cast<const wchar_t*>(dir);
    DWORD err = 0;
    int32_t rc = SHARE_OK;
    if (!SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_USER_DIRS) || !AddDllDirectory(d)) {
        err = GetLastError();
        rc = SHARE_ERR_LOAD;
    } else {
        wchar_t dll[MAX_PATH * 2];
        static const wchar_t kName[] = L"\\agora_rtc_sdk.dll";
        size_t n = lstrlenW(d);
        if (n + ARRAYSIZE(kName) > ARRAYSIZE(dll)) {
            err = ERROR_FILENAME_EXCED_RANGE;
            rc = SHARE_ERR_LOAD;
        } else {
            CopyMemory(dll, d, n * sizeof(wchar_t));
            CopyMemory(dll + n, kName, sizeof kName);
            HMODULE m = LoadLibraryExW(dll, nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
            if (!m) {
                err = GetLastError();
                rc = SHARE_ERR_LOAD;
            } else {
                g_create = reinterpret_cast<CreateEngineFn>(GetProcAddress(m, "createAgoraRtcEngine"));
                g_version = reinterpret_cast<VersionFn>(GetProcAddress(m, "getAgoraSdkVersion"));
                g_release = reinterpret_cast<ReleaseFn>(GetProcAddress(m, "?release@IRtcEngine@rtc@agora@@SAXP6AXXZ@Z"));
                if (!g_create || !g_version || !g_release) {
                    err = ERROR_PROC_NOT_FOUND;
                    rc = SHARE_ERR_LOAD;
                }
            }
        }
    }
    if (win32_error) *win32_error = err;
    return rc;
}

extern "C" const char* agora_version(void) {
    return g_version ? g_version(nullptr) : "";
}

extern "C" void agora_log(const char* file) {
    AcquireSRWLockExclusive(&g_lock);
    copy_str(g_log_file, sizeof g_log_file, file);
    ReleaseSRWLockExclusive(&g_lock);
}

extern "C" int32_t agora_watch_start(const volc_watch* w, volc_event_fn cb, volc_frame_fn frame, void* user,
                                     int32_t* sdk_rc) {
    int32_t rc = SHARE_OK;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    uid_t uid = 0, lv = 0;
    if (g_watching) {
        rc = SHARE_ERR_STATE;
    } else if (!parse_uid(w->uid, &uid) || !parse_uid(w->liver, &lv)) {
        rc = SHARE_ERR_SOURCE;
    } else {
        g_watch_uid = uid;
        InterlockedExchange(&g_liver, static_cast<LONG>(lv));
        copy_str(g_watch_token, sizeof g_watch_token, w->token);
        copy_str(g_watch_channel, sizeof g_watch_channel, w->room);
        InterlockedExchange(&g_watch_volume, static_cast<LONG>(w->volume));
        rc = ensure_engine(w->app_id, &raw);
        if (rc != SHARE_OK) {
            stop_watch();
        } else {
            set_watch_cb(cb, frame, user, g_watch_channel);
            raw = join_watch();
            if (raw != 0) {
                stop_watch();
                rc = SHARE_ERR_JOIN;
            } else {
                g_watching = true;
            }
        }
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_watch_rejoin(int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_watching) {
        clear_watch_vol_target();
        g_engine->leaveChannelEx(watch_conn());
        raw = join_watch();
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_JOIN;
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_watch_token(const char* token, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_watching) {
        copy_str(g_watch_token, sizeof g_watch_token, token);
        ChannelMediaOptions o;
        o.token = g_watch_token;
        raw = g_engine->updateChannelMediaOptionsEx(o, watch_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_TOKEN;
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_watch_volume(int32_t volume, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_watching) {
        InterlockedExchange(&g_watch_volume, static_cast<LONG>(volume));
        raw = g_engine->adjustUserPlaybackSignalVolumeEx(liver(), volume, watch_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_VOLUME;
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void agora_watch_stop(void) {
    AcquireSRWLockExclusive(&g_lock);
    if (g_watching) stop_watch();
    ReleaseSRWLockExclusive(&g_lock);
}

extern "C" int32_t agora_live_start(const volc_live* live, volc_event_fn cb, void* user, int32_t* sdk_rc) {
    int32_t rc = SHARE_OK;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    uid_t uid = 0;
    rtc::Rectangle screen;
    const bool window = live->source_kind == 1;
    if (g_pushing) {
        rc = SHARE_ERR_STATE;
    } else if (!parse_uid(live->uid, &uid) || (!window && !monitor_rect(live->source_id, &screen))) {
        rc = SHARE_ERR_SOURCE;
    } else {
        g_push_uid = uid;
        copy_str(g_push_token, sizeof g_push_token, live->token);
        copy_str(g_push_channel, sizeof g_push_channel, live->room);
        rc = ensure_engine(live->app_id, &raw);
        if (rc != SHARE_OK) {
            stop_push();
        } else {
            set_push_cb(cb, user);
            if (live->audio && g_media) {
                AudioTrackConfig tc;
                tc.enableLocalPlayback = false;
                g_track = g_media->createCustomAudioTrack(AUDIO_TRACK_MIXABLE, tc);
            }
            ChannelMediaOptions o;
            o.clientRoleType = CLIENT_ROLE_BROADCASTER;
            o.autoSubscribeAudio = false;
            o.autoSubscribeVideo = false;
            o.publishCameraTrack = false;
            o.publishMicrophoneTrack = false;
            o.publishScreenTrack = false;
            raw = g_engine->joinChannelEx(g_push_token, push_conn(), o, &g_push_handler);
            if (raw != 0) {
                stop_push();
                rc = SHARE_ERR_JOIN;
            } else {
                g_pushing = true;
                g_cap = ScreenCaptureParameters();
                g_cap.dimensions = VideoDimensions(live->width, live->height);
                g_cap.frameRate = live->frame_rate;
                g_cap.bitrate = live->max_kbps;
                g_cap.captureMouseCursor = true;
                g_cap.enableHighLight = true;
                g_cap.highLightColor = 0xFFFFD700;
                g_cap.highLightWidth = 5;
                raw = window ? g_engine->startScreenCaptureByWindowId(static_cast<int64_t>(live->source_id),
                                                                      rtc::Rectangle(), g_cap)
                             : g_engine->startScreenCaptureByScreenRect(screen, rtc::Rectangle(), g_cap);
                if (raw != 0) {
                    stop_push();
                    rc = SHARE_ERR_CAPTURE;
                } else {
                    g_capturing = true;
                }
            }
        }
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_publish(int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_pushing) {
        ChannelMediaOptions o;
        o.publishScreenTrack = true;
        if (g_track != kInvalidTrack) {
            o.publishCustomAudioTrack = true;
            o.publishCustomAudioTrackId = static_cast<int>(g_track);
        }
        raw = g_engine->updateChannelMediaOptionsEx(o, push_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_PUBLISH;
        if (raw == 0 && g_track != kInvalidTrack) {
            AcquireSRWLockExclusive(&g_cb_lock);
            g_audio = true;
            ReleaseSRWLockExclusive(&g_cb_lock);
        }
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_encoder(int32_t width, int32_t height, int32_t frame_rate, int32_t max_kbps, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_pushing && g_capturing) {
        g_cap.dimensions = VideoDimensions(width, height);
        g_cap.frameRate = frame_rate;
        g_cap.bitrate = max_kbps;
        raw = g_engine->updateScreenCaptureParameters(g_cap);
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_ENCODER;
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_token(const char* token, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_pushing) {
        copy_str(g_push_token, sizeof g_push_token, token);
        ChannelMediaOptions o;
        o.token = g_push_token;
        raw = g_engine->updateChannelMediaOptionsEx(o, push_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_TOKEN;
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void agora_live_stop(void) {
    AcquireSRWLockExclusive(&g_lock);
    if (g_pushing) stop_push();
    ReleaseSRWLockExclusive(&g_lock);
}

extern "C" int32_t agora_pause(int32_t paused, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_pushing) {
        rc = SHARE_OK;
        if ((paused != 0) != g_paused || g_pause_dirty) {
            const bool next = paused != 0;
            g_pause_dirty = true;
            const RtcConnection conn = push_conn();
            raw = g_engine->muteLocalVideoStreamEx(next, conn);
            if (raw == 0) {
                raw = g_engine->muteLocalAudioStreamEx(next, conn);
                if (raw != 0) {
                    const int rollback = g_engine->muteLocalVideoStreamEx(g_paused, conn);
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
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_own_start(volc_event_fn cb, volc_frame_fn frame, void* user, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (!g_own && g_engine && g_media && g_pushing && g_capturing) {
        set_ocb(cb, frame, user);
        raw = g_media->registerVideoFrameObserver(&g_own_observer);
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
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_own_key_frame(void) {
    AcquireSRWLockShared(&g_lock);
    const int32_t rc = g_own ? SHARE_OK : SHARE_ERR_STATE;
    ReleaseSRWLockShared(&g_lock);
    return rc;
}

extern "C" void agora_own_stop(void) {
    AcquireSRWLockExclusive(&g_lock);
    if (g_own) {
        g_own = false;
        if (g_media) g_media->registerVideoFrameObserver(nullptr);
        set_ocb(nullptr, nullptr, nullptr);
    }
    ReleaseSRWLockExclusive(&g_lock);
}

extern "C" int32_t agora_push_audio(const int16_t* pcm, int32_t frames, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    if (TryAcquireSRWLockShared(&g_lock)) {
        AcquireSRWLockShared(&g_cb_lock);
        const bool on = g_audio;
        ReleaseSRWLockShared(&g_cb_lock);
        if (on && g_media && g_pushing && g_track != kInvalidTrack) {
            IAudioFrameObserverBase::AudioFrame f;
            f.type = IAudioFrameObserverBase::FRAME_TYPE_PCM16;
            f.samplesPerChannel = frames;
            f.bytesPerSample = TWO_BYTES_PER_SAMPLE;
            f.channels = 2;
            f.samplesPerSec = 48000;
            f.buffer = const_cast<int16_t*>(pcm);
            raw = g_media->pushAudioFrame(&f, g_track);
            rc = raw == 0 ? SHARE_OK : SHARE_ERR_AUDIO;
        }
        ReleaseSRWLockShared(&g_lock);
    }
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_join(const agora_voice* cfg, volc_event_fn cb, agora_voice_pcm_fn pcm_cb,
                                    agora_voice_data_fn data_cb, void* user, int32_t* sdk_rc) {
    int32_t rc = SHARE_OK;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    uid_t uid = 0;
    if (!cfg || g_voice_active) {
        rc = SHARE_ERR_STATE;
    } else if (!parse_uid(cfg->uid, &uid) || !cfg->room || !*cfg->room) {
        rc = SHARE_ERR_SOURCE;
    } else {
        g_voice_uid = uid;
        copy_str(g_voice_channel, sizeof g_voice_channel, cfg->room);
        copy_str(g_voice_token, sizeof g_voice_token, cfg->token);
        rc = ensure_engine(cfg->app_id, &raw);
        if (rc != SHARE_OK) {
            stop_voice();
        } else {
            g_engine->enableAudio();
            g_engine->setPlaybackAudioFrameParameters(48000, 1, RAW_AUDIO_FRAME_OP_MODE_READ_WRITE, 480);
            g_engine->setPlaybackAudioFrameBeforeMixingParameters(48000, 1, 480);
            if (!g_media) {
                stop_voice();
                rc = SHARE_ERR_ENGINE;
            } else {
                raw = g_media->registerAudioFrameObserver(&g_audio_observer);
                if (raw != 0) {
                    stop_voice();
                    rc = SHARE_ERR_AUDIO;
                } else {
                    AudioTrackConfig tc;
                    tc.enableLocalPlayback = false;
                    tc.enableAudioProcessing = false;
                    g_voice_track = g_media->createCustomAudioTrack(AUDIO_TRACK_MIXABLE, tc);
                    if (g_voice_track == kInvalidTrack) {
                        stop_voice();
                        rc = SHARE_ERR_AUDIO;
                    } else {
                        set_voice_cb(cb, pcm_cb, data_cb, user, g_voice_channel);
                        g_voice_active = true;
                        InterlockedExchange(&g_voice_active_flag, 1);
                        InterlockedExchange(&g_voice_muted, 0);
                        InterlockedExchange(&g_voice_deafened, 0);
                        ChannelMediaOptions o;
                        o.clientRoleType = CLIENT_ROLE_BROADCASTER;
                        o.autoSubscribeAudio = true;
                        o.autoSubscribeVideo = false;
                        o.publishCameraTrack = false;
                        o.publishMicrophoneTrack = false;
                        o.publishScreenTrack = false;
                        o.publishCustomAudioTrack = true;
                        o.publishCustomAudioTrackId = static_cast<int>(g_voice_track);
                        o.enableAudioRecordingOrPlayout = true;
                        raw = g_engine->joinChannelEx(g_voice_token, voice_conn(), o, &g_voice_handler);
                        if (raw != 0) {
                            cleanup_voice(false);
                            rc = SHARE_ERR_JOIN;
                        } else {
                            g_engine->enableAudioVolumeIndicationEx(200, 3, true, voice_conn());
                            int sid = 0;
                            if (g_engine->createDataStreamEx(&sid, true, true, voice_conn()) == 0) {
                                g_voice_stream_id = sid;
                                g_voice_stream_ready = true;
                            }
                        }
                    }
                }
            }
        }
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void agora_voice_leave(void) {
    AcquireSRWLockExclusive(&g_lock);
    if (g_voice_active) stop_voice();
    ReleaseSRWLockExclusive(&g_lock);
}

extern "C" int32_t agora_voice_token(const char* token, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_voice_active && token) {
        copy_str(g_voice_token, sizeof g_voice_token, token);
        ChannelMediaOptions o;
        o.token = g_voice_token;
        raw = g_engine->updateChannelMediaOptionsEx(o, voice_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_TOKEN;
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_push_pcm(const int16_t* pcm, int32_t samples, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    if (TryAcquireSRWLockShared(&g_lock)) {
        if (g_voice_active && g_media && g_voice_track != kInvalidTrack && pcm && samples > 0) {
            if (InterlockedCompareExchange(&g_voice_muted, 0, 0) != 0) {
                rc = SHARE_OK;
            } else {
                int32_t off = 0;
                rc = SHARE_OK;
                while (off < samples) {
                    const int32_t chunk = (samples - off) >= 480 ? 480 : (samples - off);
                    IAudioFrameObserverBase::AudioFrame f;
                    f.type = IAudioFrameObserverBase::FRAME_TYPE_PCM16;
                    f.samplesPerChannel = chunk;
                    f.bytesPerSample = TWO_BYTES_PER_SAMPLE;
                    f.channels = 1;
                    f.samplesPerSec = 48000;
                    f.buffer = const_cast<int16_t*>(pcm + off);
                    raw = g_media->pushAudioFrame(&f, g_voice_track);
                    if (raw != 0) {
                        rc = SHARE_ERR_AUDIO;
                        break;
                    }
                    InterlockedIncrement64(&g_v_pcm_in);
                    off += chunk;
                }
            }
        }
        ReleaseSRWLockShared(&g_lock);
    }
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_set_mic_mute(int32_t muted, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_voice_active) {
        const bool m = muted != 0;
        InterlockedExchange(&g_voice_muted, m ? 1 : 0);
        const RtcConnection conn = voice_conn();
        raw = g_engine->muteLocalAudioStreamEx(m, conn);
        if (raw == 0 && g_voice_track != kInvalidTrack) {
            ChannelMediaOptions o;
            o.publishCustomAudioTrack = !m;
            o.publishCustomAudioTrackId = static_cast<int>(g_voice_track);
            raw = g_engine->updateChannelMediaOptionsEx(o, conn);
        }
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_AUDIO;
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_set_deafen(int32_t deafened, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_voice_active) {
        const bool d = deafened != 0;
        InterlockedExchange(&g_voice_deafened, d ? 1 : 0);
        raw = g_engine->muteAllRemoteAudioStreamsEx(d, voice_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_AUDIO;
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_send_data(const uint8_t* data, int32_t len, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&g_lock);
    if (g_engine && g_voice_active && data && len > 0) {
        const RtcConnection conn = voice_conn();
        if (!g_voice_stream_ready) {
            int sid = 0;
            raw = g_engine->createDataStreamEx(&sid, true, true, conn);
            if (raw == 0) {
                g_voice_stream_id = sid;
                g_voice_stream_ready = true;
            } else {
                rc = SHARE_ERR_DATA_STREAM;
            }
        }
        if (g_voice_stream_ready) {
            raw = g_engine->sendStreamMessageEx(g_voice_stream_id, reinterpret_cast<const char*>(data),
                                                static_cast<size_t>(len), conn);
            rc = raw == 0 ? SHARE_OK : SHARE_ERR_DATA_STREAM;
        }
    }
    ReleaseSRWLockExclusive(&g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void agora_telemetry(agora_telemetry_snapshot* out) {
    if (!out) return;
    AcquireSRWLockShared(&g_lock);
    out->pushing = g_pushing ? 1 : 0;
    out->watching = g_watching ? 1 : 0;
    out->voice_active = g_voice_active ? 1 : 0;
    out->voice_uid = static_cast<uint32_t>(g_voice_uid);
    ReleaseSRWLockShared(&g_lock);
    out->voice_rtt_ms = static_cast<int32_t>(InterlockedCompareExchange(&g_v_rtt, 0, 0));
    out->voice_tx_kbps = static_cast<int32_t>(InterlockedCompareExchange(&g_v_tx_kbps, 0, 0));
    out->voice_rx_kbps = static_cast<int32_t>(InterlockedCompareExchange(&g_v_rx_kbps, 0, 0));
    out->voice_tx_loss = static_cast<int32_t>(InterlockedCompareExchange(&g_v_tx_loss, 0, 0));
    out->voice_rx_loss = static_cast<int32_t>(InterlockedCompareExchange(&g_v_rx_loss, 0, 0));
    out->voice_pcm_in_frames = static_cast<uint64_t>(InterlockedCompareExchange64(&g_v_pcm_in, 0, 0));
    out->voice_pcm_out_frames = static_cast<uint64_t>(InterlockedCompareExchange64(&g_v_pcm_out, 0, 0));
    out->push_kbps = static_cast<int32_t>(InterlockedCompareExchange(&g_push_kbps, 0, 0));
    out->push_fps = static_cast<int32_t>(InterlockedCompareExchange(&g_push_fps, 0, 0));
    out->watch_kbps = static_cast<int32_t>(InterlockedCompareExchange(&g_watch_kbps, 0, 0));
}
