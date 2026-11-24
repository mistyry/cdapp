#include "agora_internal.h"

using namespace agora;
using namespace agora::rtc;
using namespace agora::media;

namespace {

volatile LONG g_voice_active_flag = 0;
char g_voice_token[1024] = {0};
char g_voice_channel[256] = {0};
track_id_t g_voice_track = agora_internal::kInvalidTrack;
int g_voice_stream_id = 0;
bool g_voice_stream_ready = false;
volatile LONG g_voice_muted = 0;
volatile LONG g_voice_deafened = 0;

SRWLOCK g_vcb_lock = SRWLOCK_INIT;
volc_event_fn g_voice_cb = nullptr;
agora_voice_pcm_fn g_voice_pcm_cb = nullptr;
agora_voice_data_fn g_voice_data_cb = nullptr;
void* g_voice_user = nullptr;
char g_voice_cb_channel[256] = {0};

void vemit(int32_t kind, int32_t a = 0, int32_t b = 0, int32_t c = 0, int32_t d = 0) {
    AcquireSRWLockShared(&g_vcb_lock);
    if (g_voice_cb) g_voice_cb(g_voice_user, kind, a, b, c, d);
    ReleaseSRWLockShared(&g_vcb_lock);
}

void set_voice_cb(volc_event_fn cb, agora_voice_pcm_fn pcm_cb, agora_voice_data_fn data_cb, void* user,
                  const char* channel) {
    AcquireSRWLockExclusive(&g_vcb_lock);
    g_voice_cb = cb;
    g_voice_pcm_cb = pcm_cb;
    g_voice_data_cb = data_cb;
    g_voice_user = user;
    agora_internal::copy_str(g_voice_cb_channel, sizeof g_voice_cb_channel, channel);
    ReleaseSRWLockExclusive(&g_vcb_lock);
}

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
        InterlockedExchange(&agora_internal::g_v_rtt, static_cast<LONG>(s.lastmileDelay));
        InterlockedExchange(&agora_internal::g_v_tx_kbps, static_cast<LONG>(s.txAudioKBitRate));
        InterlockedExchange(&agora_internal::g_v_rx_kbps, static_cast<LONG>(s.rxAudioKBitRate));
        InterlockedExchange(&agora_internal::g_v_tx_loss, static_cast<LONG>(s.txPacketLossRate));
        InterlockedExchange(&agora_internal::g_v_rx_loss, static_cast<LONG>(s.rxPacketLossRate));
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
            InterlockedIncrement64(&agora_internal::g_v_pcm_out);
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

RtcConnection voice_conn() { return RtcConnection(g_voice_channel, agora_internal::g_voice_uid); }

void cleanup_voice(bool leave) {
    InterlockedExchange(&g_voice_active_flag, 0);
    set_voice_cb(nullptr, nullptr, nullptr, nullptr, nullptr);
    if (agora_internal::g_engine) {
        if (leave) agora_internal::g_engine->leaveChannelEx(voice_conn());
        if (agora_internal::g_media) agora_internal::g_media->registerAudioFrameObserver(nullptr);
        if (g_voice_track != agora_internal::kInvalidTrack && agora_internal::g_media)
            agora_internal::g_media->destroyCustomAudioTrack(g_voice_track);
    }
    g_voice_track = agora_internal::kInvalidTrack;
    g_voice_stream_id = 0;
    g_voice_stream_ready = false;
    agora_internal::g_voice_active = false;
    agora_internal::g_voice_uid = 0;
    InterlockedExchange(&g_voice_muted, 0);
    InterlockedExchange(&g_voice_deafened, 0);
    InterlockedExchange(&agora_internal::g_v_rtt, 0);
    InterlockedExchange(&agora_internal::g_v_tx_kbps, 0);
    InterlockedExchange(&agora_internal::g_v_rx_kbps, 0);
    InterlockedExchange(&agora_internal::g_v_tx_loss, 0);
    InterlockedExchange(&agora_internal::g_v_rx_loss, 0);
    InterlockedExchange64(&agora_internal::g_v_pcm_in, 0);
    InterlockedExchange64(&agora_internal::g_v_pcm_out, 0);
    SecureZeroMemory(g_voice_token, sizeof g_voice_token);
    SecureZeroMemory(g_voice_channel, sizeof g_voice_channel);
    agora_internal::release_if_idle();
}

void stop_voice() { cleanup_voice(agora_internal::g_voice_active); }

}

namespace agora_internal {

bool g_voice_active = false;
uid_t g_voice_uid = 0;
volatile LONG g_v_rtt = 0;
volatile LONG g_v_tx_kbps = 0;
volatile LONG g_v_rx_kbps = 0;
volatile LONG g_v_tx_loss = 0;
volatile LONG g_v_rx_loss = 0;
volatile LONGLONG g_v_pcm_in = 0;
volatile LONGLONG g_v_pcm_out = 0;

}

extern "C" int32_t agora_voice_join(const agora_voice* cfg, volc_event_fn cb, agora_voice_pcm_fn pcm_cb,
                                    agora_voice_data_fn data_cb, void* user, int32_t* sdk_rc) {
    int32_t rc = SHARE_OK;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    uid_t uid = 0;
    if (!cfg || agora_internal::g_voice_active) {
        rc = SHARE_ERR_STATE;
    } else if (!agora_internal::parse_uid(cfg->uid, &uid) || !cfg->room || !*cfg->room) {
        rc = SHARE_ERR_SOURCE;
    } else {
        agora_internal::g_voice_uid = uid;
        agora_internal::copy_str(g_voice_channel, sizeof g_voice_channel, cfg->room);
        agora_internal::copy_str(g_voice_token, sizeof g_voice_token, cfg->token);
        rc = agora_internal::ensure_engine(cfg->app_id, &raw);
        if (rc != SHARE_OK) {
            stop_voice();
        } else {
            agora_internal::g_engine->enableAudio();
            agora_internal::g_engine->setPlaybackAudioFrameParameters(48000, 1, RAW_AUDIO_FRAME_OP_MODE_READ_WRITE,
                                                                      480);
            agora_internal::g_engine->setPlaybackAudioFrameBeforeMixingParameters(48000, 1, 480);
            if (!agora_internal::g_media) {
                stop_voice();
                rc = SHARE_ERR_ENGINE;
            } else {
                raw = agora_internal::g_media->registerAudioFrameObserver(&g_audio_observer);
                if (raw != 0) {
                    stop_voice();
                    rc = SHARE_ERR_AUDIO;
                } else {
                    AudioTrackConfig tc;
                    tc.enableLocalPlayback = false;
                    tc.enableAudioProcessing = false;
                    g_voice_track = agora_internal::g_media->createCustomAudioTrack(AUDIO_TRACK_MIXABLE, tc);
                    if (g_voice_track == agora_internal::kInvalidTrack) {
                        stop_voice();
                        rc = SHARE_ERR_AUDIO;
                    } else {
                        set_voice_cb(cb, pcm_cb, data_cb, user, g_voice_channel);
                        agora_internal::g_voice_active = true;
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
                        raw = agora_internal::g_engine->joinChannelEx(g_voice_token, voice_conn(), o, &g_voice_handler);
                        if (raw != 0) {
                            cleanup_voice(false);
                            rc = SHARE_ERR_JOIN;
                        } else {
                            agora_internal::g_engine->enableAudioVolumeIndicationEx(200, 3, true, voice_conn());
                            int sid = 0;
                            if (agora_internal::g_engine->createDataStreamEx(&sid, true, true, voice_conn()) == 0) {
                                g_voice_stream_id = sid;
                                g_voice_stream_ready = true;
                            }
                        }
                    }
                }
            }
        }
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" void agora_voice_leave(void) {
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_voice_active) stop_voice();
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
}

extern "C" int32_t agora_voice_token(const char* token, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_voice_active && token) {
        agora_internal::copy_str(g_voice_token, sizeof g_voice_token, token);
        ChannelMediaOptions o;
        o.token = g_voice_token;
        raw = agora_internal::g_engine->updateChannelMediaOptionsEx(o, voice_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_TOKEN;
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_push_pcm(const int16_t* pcm, int32_t samples, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    if (TryAcquireSRWLockShared(&agora_internal::g_lock)) {
        if (agora_internal::g_voice_active && agora_internal::g_media &&
            g_voice_track != agora_internal::kInvalidTrack && pcm && samples > 0) {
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
                    raw = agora_internal::g_media->pushAudioFrame(&f, g_voice_track);
                    if (raw != 0) {
                        rc = SHARE_ERR_AUDIO;
                        break;
                    }
                    InterlockedIncrement64(&agora_internal::g_v_pcm_in);
                    off += chunk;
                }
            }
        }
        ReleaseSRWLockShared(&agora_internal::g_lock);
    }
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_set_mic_mute(int32_t muted, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_voice_active) {
        const bool m = muted != 0;
        InterlockedExchange(&g_voice_muted, m ? 1 : 0);
        const RtcConnection conn = voice_conn();
        raw = agora_internal::g_engine->muteLocalAudioStreamEx(m, conn);
        if (raw == 0 && g_voice_track != agora_internal::kInvalidTrack) {
            ChannelMediaOptions o;
            o.publishCustomAudioTrack = !m;
            o.publishCustomAudioTrackId = static_cast<int>(g_voice_track);
            raw = agora_internal::g_engine->updateChannelMediaOptionsEx(o, conn);
        }
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_AUDIO;
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_set_deafen(int32_t deafened, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_voice_active) {
        const bool d = deafened != 0;
        InterlockedExchange(&g_voice_deafened, d ? 1 : 0);
        raw = agora_internal::g_engine->muteAllRemoteAudioStreamsEx(d, voice_conn());
        rc = raw == 0 ? SHARE_OK : SHARE_ERR_AUDIO;
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}

extern "C" int32_t agora_voice_send_data(const uint8_t* data, int32_t len, int32_t* sdk_rc) {
    int32_t rc = SHARE_ERR_STATE;
    int raw = 0;
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    if (agora_internal::g_engine && agora_internal::g_voice_active && data && len > 0) {
        const RtcConnection conn = voice_conn();
        if (!g_voice_stream_ready) {
            int sid = 0;
            raw = agora_internal::g_engine->createDataStreamEx(&sid, true, true, conn);
            if (raw == 0) {
                g_voice_stream_id = sid;
                g_voice_stream_ready = true;
            } else {
                rc = SHARE_ERR_DATA_STREAM;
            }
        }
        if (g_voice_stream_ready) {
            raw = agora_internal::g_engine->sendStreamMessageEx(g_voice_stream_id, reinterpret_cast<const char*>(data),
                                                                static_cast<size_t>(len), conn);
            rc = raw == 0 ? SHARE_OK : SHARE_ERR_DATA_STREAM;
        }
    }
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
    if (sdk_rc) *sdk_rc = raw;
    return rc;
}
