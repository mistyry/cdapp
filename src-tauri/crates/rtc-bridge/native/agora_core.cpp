#include "agora_internal.h"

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

char g_engine_app_id[128] = {0};
char g_log_file[MAX_PATH * 3] = {0};

void release_engine_now() {
    if (!agora_internal::g_engine) return;
    if (agora_internal::g_media) {
        agora_internal::g_media->registerAudioFrameObserver(nullptr);
        agora_internal::g_media->registerVideoEncodedFrameObserver(nullptr);
    }
    agora_internal::g_media = nullptr;
    g_release(nullptr);
    agora_internal::g_engine = nullptr;
    g_engine_app_id[0] = 0;
}

}

namespace agora_internal {

SRWLOCK g_lock = SRWLOCK_INIT;
IRtcEngineEx* g_engine = nullptr;
IMediaEngine* g_media = nullptr;
SRWLOCK g_cb_lock = SRWLOCK_INIT;

void copy_str(char* dst, size_t cap, const char* src) {
    lstrcpynA(dst, src ? src : "", static_cast<int>(cap));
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
    ctx.eventHandler = init_handler();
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
    if (g_media) g_media->registerVideoEncodedFrameObserver(encoded_observer());
    return SHARE_OK;
}

void release_if_idle() {
    if (g_pushing || g_watching || g_voice_active || !g_engine) return;
    release_engine_now();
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
    AcquireSRWLockExclusive(&agora_internal::g_lock);
    agora_internal::copy_str(g_log_file, sizeof g_log_file, file);
    ReleaseSRWLockExclusive(&agora_internal::g_lock);
}

extern "C" void agora_telemetry(agora_telemetry_snapshot* out) {
    if (!out) return;
    AcquireSRWLockShared(&agora_internal::g_lock);
    out->pushing = agora_internal::g_pushing ? 1 : 0;
    out->watching = agora_internal::g_watching ? 1 : 0;
    out->voice_active = agora_internal::g_voice_active ? 1 : 0;
    out->voice_uid = static_cast<uint32_t>(agora_internal::g_voice_uid);
    ReleaseSRWLockShared(&agora_internal::g_lock);
    out->voice_rtt_ms = static_cast<int32_t>(InterlockedCompareExchange(&agora_internal::g_v_rtt, 0, 0));
    out->voice_tx_kbps = static_cast<int32_t>(InterlockedCompareExchange(&agora_internal::g_v_tx_kbps, 0, 0));
    out->voice_rx_kbps = static_cast<int32_t>(InterlockedCompareExchange(&agora_internal::g_v_rx_kbps, 0, 0));
    out->voice_tx_loss = static_cast<int32_t>(InterlockedCompareExchange(&agora_internal::g_v_tx_loss, 0, 0));
    out->voice_rx_loss = static_cast<int32_t>(InterlockedCompareExchange(&agora_internal::g_v_rx_loss, 0, 0));
    out->voice_pcm_in_frames = static_cast<uint64_t>(InterlockedCompareExchange64(&agora_internal::g_v_pcm_in, 0, 0));
    out->voice_pcm_out_frames = static_cast<uint64_t>(InterlockedCompareExchange64(&agora_internal::g_v_pcm_out, 0, 0));
    out->push_kbps = static_cast<int32_t>(InterlockedCompareExchange(&agora_internal::g_push_kbps, 0, 0));
    out->push_fps = static_cast<int32_t>(InterlockedCompareExchange(&agora_internal::g_push_fps, 0, 0));
    out->watch_kbps = static_cast<int32_t>(InterlockedCompareExchange(&agora_internal::g_watch_kbps, 0, 0));
}
