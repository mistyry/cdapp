#include "volc_internal.h"

using namespace bytertc;

namespace {

SRWLOCK g_lock = SRWLOCK_INIT;
HANDLE g_thread = nullptr;
DWORD g_thread_id = 0;

bool g_preview = false;
char g_log_dir[MAX_PATH * 3] = {0};
char g_app_id[64] = {0};

struct Call {
    void (*fn)(void*);
    void* ctx;
    HANDLE done;
};

DWORD WINAPI sdk_thread(LPVOID ready) {
    MSG msg;
    PeekMessageW(&msg, nullptr, WM_USER, WM_USER, PM_NOREMOVE);
    SetEvent(static_cast<HANDLE>(ready));
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (msg.hwnd == nullptr && msg.message == volc_internal::WM_VOLC_CALL) {
            auto* call = reinterpret_cast<Call*>(msg.lParam);
            call->fn(call->ctx);
            SetEvent(call->done);
            continue;
        }
        if (msg.hwnd == nullptr && msg.message == volc_internal::WM_VOLC_PEER) {
            char* uid = reinterpret_cast<char*>(msg.lParam);
            if (volc_internal::g_room && volc_internal::g_paused)
                volc_internal::g_room->sendUserMessage(uid, volc_internal::kMuteVideo, kMessageConfigReliableOrdered);
            HeapFree(GetProcessHeap(), 0, uid);
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    return 0;
}

void apply_log() {
    if (!g_log_dir[0]) return;
    LogConfig lc;
    lc.log_path = g_log_dir;
    lc.log_level = LocalLogLevel::kWarning;
    setLogConfig(lc);
}

void destroy_engine() {
    if (!volc_internal::g_video) return;
    AcquireSRWLockExclusive(&volc_internal::g_engine_lock);
    volc_internal::g_video = nullptr;
    volc_internal::g_audio = false;
    ReleaseSRWLockExclusive(&volc_internal::g_engine_lock);
    destroyRTCVideo();
    g_app_id[0] = 0;
}

void load_on_sdk(const wchar_t* dir, int32_t& rc, DWORD& err) {
    if (!SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_USER_DIRS) ||
        !AddDllDirectory(dir)) {
        err = GetLastError();
        rc = SHARE_ERR_LOAD;
        return;
    }
    wchar_t dll[MAX_PATH * 2];
    size_t n = lstrlenW(dir);
    static const wchar_t kName[] = L"\\VolcEngineRTC.dll";
    if (n + ARRAYSIZE(kName) > ARRAYSIZE(dll)) {
        err = ERROR_FILENAME_EXCED_RANGE;
        rc = SHARE_ERR_LOAD;
        return;
    }
    CopyMemory(dll, dir, n * sizeof(wchar_t));
    CopyMemory(dll + n, kName, sizeof kName);
    if (!LoadLibraryExW(dll, nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)) {
        err = GetLastError();
        rc = SHARE_ERR_LOAD;
        return;
    }
    rc = SHARE_OK;
}

constexpr char kPreviewAppId[] = "000000000000000000000000";

template <class F>
bool with_engine(F& f) {
    bool temp = volc_internal::g_video == nullptr;
    if (temp && !volc_internal::engine_for(kPreviewAppId)) return false;
    f(volc_internal::g_video);
    if (temp) volc_internal::release_engine();
    return true;
}

uint8_t clamp8(int v) { return static_cast<uint8_t>(v < 0 ? 0 : (v > 255 ? 255 : v)); }

bool to_bgra(IVideoFrame* fr, uint8_t* out, int32_t w, int32_t h) {
    switch (fr->pixelFormat()) {
        case kVideoPixelFormatBGRA:
        case kVideoPixelFormatRGBA:
        case kVideoPixelFormatARGB: {
            int b = 0, g = 1, r = 2;
            if (fr->pixelFormat() == kVideoPixelFormatRGBA) {
                b = 2;
                r = 0;
            }
            const uint8_t* src = fr->getPlaneData(0);
            const int stride = fr->getPlaneStride(0);
            for (int32_t y = 0; y < h; y++) {
                const uint8_t* s = src + static_cast<size_t>(y) * stride;
                uint8_t* d = out + static_cast<size_t>(y) * w * 4;
                for (int32_t x = 0; x < w; x++, s += 4, d += 4) {
                    d[0] = s[b];
                    d[1] = s[g];
                    d[2] = s[r];
                    d[3] = 255;
                }
            }
            return true;
        }
        case kVideoPixelFormatI420: {
            const uint8_t* py = fr->getPlaneData(0);
            const uint8_t* pu = fr->getPlaneData(1);
            const uint8_t* pv = fr->getPlaneData(2);
            const int sy = fr->getPlaneStride(0), su = fr->getPlaneStride(1), sv = fr->getPlaneStride(2);
            for (int32_t y = 0; y < h; y++) {
                uint8_t* d = out + static_cast<size_t>(y) * w * 4;
                for (int32_t x = 0; x < w; x++, d += 4) {
                    const int c = py[y * sy + x] - 16;
                    const int u = pu[(y / 2) * su + x / 2] - 128;
                    const int v = pv[(y / 2) * sv + x / 2] - 128;
                    d[0] = clamp8((298 * c + 516 * u + 128) >> 8);
                    d[1] = clamp8((298 * c - 100 * u - 208 * v + 128) >> 8);
                    d[2] = clamp8((298 * c + 409 * v + 128) >> 8);
                    d[3] = 255;
                }
            }
            return true;
        }
        default:
            return false;
    }
}

}

namespace volc_internal {

SRWLOCK g_engine_lock = SRWLOCK_INIT;
IRTCVideo* g_video = nullptr;
bool g_audio = false;

DWORD sdk_thread_id() {
    AcquireSRWLockShared(&g_lock);
    DWORD tid = g_thread_id;
    ReleaseSRWLockShared(&g_lock);
    return tid;
}

bool run_on_sdk(void (*fn)(void*), void* ctx) {
    DWORD tid = sdk_thread_id();
    if (tid == 0) return false;
    if (GetCurrentThreadId() == tid) {
        fn(ctx);
        return true;
    }
    Call call{fn, ctx, CreateEventW(nullptr, TRUE, FALSE, nullptr)};
    if (!call.done) return false;
    bool ok = PostThreadMessageW(tid, WM_VOLC_CALL, 0, reinterpret_cast<LPARAM>(&call)) != 0;
    if (ok) WaitForSingleObject(call.done, INFINITE);
    CloseHandle(call.done);
    return ok;
}

void copy_str(char* dst, size_t cap, const char* src) {
    if (!src) {
        dst[0] = 0;
        return;
    }
    lstrcpynA(dst, src, static_cast<int>(cap));
}

void release_engine() {
    if (!g_room && !g_watch_room && !g_preview) destroy_engine();
}

IRTCVideo* engine_for(const char* app_id) {
    if (g_video && lstrcmpA(g_app_id, app_id) != 0) {
        if (g_room || g_watch_room) return nullptr;
        destroy_engine();
    }
    if (!g_video) {
        apply_log();
        g_video = createRTCVideo(app_id, video_handler(), "{}");
        if (!g_video) return nullptr;
        lstrcpynA(g_app_id, app_id, sizeof g_app_id);
        g_video->registerRemoteEncodedVideoFrameObserver(encoded_observer());
        if (g_own) g_video->registerLocalEncodedVideoFrameObserver(local_observer());
    }
    return g_video;
}

void close_preview() {
    if (!g_preview) return;
    g_preview = false;
    release_engine();
}

}

extern "C" int32_t volc_start(void) {
    AcquireSRWLockExclusive(&g_lock);
    int32_t rc = SHARE_OK;
    if (!g_thread) {
        HANDLE ready = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        DWORD tid = 0;
        HANDLE th = ready ? CreateThread(nullptr, 0, sdk_thread, ready, 0, &tid) : nullptr;
        if (th) {
            WaitForSingleObject(ready, INFINITE);
            g_thread = th;
            g_thread_id = tid;
        } else {
            rc = VOLC_ERR_THREAD;
        }
        if (ready) CloseHandle(ready);
    }
    ReleaseSRWLockExclusive(&g_lock);
    return rc;
}

extern "C" void volc_stop(void) {
    auto f = [] {
        volc_internal::watch_teardown();
        volc_internal::teardown();
        volc_internal::close_preview();
    };
    volc_internal::on_sdk(f);
    AcquireSRWLockExclusive(&g_lock);
    HANDLE th = g_thread;
    DWORD tid = g_thread_id;
    g_thread = nullptr;
    g_thread_id = 0;
    ReleaseSRWLockExclusive(&g_lock);
    if (!th) return;
    PostThreadMessageW(tid, WM_QUIT, 0, 0);
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
}

extern "C" int32_t volc_load(const uint16_t* dir, uint32_t* win32_error) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    DWORD err = 0;
    auto f = [&] { load_on_sdk(reinterpret_cast<const wchar_t*>(dir), rc, err); };
    volc_internal::on_sdk(f);
    if (win32_error) *win32_error = err;
    return rc;
}

extern "C" const char* volc_version(void) {
    const char* v = nullptr;
    auto f = [&] { v = getSDKVersion(); };
    volc_internal::on_sdk(f);
    return v;
}

extern "C" int32_t volc_log(const char* dir) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    auto f = [&] {
        volc_internal::copy_str(g_log_dir, sizeof g_log_dir, dir);
        CreateDirectoryA(g_log_dir, nullptr);
        rc = SHARE_OK;
    };
    volc_internal::on_sdk(f);
    return rc;
}

extern "C" int32_t volc_sources(volc_source* out, int32_t cap) {
    int32_t total = SHARE_ERR_NOT_STARTED;
    auto f = [&] {
        auto list_all = [&](IRTCVideo* v) {
            IScreenCaptureSourceList* list = v->getScreenCaptureSourceList();
            total = list ? list->getCount() : 0;
            for (int32_t i = 0; list && i < total && i < cap; i++) {
                ScreenCaptureSourceInfo s = list->getSourceInfo(i);
                volc_source& o = out[i];
                o.kind = static_cast<int32_t>(s.type);
                o.id = reinterpret_cast<uint64_t>(s.source_id);
                o.pid = s.pid;
                o.primary = s.primary_monitor ? 1 : 0;
                o.x = s.region_rect.x;
                o.y = s.region_rect.y;
                o.width = s.region_rect.width;
                o.height = s.region_rect.height;
                volc_internal::copy_str(o.name, sizeof o.name, s.source_name);
                volc_internal::copy_str(o.application, sizeof o.application, s.application);
            }
            if (list) list->release();
        };
        if (!with_engine(list_all)) total = SHARE_ERR_ENGINE;
    };
    volc_internal::on_sdk(f);
    return total;
}

extern "C" int32_t volc_thumbnail(int32_t kind, uint64_t id, int32_t max_w, int32_t max_h, uint8_t* out,
                                  int32_t* w, int32_t* h) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    auto f = [&] {
        auto shot = [&](IRTCVideo* v) {
            IVideoFrame* fr = v->getThumbnail(static_cast<ScreenCaptureSourceType>(kind),
                                              reinterpret_cast<view_t>(id), max_w, max_h);
            if (!fr) {
                rc = SHARE_ERR_SOURCE;
                return;
            }
            const int32_t fw = fr->width(), fh = fr->height();
            if (fw <= 0 || fh <= 0 || fw > max_w || fh > max_h || !to_bgra(fr, out, fw, fh)) {
                rc = SHARE_ERR_SOURCE;
            } else {
                *w = fw;
                *h = fh;
                rc = SHARE_OK;
            }
            fr->release();
        };
        if (!with_engine(shot)) rc = SHARE_ERR_ENGINE;
    };
    volc_internal::on_sdk(f);
    return rc;
}

extern "C" int32_t volc_preview_open(void) {
    int32_t rc = SHARE_ERR_NOT_STARTED;
    auto f = [&] {
        if (!volc_internal::g_video && !volc_internal::engine_for(kPreviewAppId)) {
            rc = SHARE_ERR_ENGINE;
            return;
        }
        g_preview = true;
        rc = SHARE_OK;
    };
    volc_internal::on_sdk(f);
    return rc;
}

extern "C" void volc_preview_close(void) {
    auto f = [] { volc_internal::close_preview(); };
    volc_internal::on_sdk(f);
}
