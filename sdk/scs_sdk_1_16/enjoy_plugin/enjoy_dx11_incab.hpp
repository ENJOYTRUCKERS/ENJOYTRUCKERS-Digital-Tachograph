#pragma once

#include <cstdint>
#include <cstddef>

namespace enjoy_dx11 {

constexpr uint32_t kFrameMagic = 0x454A5453u; // "EJTS"
constexpr uint32_t kInputMagic = 0x454A494Eu; // "EJIN"
constexpr uint32_t kIpcVersion = 1u;
constexpr uint32_t kFrameWidth = 800u;
constexpr uint32_t kFrameHeight = 480u;
constexpr uint32_t kFrameStride = kFrameWidth * 4u;
constexpr uint32_t kFrameBytes = kFrameWidth * kFrameHeight * 4u;
constexpr uint32_t kInputRingSize = 32u;

constexpr uint32_t kFlagNavEmbedEnabled = 1u << 0;
constexpr uint32_t kFlagExtraScreenHint = 1u << 1;
constexpr uint32_t kFlagPoweredOff = 1u << 2;
constexpr uint32_t kFlagNightDimmer = 1u << 3;

// Diagnostic compatibility flags written to SharedFrameHeader::reserved[0]
constexpr uint32_t kCompatOverwolfDetected = 1u << 0;
constexpr uint32_t kCompatDx11Faulted = 1u << 1;
constexpr uint32_t kCompatHookDelayed = 1u << 2;
constexpr uint32_t kCompatWarmupDone = 1u << 3;
constexpr uint32_t kCompatThirdPartyOverlay = 1u << 4;
constexpr uint32_t kCompatSafeSkipped = 1u << 5;

// Third-party overlay detection bitmask written to SharedFrameHeader::reserved[5]
constexpr uint32_t kOverlayMaskOverwolf = 1u << 0;
constexpr uint32_t kOverlayMaskTruckersMp = 1u << 1;
constexpr uint32_t kOverlayMaskReShade = 1u << 2;
constexpr uint32_t kOverlayMaskObs = 1u << 3;
constexpr uint32_t kOverlayMaskRtss = 1u << 4;
constexpr uint32_t kOverlayMaskDiscord = 1u << 5;
constexpr uint32_t kOverlayMaskSteam = 1u << 6;
constexpr uint32_t kOverlayMaskSpecialK = 1u << 7;

constexpr uint32_t kInputMove = 1u;
constexpr uint32_t kInputDown = 2u;
constexpr uint32_t kInputUp = 3u;
constexpr uint32_t kInputWheel = 4u;

#pragma pack(push, 1)
struct SharedFrameHeader {
    uint32_t magic;
    uint32_t version;
    uint32_t width;
    uint32_t height;
    uint32_t frame_seq;
    uint32_t active_slot;
    uint32_t flags;
    int32_t desired_rt_index;
    uint64_t game_heartbeat_ms;
    uint32_t dx11_hook_active;
    uint32_t detected_rt_count;
    uint32_t active_rt_width;
    uint32_t active_rt_height;
    int32_t active_rt_index;
    uint32_t extra_visible;
    uint32_t placement_mode;
    uint32_t touch_mode;
    uint32_t nav_cycle_seq;
    uint32_t extra_reset_seq;
    uint32_t om_hook_hits;
    uint32_t nav_draw_count;
    uint32_t reserved[6];
};

struct SharedFrameBuffer {
    SharedFrameHeader header;
    uint8_t pixels[2][kFrameBytes];
};

struct SharedInputEvent {
    uint32_t seq;
    uint32_t kind;
    float x_norm;
    float y_norm;
    int32_t wheel_delta;
};

struct SharedInputRing {
    uint32_t magic;
    uint32_t write_seq;
    SharedInputEvent events[kInputRingSize];
};
#pragma pack(pop)

static_assert(sizeof(SharedFrameHeader) == 112, "SharedFrameHeader must be 112 bytes");
static_assert(sizeof(SharedInputEvent) == 20, "SharedInputEvent must be 20 bytes");
static_assert(sizeof(SharedInputRing) == 648, "SharedInputRing must be 648 bytes");

// Renderer backend abstraction for DX11 (current) and future DX12 / Vulkan / OpenGL support
// Enables stable native in-cab embedding across SP, Convoy, HaulMP, and TruckersMP.
enum class RenderBackendKind : uint32_t {
    DirectX11 = 1,
    DirectX12 = 2,
    Vulkan = 3,
    OpenGL = 4,
};

struct IRenderBackend {
    virtual ~IRenderBackend() = default;
    virtual RenderBackendKind kind() const = 0;
    virtual bool is_active() const = 0;
};

// Inverse bilinear / perspective-aware UV helper for tilted 3D in-cab touch screens
inline bool InverseProjectTouchUv(
    float cursor_x,
    float cursor_y,
    float rect_left,
    float rect_top,
    float rect_w,
    float rect_h,
    float tilt_x_deg,
    float tilt_y_deg,
    float* out_u,
    float* out_v) {
    if (rect_w <= 1.0f || rect_h <= 1.0f || !out_u || !out_v) return false;
    float u = (cursor_x - rect_left) / rect_w;
    float v = (cursor_y - rect_top) / rect_h;
    // Perspective foreshortening compensation for small yaw/pitch tilts
    const float rad_x = tilt_x_deg * 0.0174532925f;
    const float rad_y = tilt_y_deg * 0.0174532925f;
    const float cu = u - 0.5f;
    const float cv = v - 0.5f;
    const float denom = 1.0f + cu * 0.25f * static_cast<float>(rad_y) + cv * 0.25f * static_cast<float>(rad_x);
    if (denom <= 0.1f) return false;
    *out_u = (cu / denom) + 0.5f;
    *out_v = (cv / denom) + 0.5f;
    return (*out_u >= 0.0f && *out_u <= 1.0f && *out_v >= 0.0f && *out_v <= 1.0f);
}

inline bool IsPowerOfTwo(uint32_t v) {
    return v > 0u && (v & (v - 1u)) == 0u;
}

inline bool IsKnownFixedNavSize(uint32_t w, uint32_t h) {
    return (w == 800u && h == 480u) || (w == 640u && h == 360u);
}

inline bool IsBackbufferOrFraction(uint32_t w, uint32_t h, uint32_t bb_w, uint32_t bb_h) {
    if (bb_w == 0u || bb_h == 0u) {
        return false;
    }
    if (w == bb_w && h == bb_h) {
        return true;
    }
    if ((IsPowerOfTwo(w) && IsPowerOfTwo(h)) || IsKnownFixedNavSize(w, h)) {
        return false;
    }
    auto abs_diff = [](uint32_t a, uint32_t b) -> uint32_t {
        return a > b ? (a - b) : (b - a);
    };
    const uint32_t divs[3] = { 2u, 4u, 8u };
    for (uint32_t d : divs) {
        const uint32_t fw = bb_w / d;
        const uint32_t fh = bb_h / d;
        if (fw > 0u && fh > 0u && abs_diff(w, fw) <= 2u && abs_diff(h, fh) <= 2u) {
            return true;
        }
    }
    return false;
}

inline uint32_t ScoreNavRtCandidate(
    uint32_t w,
    uint32_t h,
    uint32_t bb_w,
    uint32_t bb_h,
    uint32_t mip_levels,
    uint32_t sample_count,
    uint32_t array_size,
    bool has_srv_bind,
    bool format_ok,
    bool has_dsv) {
    if (!format_ok || !has_srv_bind || sample_count != 1u || array_size != 1u || mip_levels == 0u) {
        return 0u;
    }
    if (w < 192u || w > 2048u || h < 96u || h > 1024u) {
        return 0u;
    }
    if (IsBackbufferOrFraction(w, h, bb_w, bb_h)) {
        return 0u;
    }

    int32_t score = 100;
    // Strongly prefer 2D UI passes (no DSV bound) over 3D mirror/camera passes (DSV bound)
    if (!has_dsv) {
        score += 400;
    } else {
        score -= 250;
    }
    if (IsPowerOfTwo(w) && IsPowerOfTwo(h)) {
        score += 50;
    }
    if (w == 512u && h == 256u) {
        score += 180;
    } else if (w == 1024u && h == 512u) {
        score += 160;
    } else if ((w == 800u && h == 480u) || (w == 640u && h == 360u)) {
        score += 150;
    } else if (w == 512u && h == 512u) {
        score += 130;
    } else if (w == 1024u && h == 256u) {
        score += 120;
    } else if ((w == 256u && h == 128u) || (w == 256u && h == 256u)) {
        score += 60;
    }

    if (w >= h && w <= (h * 4u)) {
        score += 40;
    } else if (h > w) {
        score -= 80;
    }

    return score > 0 ? static_cast<uint32_t>(score) : 1u;
}

inline bool ShouldTriggerGameHotkey(bool game_foreground, bool pressed_now, bool prev_pressed) {
    return game_foreground && pressed_now && !prev_pressed;
}

inline int32_t SelectCommittedRtIndex(int32_t desired_rt_index, size_t committed_count) {
    if (desired_rt_index == -2) {
        return -1;
    }
    if (committed_count == 0u) {
        return -1;
    }
    if (desired_rt_index == -1) {
        return 0;
    }
    if (desired_rt_index >= 0 && static_cast<size_t>(desired_rt_index) < committed_count) {
        return desired_rt_index;
    }
    return 0;
}

#ifdef _WIN32

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <windowsx.h>
#include <d3d11.h>
#include <dxgi.h>
#include <dxgi1_2.h>
#include <dxgi1_4.h>
#include <d3dcompiler.h>

#ifdef min
#undef min
#endif
#ifdef max
#undef max
#endif

#ifdef _MSC_VER
#pragma comment(lib, "d3d11.lib")
#pragma comment(lib, "dxgi.lib")
#pragma comment(lib, "d3dcompiler.lib")
#pragma comment(lib, "advapi32.lib")
#endif

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <cwchar>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace detail {

constexpr const wchar_t* kFrameMapName = L"Local\\ENJOY_DTS_FRAME_V1";
constexpr const wchar_t* kInputMapName = L"Local\\ENJOY_DTS_INPUT_V1";
constexpr size_t kMaxRtCandidates = 32;

struct ScreenProfile {
    float pos_x = 0.48f;       // NDC center X (-1..1) - lower-right dashboard default
    float pos_y = -0.48f;      // NDC center Y (-1..1) - avoids blocking center view
    float scale = 0.34f;       // compact default screen scale
    float distance = 1.0f;     // nearer / farther factor (0.55..2.0)
    float yaw_deg = 0.0f;      // A / D Turn (-45..45)
    float pitch_deg = 0.0f;    // W / S Tilt (-35..35)
    int32_t desired_rt_index = -1; // -1=auto, -2=off, >=0 manual
};

struct RtCandidate {
    ID3D11RenderTargetView* rtv = nullptr;
    ID3D11Resource* resource = nullptr;
    UINT width = 0;
    UINT height = 0;
    DXGI_FORMAT rtv_format = DXGI_FORMAT_UNKNOWN;
    DXGI_FORMAT tex_format = DXGI_FORMAT_UNKNOWN;
    UINT mip_levels = 1;
    UINT misc_flags = 0;
    bool has_dsv = false;
    uint32_t order = 0;
    UINT score = 0;
};

struct ShaderConstants {
    float pos_x;
    float pos_y;
    float scale_x;
    float scale_y;
    float yaw_rad;
    float pitch_rad;
    float distance;
    float aspect;
    float shake_x;
    float shake_y;
    float dimmer;
    float powered_off;
    float is_extra_screen;
    float is_srgb_rt;
    float pad[2];
};

using PresentFn = HRESULT(STDMETHODCALLTYPE*)(IDXGISwapChain*, UINT, UINT);
using Present1Fn = HRESULT(STDMETHODCALLTYPE*)(IDXGISwapChain1*, UINT, UINT, const DXGI_PRESENT_PARAMETERS*);
using ResizeBuffersFn = HRESULT(STDMETHODCALLTYPE*)(IDXGISwapChain*, UINT, UINT, UINT, DXGI_FORMAT, UINT);
using ResizeBuffers1Fn = HRESULT(STDMETHODCALLTYPE*)(
    IDXGISwapChain3*,
    UINT,
    UINT,
    UINT,
    DXGI_FORMAT,
    UINT,
    const UINT*,
    IUnknown* const*);
using OMSetRenderTargetsFn = void(STDMETHODCALLTYPE*)(ID3D11DeviceContext*, UINT, ID3D11RenderTargetView* const*, ID3D11DepthStencilView*);
using OMSetRenderTargetsAndUavFn = void(STDMETHODCALLTYPE*)(
    ID3D11DeviceContext*,
    UINT,
    ID3D11RenderTargetView* const*,
    ID3D11DepthStencilView*,
    UINT,
    UINT,
    ID3D11UnorderedAccessView* const*,
    const UINT*);

constexpr size_t kMaxContextHooks = 4;

struct ContextHookEntry {
    void** vtable = nullptr;
    OMSetRenderTargetsFn orig_om = nullptr;
    OMSetRenderTargetsAndUavFn orig_om_uav = nullptr;
};

static const char* kHlslSource = R"(
cbuffer EnjoyCb : register(b0) {
    float pos_x;
    float pos_y;
    float scale_x;
    float scale_y;
    float yaw_rad;
    float pitch_rad;
    float distance;
    float aspect;
    float shake_x;
    float shake_y;
    float dimmer;
    float powered_off;
    float is_extra_screen;
    float is_srgb_rt;
    float2 pad;
};

struct VSOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

VSOut VSMain(uint vid : SV_VertexID) {
    VSOut o;
    float2 corner;
    if (vid == 0) corner = float2(-1.0,  1.0);
    else if (vid == 1) corner = float2( 1.0,  1.0);
    else if (vid == 2) corner = float2(-1.0, -1.0);
    else corner = float2( 1.0, -1.0);

    o.uv = float2(corner.x * 0.5 + 0.5, 0.5 - corner.y * 0.5);

    if (is_extra_screen < 0.5) {
        // Fit 800x480 cleanly inside target GPS render target
        o.pos = float4(corner.x * scale_x, corner.y * scale_y, 0.0, 1.0);
        return o;
    }

    // 3D rotated quad with perspective projection for extra in-cab screen
    float3 p = float3(corner.x * scale_x, corner.y * scale_y, 0.0);
    float cy = cos(yaw_rad);
    float sy = sin(yaw_rad);
    float cx = cos(pitch_rad);
    float sx = sin(pitch_rad);

    // Pitch around X
    float3 p1 = float3(p.x, p.y * cx - p.z * sx, p.y * sx + p.z * cx);
    // Yaw around Y
    float3 p2 = float3(p1.x * cy + p1.z * sy, p1.y, -p1.x * sy + p1.z * cy);

    float z = max(0.35, distance + p2.z * 0.45);
    float inv_z = 1.0 / z;
    float ndc_x = pos_x + shake_x + (p2.x * inv_z) / max(0.5, aspect);
    float ndc_y = pos_y + shake_y + (p2.y * inv_z);
    o.pos = float4(ndc_x, ndc_y, 0.0, 1.0);
    return o;
}

Texture2D gTex : register(t0);
SamplerState gSamp : register(s0);

float4 PSMain(VSOut i) : SV_TARGET {
    if (powered_off > 0.5) {
        return float4(0.0, 0.0, 0.0, 1.0);
    }
    if (is_extra_screen > 0.5) {
        // Subtle rounded bezel border on extra screen
        float2 d = abs(i.uv - 0.5) * 2.0;
        float2 edge = max(d - float2(0.96, 0.94), 0.0);
        if (length(edge) > 0.032) {
            discard;
        }
        if (d.x > 0.975 || d.y > 0.965) {
            return float4(0.11, 0.12, 0.16, 0.96);
        }
    }
    float4 c = gTex.Sample(gSamp, i.uv);
    float mult = max(0.45, dimmer);
    float3 rgb = c.rgb * mult;
    if (is_srgb_rt > 0.5) {
        rgb = pow(max(rgb, 0.0), 2.2);
    }
    return float4(rgb, 1.0);
}
)";

// Global state
std::atomic<bool> g_running(false);
std::atomic<bool> g_hooks_installed(false);
std::atomic<bool> g_shutting_down(false);
std::atomic<bool> g_faulted(false);
std::atomic<bool> g_overwolf_detected(false);
std::atomic<bool> g_hook_delayed(false);
std::atomic<bool> g_safe_skipped(false);
std::atomic<uint32_t> g_overlay_mask(0u);
std::thread g_init_thread;

constexpr uint32_t kWarmupPresentFrames = 30u;
constexpr uint32_t kPostResizeWarmupStart = 25u;
constexpr UINT kMinGameSwapChainWidth = 640u;
constexpr UINT kMinGameSwapChainHeight = 360u;

struct ScopedThreadFlag {
    bool& flag;
    bool prev;
    explicit ScopedThreadFlag(bool& f) : flag(f), prev(f) { flag = true; }
    ~ScopedThreadFlag() { flag = prev; }
    ScopedThreadFlag(const ScopedThreadFlag&) = delete;
    ScopedThreadFlag& operator=(const ScopedThreadFlag&) = delete;
};

std::mutex g_profile_mutex;
char g_profiles_ini_path[MAX_PATH] = {};
char g_diag_log_path[MAX_PATH] = {};
char g_current_truck_id[128] = "default";
ScreenProfile g_profile;
ScreenProfile g_profile_backup;

std::atomic<float> g_cabin_offset_x(0.0f);
std::atomic<float> g_cabin_offset_y(0.0f);
std::atomic<float> g_cabin_offset_z(0.0f);
std::atomic<bool> g_low_beam(false);
std::atomic<bool> g_electric_on(false);
std::atomic<bool> g_engine_on(false);

uint32_t g_last_nav_cycle_seq = 0;
uint32_t g_last_extra_reset_seq = 0;
uint32_t g_last_rt_select_seq = 0;

// Shared memory handles
HANDLE g_frame_map = NULL;
SharedFrameBuffer* g_frame_buf = nullptr;
HANDLE g_input_map = NULL;
SharedInputRing* g_input_ring = nullptr;

// VTable hook pointers
void** g_swapchain_vtable = nullptr;
void** g_swapchain1_vtable = nullptr;
void** g_swapchain3_vtable = nullptr;
PresentFn g_orig_present = nullptr;
Present1Fn g_orig_present1 = nullptr;
ResizeBuffersFn g_orig_resize = nullptr;
ResizeBuffers1Fn g_orig_resize1 = nullptr;

// Main game SwapChain lock & D3D11 resource mutex
std::mutex g_d3d_mutex;
IDXGISwapChain* g_main_swapchain = nullptr;
std::atomic<uint32_t> g_warmup_frames(0);

std::mutex g_ctx_hook_mutex;
ContextHookEntry g_ctx_hooks[kMaxContextHooks] = {};
std::atomic<size_t> g_ctx_hook_count(0);

std::atomic<uint32_t> g_om_hook_hits(0);
std::atomic<uint32_t> g_nav_draw_count(0);
uint32_t g_present_count = 0;
bool g_diag_logged = false;
uint32_t g_frame_rt_order = 0;
thread_local bool g_in_present = false;
thread_local bool g_in_internal_draw = false;

// Game window handle (no WndProc subclassing to prevent third-party overlay conflicts)
HWND g_game_hwnd = NULL;
UINT g_bb_width = 1920;
UINT g_bb_height = 1080;

// D3D11 resources owned by the hook
ID3D11Device* g_device = nullptr;
ID3D11DeviceContext* g_context = nullptr;
ID3D11Texture2D* g_frame_tex = nullptr;
ID3D11ShaderResourceView* g_frame_srv = nullptr;
ID3D11VertexShader* g_vs = nullptr;
ID3D11PixelShader* g_ps = nullptr;
ID3D11Buffer* g_cb = nullptr;
ID3D11SamplerState* g_sampler = nullptr;
ID3D11BlendState* g_blend = nullptr;
ID3D11RasterizerState* g_raster = nullptr;
ID3D11DepthStencilState* g_depth = nullptr;
uint32_t g_uploaded_seq = 0;

// Two-frame stable GPS RT candidate tracking
std::mutex g_rt_mutex;
std::vector<RtCandidate> g_frame_candidates;
std::vector<RtCandidate> g_committed_candidates;
ID3D11Resource* g_last_bound_res = nullptr;

void CallOrigOMSetRenderTargets(
    ID3D11DeviceContext* ctx,
    UINT num_views,
    ID3D11RenderTargetView* const* rtvs,
    ID3D11DepthStencilView* dsv) {
    if (!ctx) return;
    void** vt = *reinterpret_cast<void***>(ctx);
    const size_t count = g_ctx_hook_count.load(std::memory_order_acquire);
    for (size_t i = 0; i < count; ++i) {
        if (g_ctx_hooks[i].vtable == vt && g_ctx_hooks[i].orig_om) {
            g_ctx_hooks[i].orig_om(ctx, num_views, rtvs, dsv);
            return;
        }
    }
    if (count > 0 && g_ctx_hooks[0].orig_om) {
        g_ctx_hooks[0].orig_om(ctx, num_views, rtvs, dsv);
        return;
    }
}

void WriteDiagLogLine(const char* text) {
    if (g_diag_log_path[0] == '\0' || !text) return;
    FILE* fp = std::fopen(g_diag_log_path, "a");
    if (!fp) return;
    std::fprintf(fp, "%s\n", text);
    std::fclose(fp);
}

void SleepInterruptible(DWORD total_ms) {
    DWORD elapsed = 0;
    while (elapsed < total_ms && g_running.load(std::memory_order_relaxed) && !g_shutting_down.load(std::memory_order_relaxed)) {
        const DWORD step = (total_ms - elapsed > 200u) ? 200u : (total_ms - elapsed);
        Sleep(step);
        elapsed += step;
    }
}

bool IsOverwolfOverlayLoaded() {
    return GetModuleHandleW(L"owe-client-x64.dll") != nullptr ||
           GetModuleHandleW(L"ow-graphics-hook64.dll") != nullptr ||
           GetModuleHandleW(L"OverwolfHelper64.dll") != nullptr;
}

bool IsTruckyPluginLoaded() {
    return GetModuleHandleW(L"TruckyTelemetry.dll") != nullptr;
}

bool IsDxgiProxiedOutsideSystem32() {
    HMODULE hDxgi = GetModuleHandleW(L"dxgi.dll");
    if (!hDxgi) return false;
    wchar_t mod_path[MAX_PATH] = {};
    wchar_t sys_dir[MAX_PATH] = {};
    const DWORD mod_len = GetModuleFileNameW(hDxgi, mod_path, MAX_PATH);
    const UINT sys_len = GetSystemDirectoryW(sys_dir, MAX_PATH);
    if (mod_len == 0 || sys_len == 0) return false;
    return _wcsnicmp(mod_path, sys_dir, sys_len) != 0;
}

uint32_t DetectThirdPartyOverlayMask() {
    uint32_t mask = 0u;
    if (IsOverwolfOverlayLoaded()) mask |= kOverlayMaskOverwolf;
    if (GetModuleHandleW(L"core_ets2mp.dll") != nullptr ||
        GetModuleHandleW(L"core_atsmp.dll") != nullptr) {
        mask |= kOverlayMaskTruckersMp;
    }
    if (GetModuleHandleW(L"ReShade64.dll") != nullptr || IsDxgiProxiedOutsideSystem32()) {
        mask |= kOverlayMaskReShade;
    }
    if (GetModuleHandleW(L"graphics-hook64.dll") != nullptr) mask |= kOverlayMaskObs;
    if (GetModuleHandleW(L"RTSSHooks64.dll") != nullptr) mask |= kOverlayMaskRtss;
    if (GetModuleHandleW(L"DiscordHook64.dll") != nullptr) mask |= kOverlayMaskDiscord;
    if (GetModuleHandleW(L"GameOverlayRenderer64.dll") != nullptr) mask |= kOverlayMaskSteam;
    if (GetModuleHandleW(L"SpecialK64.dll") != nullptr) mask |= kOverlayMaskSpecialK;
    return mask;
}

bool IsCandidateGameSwapChain(IDXGISwapChain* sc) {
    if (!sc) return false;
    DXGI_SWAP_CHAIN_DESC sd = {};
    if (FAILED(sc->GetDesc(&sd))) return false;
    if (!sd.OutputWindow || !IsWindow(sd.OutputWindow)) return false;
    DWORD wnd_pid = 0;
    GetWindowThreadProcessId(sd.OutputWindow, &wnd_pid);
    if (wnd_pid != GetCurrentProcessId()) return false;
    if (sd.BufferDesc.Width < kMinGameSwapChainWidth || sd.BufferDesc.Height < kMinGameSwapChainHeight) {
        return false;
    }
    return true;
}

uint32_t ComputeCompatFlags() {
    uint32_t flags = 0u;
    if (g_overwolf_detected.load(std::memory_order_relaxed)) flags |= kCompatOverwolfDetected;
    if (g_faulted.load(std::memory_order_relaxed)) flags |= kCompatDx11Faulted;
    if (g_hook_delayed.load(std::memory_order_relaxed)) flags |= kCompatHookDelayed;
    if (g_warmup_frames.load(std::memory_order_relaxed) >= kWarmupPresentFrames) flags |= kCompatWarmupDone;
    if (g_overlay_mask.load(std::memory_order_relaxed) != 0u) flags |= kCompatThirdPartyOverlay;
    if (g_safe_skipped.load(std::memory_order_relaxed)) flags |= kCompatSafeSkipped;
    return flags;
}

void UpdateCompatFlagsInSharedMemory() {
    if (g_frame_buf && g_frame_buf->header.magic == kFrameMagic) {
        g_frame_buf->header.reserved[0] = ComputeCompatFlags();
        g_frame_buf->header.reserved[5] = g_overlay_mask.load(std::memory_order_relaxed);
    }
}

void RecordDx11Fault(const char* stage, DWORD code) {
    if (!g_faulted.exchange(true, std::memory_order_acq_rel)) {
        char line[256] = {};
        std::snprintf(
            line,
            sizeof(line),
            "[fault] stage=%s exception=0x%08lX overwolf=%u - disabling DX11 hook safely",
            stage ? stage : "unknown",
            static_cast<unsigned long>(code),
            g_overwolf_detected.load(std::memory_order_relaxed) ? 1u : 0u);
        WriteDiagLogLine(line);
        if (g_frame_buf && g_frame_buf->header.magic == kFrameMagic) {
            g_frame_buf->header.dx11_hook_active = 0;
            g_frame_buf->header.extra_visible = 0;
            g_frame_buf->header.reserved[0] = ComputeCompatFlags();
        }
    }
}

struct D3D11StateGuard {
    ID3D11DeviceContext* ctx = nullptr;
    ID3D11RenderTargetView* rtvs[D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT] = {};
    ID3D11DepthStencilView* dsv = nullptr;
    ID3D11VertexShader* vs = nullptr;
    ID3D11PixelShader* ps = nullptr;
    ID3D11GeometryShader* gs = nullptr;
    ID3D11HullShader* hs = nullptr;
    ID3D11DomainShader* ds = nullptr;
    ID3D11Buffer* vs_cb = nullptr;
    ID3D11Buffer* ps_cb = nullptr;
    ID3D11ShaderResourceView* ps_srv = nullptr;
    ID3D11SamplerState* ps_samp = nullptr;
    ID3D11InputLayout* il = nullptr;
    D3D11_PRIMITIVE_TOPOLOGY topo = D3D11_PRIMITIVE_TOPOLOGY_UNDEFINED;
    ID3D11Buffer* vb0 = nullptr;
    UINT vb0_stride = 0;
    UINT vb0_offset = 0;
    ID3D11Buffer* ib = nullptr;
    DXGI_FORMAT ib_format = DXGI_FORMAT_UNKNOWN;
    UINT ib_offset = 0;
    ID3D11BlendState* blend = nullptr;
    FLOAT blend_factor[4] = {};
    UINT sample_mask = 0xFFFFFFFFu;
    ID3D11DepthStencilState* depth = nullptr;
    UINT stencil_ref = 0;
    ID3D11RasterizerState* raster = nullptr;
    D3D11_VIEWPORT vps[D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE] = {};
    UINT vp_count = D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE;
    D3D11_RECT scissors[D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE] = {};
    UINT scissor_count = D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE;

    explicit D3D11StateGuard(ID3D11DeviceContext* c) : ctx(c) {
        if (!ctx) return;
        ctx->OMGetRenderTargets(D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT, rtvs, &dsv);
        ctx->VSGetShader(&vs, nullptr, nullptr);
        ctx->PSGetShader(&ps, nullptr, nullptr);
        ctx->GSGetShader(&gs, nullptr, nullptr);
        ctx->HSGetShader(&hs, nullptr, nullptr);
        ctx->DSGetShader(&ds, nullptr, nullptr);
        ctx->VSGetConstantBuffers(0, 1, &vs_cb);
        ctx->PSGetConstantBuffers(0, 1, &ps_cb);
        ctx->PSGetShaderResources(0, 1, &ps_srv);
        ctx->PSGetSamplers(0, 1, &ps_samp);
        ctx->IAGetInputLayout(&il);
        ctx->IAGetPrimitiveTopology(&topo);
        ctx->IAGetVertexBuffers(0, 1, &vb0, &vb0_stride, &vb0_offset);
        ctx->IAGetIndexBuffer(&ib, &ib_format, &ib_offset);
        ctx->OMGetBlendState(&blend, blend_factor, &sample_mask);
        ctx->OMGetDepthStencilState(&depth, &stencil_ref);
        ctx->RSGetState(&raster);
        ctx->RSGetViewports(&vp_count, vps);
        ctx->RSGetScissorRects(&scissor_count, scissors);
    }

    ~D3D11StateGuard() {
        if (!ctx) return;
        {
            ScopedThreadFlag draw_guard(g_in_internal_draw);
            CallOrigOMSetRenderTargets(ctx, D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT, rtvs, dsv);
        }
        ctx->VSSetShader(vs, nullptr, 0);
        ctx->PSSetShader(ps, nullptr, 0);
        ctx->GSSetShader(gs, nullptr, 0);
        ctx->HSSetShader(hs, nullptr, 0);
        ctx->DSSetShader(ds, nullptr, 0);
        ctx->VSSetConstantBuffers(0, 1, &vs_cb);
        ctx->PSSetConstantBuffers(0, 1, &ps_cb);
        ctx->PSSetShaderResources(0, 1, &ps_srv);
        ctx->PSSetSamplers(0, 1, &ps_samp);
        ctx->IASetInputLayout(il);
        ctx->IASetPrimitiveTopology(topo);
        ctx->IASetVertexBuffers(0, 1, &vb0, &vb0_stride, &vb0_offset);
        ctx->IASetIndexBuffer(ib, ib_format, ib_offset);
        ctx->OMSetBlendState(blend, blend_factor, sample_mask);
        ctx->OMSetDepthStencilState(depth, stencil_ref);
        ctx->RSSetState(raster);
        if (vp_count > 0) ctx->RSSetViewports(vp_count, vps);
        ctx->RSSetScissorRects(scissor_count, scissor_count > 0 ? scissors : nullptr);

        auto rel = [](IUnknown* p) { if (p) p->Release(); };
        for (UINT i = 0; i < D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT; ++i) {
            rel(rtvs[i]);
        }
        rel(dsv); rel(vs); rel(ps); rel(gs); rel(hs); rel(ds); rel(vs_cb); rel(ps_cb);
        rel(ps_srv); rel(ps_samp); rel(il); rel(vb0); rel(ib); rel(blend); rel(depth); rel(raster);
    }
};

void BuildProfilesIniPath(const char* telemetry_ini_path) {
    g_profiles_ini_path[0] = '\0';
    g_diag_log_path[0] = '\0';
    if (!telemetry_ini_path || telemetry_ini_path[0] == '\0') return;
    std::strncpy(g_profiles_ini_path, telemetry_ini_path, MAX_PATH - 1);
    g_profiles_ini_path[MAX_PATH - 1] = '\0';
    char* slash = std::strrchr(g_profiles_ini_path, '\\');
    if (!slash) slash = std::strrchr(g_profiles_ini_path, '/');
    if (slash) {
        std::strncpy(slash + 1, "enjoy_incab_profiles.ini", MAX_PATH - static_cast<size_t>((slash + 1) - g_profiles_ini_path) - 1);
        g_profiles_ini_path[MAX_PATH - 1] = '\0';
    }
    std::strncpy(g_diag_log_path, telemetry_ini_path, MAX_PATH - 1);
    g_diag_log_path[MAX_PATH - 1] = '\0';
    char* lslash = std::strrchr(g_diag_log_path, '\\');
    if (!lslash) lslash = std::strrchr(g_diag_log_path, '/');
    if (lslash) {
        std::strncpy(lslash + 1, "enjoy_dx11.log", MAX_PATH - static_cast<size_t>((lslash + 1) - g_diag_log_path) - 1);
        g_diag_log_path[MAX_PATH - 1] = '\0';
    }
}

float ReadIniFloat(const char* section, const char* key, float def_val) {
    if (g_profiles_ini_path[0] == '\0') return def_val;
    char buf[64] = {};
    char def_buf[64] = {};
    std::snprintf(def_buf, sizeof(def_buf), "%.4f", def_val);
    GetPrivateProfileStringA(section, key, def_buf, buf, sizeof(buf), g_profiles_ini_path);
    return static_cast<float>(std::atof(buf));
}

void WriteIniFloat(const char* section, const char* key, float val) {
    if (g_profiles_ini_path[0] == '\0') return;
    char buf[64] = {};
    std::snprintf(buf, sizeof(buf), "%.4f", val);
    WritePrivateProfileStringA(section, key, buf, g_profiles_ini_path);
}

void LoadProfileLocked(const char* truck_id) {
    const char* sec = (truck_id && truck_id[0] != '\0') ? truck_id : "default";
    ScreenProfile def;
    g_profile.pos_x = std::clamp(ReadIniFloat(sec, "pos_x", def.pos_x), -1.2f, 1.2f);
    g_profile.pos_y = std::clamp(ReadIniFloat(sec, "pos_y", def.pos_y), -1.2f, 1.2f);
    g_profile.scale = std::clamp(ReadIniFloat(sec, "scale", def.scale), 0.22f, 1.35f);
    g_profile.distance = std::clamp(ReadIniFloat(sec, "distance", def.distance), 0.55f, 2.0f);
    g_profile.yaw_deg = std::clamp(ReadIniFloat(sec, "yaw_deg", def.yaw_deg), -45.0f, 45.0f);
    g_profile.pitch_deg = std::clamp(ReadIniFloat(sec, "pitch_deg", def.pitch_deg), -35.0f, 35.0f);
    g_profile.desired_rt_index = GetPrivateProfileIntA(sec, "desired_rt_index", -1, g_profiles_ini_path);
}

void SaveProfileLocked() {
    if (g_profiles_ini_path[0] == '\0') return;
    const char* sec = (g_current_truck_id[0] != '\0') ? g_current_truck_id : "default";
    WriteIniFloat(sec, "pos_x", g_profile.pos_x);
    WriteIniFloat(sec, "pos_y", g_profile.pos_y);
    WriteIniFloat(sec, "scale", g_profile.scale);
    WriteIniFloat(sec, "distance", g_profile.distance);
    WriteIniFloat(sec, "yaw_deg", g_profile.yaw_deg);
    WriteIniFloat(sec, "pitch_deg", g_profile.pitch_deg);
    char rt_buf[32] = {};
    std::snprintf(rt_buf, sizeof(rt_buf), "%d", static_cast<int>(g_profile.desired_rt_index));
    WritePrivateProfileStringA(sec, "desired_rt_index", rt_buf, g_profiles_ini_path);
}

void OpenSharedMemory() {
    SECURITY_DESCRIPTOR sd = {};
    SECURITY_ATTRIBUTES sa = {};
    LPSECURITY_ATTRIBUTES psa = nullptr;
    if (InitializeSecurityDescriptor(&sd, SECURITY_DESCRIPTOR_REVISION) &&
        SetSecurityDescriptorDacl(&sd, TRUE, nullptr, FALSE)) {
        sa.nLength = sizeof(SECURITY_ATTRIBUTES);
        sa.lpSecurityDescriptor = &sd;
        sa.bInheritHandle = FALSE;
        psa = &sa;
    }

    if (!g_frame_map) {
        g_frame_map = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            psa,
            PAGE_READWRITE,
            0,
            static_cast<DWORD>(sizeof(SharedFrameBuffer)),
            kFrameMapName);
        if (g_frame_map) {
            g_frame_buf = static_cast<SharedFrameBuffer*>(
                MapViewOfFile(g_frame_map, FILE_MAP_ALL_ACCESS, 0, 0, sizeof(SharedFrameBuffer)));
            if (g_frame_buf && g_frame_buf->header.magic != kFrameMagic) {
                std::memset(&g_frame_buf->header, 0, sizeof(SharedFrameHeader));
                g_frame_buf->header.magic = kFrameMagic;
                g_frame_buf->header.version = kIpcVersion;
                g_frame_buf->header.width = kFrameWidth;
                g_frame_buf->header.height = kFrameHeight;
                g_frame_buf->header.flags = kFlagNavEmbedEnabled;
                g_frame_buf->header.desired_rt_index = -1;
                g_frame_buf->header.active_rt_index = -1;
            }
        }
    }
    if (!g_input_map) {
        g_input_map = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            psa,
            PAGE_READWRITE,
            0,
            static_cast<DWORD>(sizeof(SharedInputRing)),
            kInputMapName);
        if (g_input_map) {
            g_input_ring = static_cast<SharedInputRing*>(
                MapViewOfFile(g_input_map, FILE_MAP_ALL_ACCESS, 0, 0, sizeof(SharedInputRing)));
            if (g_input_ring && g_input_ring->magic != kInputMagic) {
                std::memset(g_input_ring, 0, sizeof(SharedInputRing));
                g_input_ring->magic = kInputMagic;
            }
        }
    }
}

void CloseSharedMemory() {
    if (g_frame_buf) {
        g_frame_buf->header.dx11_hook_active = 0;
        g_frame_buf->header.extra_visible = 0;
        g_frame_buf->header.placement_mode = 0;
        g_frame_buf->header.touch_mode = 0;
        UnmapViewOfFile(g_frame_buf);
        g_frame_buf = nullptr;
    }
    if (g_frame_map) {
        CloseHandle(g_frame_map);
        g_frame_map = NULL;
    }
    if (g_input_ring) {
        UnmapViewOfFile(g_input_ring);
        g_input_ring = nullptr;
    }
    if (g_input_map) {
        CloseHandle(g_input_map);
        g_input_map = NULL;
    }
}

void PushInputEvent(uint32_t, float, float, int32_t) {
    // No-op: native overlay interaction replaced simulated game-side input injection.
}

void CycleNavTarget() {
    std::lock_guard<std::mutex> p_lock(g_profile_mutex);
    int32_t count = 0;
    {
        std::lock_guard<std::mutex> r_lock(g_rt_mutex);
        count = static_cast<int32_t>(g_committed_candidates.size());
    }
    if (g_profile.desired_rt_index == -1) {
        g_profile.desired_rt_index = (count > 0) ? 0 : -2;
    } else if (g_profile.desired_rt_index >= 0) {
        if (g_profile.desired_rt_index + 1 < count) {
            g_profile.desired_rt_index += 1;
        } else {
            g_profile.desired_rt_index = -2;
        }
    } else {
        g_profile.desired_rt_index = -1;
    }
    SaveProfileLocked();
    if (g_frame_buf) {
        g_frame_buf->header.desired_rt_index = g_profile.desired_rt_index;
    }
}

void ResetNavTargetToAuto() {
    std::lock_guard<std::mutex> lock(g_profile_mutex);
    g_profile.desired_rt_index = -1;
    SaveProfileLocked();
    if (g_frame_buf) {
        g_frame_buf->header.desired_rt_index = -1;
    }
}

void SetExplicitNavTarget(int32_t rt_index) {
    std::lock_guard<std::mutex> lock(g_profile_mutex);
    if (rt_index < -2) {
        rt_index = -1;
    }
    g_profile.desired_rt_index = rt_index;
    SaveProfileLocked();
    if (g_frame_buf) {
        g_frame_buf->header.desired_rt_index = rt_index;
    }
}

void ReleaseD3DResources() {
    auto rel = [](auto*& p) {
        if (p) {
            p->Release();
            p = nullptr;
        }
    };
    rel(g_frame_srv);
    rel(g_frame_tex);
    rel(g_vs);
    rel(g_ps);
    rel(g_cb);
    rel(g_sampler);
    rel(g_blend);
    rel(g_raster);
    rel(g_depth);
    rel(g_context);
    rel(g_device);
    g_uploaded_seq = 0;
}

void EnsureContextVTableHooked(ID3D11DeviceContext* ctx);

bool EnsureD3DResources(IDXGISwapChain* sc) {
    DXGI_SWAP_CHAIN_DESC sd = {};
    if (SUCCEEDED(sc->GetDesc(&sd))) {
        g_bb_width = sd.BufferDesc.Width;
        g_bb_height = sd.BufferDesc.Height;
    }
    if (g_device && g_vs && g_ps && g_frame_tex && g_frame_srv) {
        if (g_context) {
            EnsureContextVTableHooked(g_context);
        }
        return true;
    }

    if (!g_game_hwnd && sd.OutputWindow) {
        g_game_hwnd = sd.OutputWindow;
    }

    if (!g_device) {
        if (FAILED(sc->GetDevice(__uuidof(ID3D11Device), reinterpret_cast<void**>(&g_device)))) {
            return false;
        }
        g_device->GetImmediateContext(&g_context);
        if (g_context) {
            EnsureContextVTableHooked(g_context);
        }
    }

    // Dynamic 800x480 BGRA texture for DTS-G1D3 framebuffer
    D3D11_TEXTURE2D_DESC td = {};
    td.Width = kFrameWidth;
    td.Height = kFrameHeight;
    td.MipLevels = 1;
    td.ArraySize = 1;
    td.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    td.SampleDesc.Count = 1;
    td.Usage = D3D11_USAGE_DYNAMIC;
    td.BindFlags = D3D11_BIND_SHADER_RESOURCE;
    td.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE;
    if (FAILED(g_device->CreateTexture2D(&td, nullptr, &g_frame_tex))) {
        return false;
    }
    if (FAILED(g_device->CreateShaderResourceView(g_frame_tex, nullptr, &g_frame_srv))) {
        return false;
    }

    ID3DBlob* vs_blob = nullptr;
    ID3DBlob* ps_blob = nullptr;
    ID3DBlob* err_blob = nullptr;
    const size_t src_len = std::strlen(kHlslSource);
    if (FAILED(D3DCompile(kHlslSource, src_len, "enjoy_incab.hlsl", nullptr, nullptr, "VSMain", "vs_4_0", 0, 0, &vs_blob, &err_blob))) {
        if (err_blob) err_blob->Release();
        return false;
    }
    if (err_blob) {
        err_blob->Release();
        err_blob = nullptr;
    }
    if (FAILED(D3DCompile(kHlslSource, src_len, "enjoy_incab.hlsl", nullptr, nullptr, "PSMain", "ps_4_0", 0, 0, &ps_blob, &err_blob))) {
        vs_blob->Release();
        if (err_blob) err_blob->Release();
        return false;
    }
    if (err_blob) {
        err_blob->Release();
        err_blob = nullptr;
    }
    g_device->CreateVertexShader(vs_blob->GetBufferPointer(), vs_blob->GetBufferSize(), nullptr, &g_vs);
    g_device->CreatePixelShader(ps_blob->GetBufferPointer(), ps_blob->GetBufferSize(), nullptr, &g_ps);
    vs_blob->Release();
    ps_blob->Release();

    D3D11_BUFFER_DESC cbd = {};
    cbd.ByteWidth = sizeof(ShaderConstants);
    cbd.Usage = D3D11_USAGE_DYNAMIC;
    cbd.BindFlags = D3D11_BIND_CONSTANT_BUFFER;
    cbd.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE;
    g_device->CreateBuffer(&cbd, nullptr, &g_cb);

    D3D11_SAMPLER_DESC sampd = {};
    sampd.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    sampd.AddressU = D3D11_TEXTURE_ADDRESS_CLAMP;
    sampd.AddressV = D3D11_TEXTURE_ADDRESS_CLAMP;
    sampd.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    g_device->CreateSamplerState(&sampd, &g_sampler);

    D3D11_BLEND_DESC bd = {};
    bd.RenderTarget[0].BlendEnable = TRUE;
    bd.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA;
    bd.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    bd.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    bd.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    bd.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
    bd.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    bd.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL;
    g_device->CreateBlendState(&bd, &g_blend);

    D3D11_RASTERIZER_DESC rd = {};
    rd.FillMode = D3D11_FILL_SOLID;
    rd.CullMode = D3D11_CULL_NONE;
    rd.DepthClipEnable = TRUE;
    g_device->CreateRasterizerState(&rd, &g_raster);

    D3D11_DEPTH_STENCIL_DESC dd = {};
    dd.DepthEnable = FALSE;
    dd.StencilEnable = FALSE;
    g_device->CreateDepthStencilState(&dd, &g_depth);

    return (g_vs && g_ps && g_cb && g_sampler && g_blend && g_raster && g_depth);
}

void UploadLatestFrameIfNeeded() {
    if (!g_context || !g_frame_tex || !g_frame_buf) return;
    if (g_frame_buf->header.magic != kFrameMagic) return;
    const uint32_t seq = g_frame_buf->header.frame_seq;
    if (seq == 0 || seq == g_uploaded_seq) return;
    const uint32_t slot = g_frame_buf->header.active_slot & 1u;

    D3D11_MAPPED_SUBRESOURCE mapped = {};
    if (SUCCEEDED(g_context->Map(g_frame_tex, 0, D3D11_MAP_WRITE_DISCARD, 0, &mapped))) {
        const uint8_t* src = g_frame_buf->pixels[slot];
        uint8_t* dst = static_cast<uint8_t*>(mapped.pData);
        for (uint32_t y = 0; y < kFrameHeight; ++y) {
            std::memcpy(dst + y * mapped.RowPitch, src + y * kFrameStride, kFrameStride);
        }
        g_context->Unmap(g_frame_tex, 0);
        g_uploaded_seq = seq;
    }
}

void DrawQuadToCurrentTarget(const ShaderConstants& sc, float vp_w, float vp_h) {
    if (!g_context || !g_vs || !g_ps || !g_cb || !g_frame_srv) return;
    D3D11_MAPPED_SUBRESOURCE mapped = {};
    if (SUCCEEDED(g_context->Map(g_cb, 0, D3D11_MAP_WRITE_DISCARD, 0, &mapped))) {
        std::memcpy(mapped.pData, &sc, sizeof(sc));
        g_context->Unmap(g_cb, 0);
    }

    D3D11_VIEWPORT vp = {};
    vp.Width = vp_w;
    vp.Height = vp_h;
    vp.MinDepth = 0.0f;
    vp.MaxDepth = 1.0f;
    g_context->RSSetViewports(1, &vp);
    g_context->RSSetScissorRects(0, nullptr);
    g_context->RSSetState(g_raster);
    const FLOAT bf[4] = { 0, 0, 0, 0 };
    g_context->OMSetBlendState(g_blend, bf, 0xFFFFFFFFu);
    g_context->OMSetDepthStencilState(g_depth, 0);
    g_context->IASetInputLayout(nullptr);
    g_context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    g_context->VSSetShader(g_vs, nullptr, 0);
    g_context->PSSetShader(g_ps, nullptr, 0);
    g_context->GSSetShader(nullptr, nullptr, 0);
    g_context->HSSetShader(nullptr, nullptr, 0);
    g_context->DSSetShader(nullptr, nullptr, 0);
    g_context->VSSetConstantBuffers(0, 1, &g_cb);
    g_context->PSSetConstantBuffers(0, 1, &g_cb);
    g_context->PSSetShaderResources(0, 1, &g_frame_srv);
    g_context->PSSetSamplers(0, 1, &g_sampler);
    g_context->Draw(4, 0);
}

bool IsColorNavFormat(DXGI_FORMAT fmt) {
    return fmt == DXGI_FORMAT_R8G8B8A8_UNORM ||
           fmt == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB ||
           fmt == DXGI_FORMAT_B8G8R8A8_UNORM ||
           fmt == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB ||
           fmt == DXGI_FORMAT_R16G16B16A16_FLOAT ||
           fmt == DXGI_FORMAT_R11G11B10_FLOAT;
}

bool IsColorOrTypelessNavFormat(DXGI_FORMAT fmt) {
    return IsColorNavFormat(fmt) ||
           fmt == DXGI_FORMAT_R8G8B8A8_TYPELESS ||
           fmt == DXGI_FORMAT_B8G8R8A8_TYPELESS ||
           fmt == DXGI_FORMAT_R16G16B16A16_TYPELESS;
}

bool IsSrgbFormat(DXGI_FORMAT fmt) {
    return fmt == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB ||
           fmt == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;
}

void DrawNavReplacement(ID3D11DeviceContext* ctx, const RtCandidate& cand) {
    if (!ctx || !cand.rtv || g_uploaded_seq == 0) return;
    D3D11StateGuard guard(ctx);

    {
        ScopedThreadFlag draw_guard(g_in_internal_draw);
        CallOrigOMSetRenderTargets(ctx, 1, &cand.rtv, nullptr);
    }

    const FLOAT clear_color[4] = { 0.035f, 0.035f, 0.043f, 1.0f };
    ctx->ClearRenderTargetView(cand.rtv, clear_color);

    const float target_aspect = static_cast<float>(cand.width) / (std::max)(1.0f, static_cast<float>(cand.height));
    const float src_aspect = static_cast<float>(kFrameWidth) / static_cast<float>(kFrameHeight);
    float sx = 1.0f;
    float sy = 1.0f;
    if (target_aspect > src_aspect) {
        sx = src_aspect / target_aspect;
    } else {
        sy = target_aspect / src_aspect;
    }

    const uint32_t flags = g_frame_buf ? g_frame_buf->header.flags : 0u;
    const bool powered_off = (flags & kFlagPoweredOff) != 0;
    const bool dimmer = (flags & kFlagNightDimmer) != 0 && g_low_beam.load();

    ShaderConstants sc = {};
    sc.scale_x = sx;
    sc.scale_y = sy;
    sc.dimmer = dimmer ? 0.72f : 1.0f;
    sc.powered_off = powered_off ? 1.0f : 0.0f;
    sc.is_extra_screen = 0.0f;
    sc.is_srgb_rt = IsSrgbFormat(cand.rtv_format) ? 1.0f : 0.0f;
    DrawQuadToCurrentTarget(sc, static_cast<float>(cand.width), static_cast<float>(cand.height));

    if (g_device && cand.mip_levels > 1 && (cand.misc_flags & D3D11_RESOURCE_MISC_GENERATE_MIPS) != 0) {
        ID3D11RenderTargetView* null_rtv = nullptr;
        {
            ScopedThreadFlag draw_guard(g_in_internal_draw);
            CallOrigOMSetRenderTargets(ctx, 1, &null_rtv, nullptr);
        }

        ID3D11Resource* res = nullptr;
        cand.rtv->GetResource(&res);
        if (res) {
            D3D11_SHADER_RESOURCE_VIEW_DESC srvd = {};
            srvd.Format = cand.rtv_format;
            srvd.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE2D;
            srvd.Texture2D.MostDetailedMip = 0;
            srvd.Texture2D.MipLevels = cand.mip_levels;
            ID3D11ShaderResourceView* srv = nullptr;
            if (SUCCEEDED(g_device->CreateShaderResourceView(res, &srvd, &srv)) && srv) {
                ctx->GenerateMips(srv);
                srv->Release();
            }
            res->Release();
        }
    }
}

void ClearRtVector(std::vector<RtCandidate>& vec) {
    for (auto& c : vec) {
        if (c.resource) c.resource->Release();
        if (c.rtv) c.rtv->Release();
    }
    vec.clear();
}

void OnBeforeOMSetRenderTargets(
    ID3D11DeviceContext* ctx,
    UINT num_views,
    ID3D11RenderTargetView* const* rtvs,
    ID3D11DepthStencilView* dsv) {
    if (g_in_present ||
        g_in_internal_draw ||
        g_faulted.load(std::memory_order_relaxed) ||
        g_shutting_down.load(std::memory_order_relaxed) ||
        !ctx ||
        g_warmup_frames.load(std::memory_order_relaxed) < kWarmupPresentFrames) {
        return;
    }
    // Ultra-fast zero-interference exit when nav embedding is disabled or no frame is ready yet
    if (!g_frame_buf ||
        g_frame_buf->header.magic != kFrameMagic ||
        (g_frame_buf->header.flags & kFlagNavEmbedEnabled) == 0 ||
        g_frame_buf->header.frame_seq == 0) {
        return;
    }
    std::unique_lock<std::mutex> d3d_lock(g_d3d_mutex, std::try_to_lock);
    if (!d3d_lock.owns_lock()) {
        return;
    }
    if (!g_context || g_context != ctx) {
        return;
    }
    g_om_hook_hits.fetch_add(1, std::memory_order_relaxed);

    // Resolve underlying resource for the incoming RTV once (handles RTV recreation cleanly)
    ID3D11Resource* incoming_res = nullptr;
    if (num_views == 1 && rtvs && rtvs[0]) {
        rtvs[0]->GetResource(&incoming_res);
    }

    // When ETS2 switches away from the selected committed GPS RT resource, draw DTS-G1D3 onto it.
    if (g_last_bound_res && g_last_bound_res != incoming_res) {
        int32_t desired_idx = -1;
        {
            std::lock_guard<std::mutex> pl(g_profile_mutex);
            desired_idx = g_profile.desired_rt_index;
        }
        RtCandidate matched;
        int32_t matched_idx = -1;
        {
            std::lock_guard<std::mutex> rl(g_rt_mutex);
            const int32_t sel = SelectCommittedRtIndex(desired_idx, g_committed_candidates.size());
            if (sel >= 0 && g_committed_candidates[static_cast<size_t>(sel)].resource == g_last_bound_res) {
                matched = g_committed_candidates[static_cast<size_t>(sel)];
                if (matched.rtv) matched.rtv->AddRef();
                if (matched.resource) matched.resource->AddRef();
                matched_idx = sel;
            }
        }
        if (matched.rtv) {
            UploadLatestFrameIfNeeded();
            if (g_uploaded_seq != 0) {
                DrawNavReplacement(ctx, matched);
                g_nav_draw_count.fetch_add(1, std::memory_order_relaxed);
                if (g_frame_buf) {
                    g_frame_buf->header.active_rt_index = matched_idx;
                    g_frame_buf->header.active_rt_width = matched.width;
                    g_frame_buf->header.active_rt_height = matched.height;
                    g_frame_buf->header.reserved[1] = static_cast<uint32_t>(matched.rtv_format);
                    g_frame_buf->header.reserved[2] = matched.score;
                }
            }
            if (matched.resource) matched.resource->Release();
            matched.rtv->Release();
        }
    }

    g_last_bound_res = incoming_res;

    // Track 2D offscreen dashboard/GPS RT candidates (resource-identity deduplicated)
    if (incoming_res && num_views == 1 && rtvs && rtvs[0]) {
        D3D11_RENDER_TARGET_VIEW_DESC rtvd = {};
        rtvs[0]->GetDesc(&rtvd);
        if (rtvd.ViewDimension == D3D11_RTV_DIMENSION_TEXTURE2D && IsColorNavFormat(rtvd.Format)) {
            ID3D11Texture2D* tex = nullptr;
            if (SUCCEEDED(incoming_res->QueryInterface(__uuidof(ID3D11Texture2D), reinterpret_cast<void**>(&tex))) && tex) {
                D3D11_TEXTURE2D_DESC td = {};
                tex->GetDesc(&td);
                const bool fmt_ok = IsColorOrTypelessNavFormat(td.Format);
                const bool has_srv = (td.BindFlags & D3D11_BIND_SHADER_RESOURCE) != 0;
                const bool has_dsv = (dsv != nullptr);
                const UINT score = ScoreNavRtCandidate(
                    td.Width,
                    td.Height,
                    g_bb_width,
                    g_bb_height,
                    td.MipLevels,
                    td.SampleDesc.Count,
                    td.ArraySize,
                    has_srv,
                    fmt_ok,
                    has_dsv);
                if (score > 0) {
                    std::lock_guard<std::mutex> rl(g_rt_mutex);
                    bool updated = false;
                    for (auto& c : g_frame_candidates) {
                        if (c.resource == incoming_res) {
                            if (c.rtv != rtvs[0]) {
                                rtvs[0]->AddRef();
                                if (c.rtv) c.rtv->Release();
                                c.rtv = rtvs[0];
                                c.rtv_format = rtvd.Format;
                            }
                            if (score > c.score) {
                                c.score = score;
                                c.has_dsv = has_dsv;
                            } else if (has_dsv && !c.has_dsv) {
                                // Keep the lower score if any pass binds a DSV (3D mirror/camera guard)
                                c.has_dsv = true;
                                c.score = (std::min)(c.score, score);
                            }
                            updated = true;
                            break;
                        }
                    }
                    if (!updated && g_frame_candidates.size() < kMaxRtCandidates) {
                        rtvs[0]->AddRef();
                        incoming_res->AddRef();
                        g_frame_candidates.push_back(RtCandidate{
                            rtvs[0],
                            incoming_res,
                            td.Width,
                            td.Height,
                            rtvd.Format,
                            td.Format,
                            td.MipLevels,
                            td.MiscFlags,
                            has_dsv,
                            g_frame_rt_order++,
                            score,
                        });
                    }
                }
                tex->Release();
            }
        }
    }

    if (incoming_res) {
        incoming_res->Release();
    }
}

#ifdef _MSC_VER
bool InvokeOnBeforeOMSetRenderTargetsSeh(
    ID3D11DeviceContext* ctx,
    UINT num_views,
    ID3D11RenderTargetView* const* rtvs,
    ID3D11DepthStencilView* dsv,
    DWORD* out_code) {
    __try {
        OnBeforeOMSetRenderTargets(ctx, num_views, rtvs, dsv);
        return true;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        if (out_code) *out_code = GetExceptionCode();
        return false;
    }
}
#endif

void SafeInvokeOnBeforeOMSetRenderTargets(
    ID3D11DeviceContext* ctx,
    UINT num_views,
    ID3D11RenderTargetView* const* rtvs,
    ID3D11DepthStencilView* dsv) {
    if (g_in_present ||
        g_in_internal_draw ||
        g_faulted.load(std::memory_order_relaxed) ||
        g_shutting_down.load(std::memory_order_relaxed)) {
        return;
    }
#ifdef _MSC_VER
    DWORD ex_code = 0;
    if (!InvokeOnBeforeOMSetRenderTargetsSeh(ctx, num_views, rtvs, dsv, &ex_code)) {
        RecordDx11Fault("OMSetRenderTargets", ex_code);
    }
#else
    OnBeforeOMSetRenderTargets(ctx, num_views, rtvs, dsv);
#endif
}

void STDMETHODCALLTYPE HookedOMSetRenderTargets(
    ID3D11DeviceContext* ctx,
    UINT num_views,
    ID3D11RenderTargetView* const* rtvs,
    ID3D11DepthStencilView* dsv) {
    SafeInvokeOnBeforeOMSetRenderTargets(ctx, num_views, rtvs, dsv);
    CallOrigOMSetRenderTargets(ctx, num_views, rtvs, dsv);
}

void STDMETHODCALLTYPE HookedOMSetRenderTargetsAndUav(
    ID3D11DeviceContext* ctx,
    UINT num_rtvs,
    ID3D11RenderTargetView* const* rtvs,
    ID3D11DepthStencilView* dsv,
    UINT uav_start_slot,
    UINT num_uavs,
    ID3D11UnorderedAccessView* const* uavs,
    const UINT* uav_initial_counts) {
    SafeInvokeOnBeforeOMSetRenderTargets(ctx, num_rtvs, rtvs, dsv);
    if (!ctx) return;
    void** vt = *reinterpret_cast<void***>(ctx);
    const size_t count = g_ctx_hook_count.load(std::memory_order_acquire);
    for (size_t i = 0; i < count; ++i) {
        if (g_ctx_hooks[i].vtable == vt && g_ctx_hooks[i].orig_om_uav) {
            g_ctx_hooks[i].orig_om_uav(ctx, num_rtvs, rtvs, dsv, uav_start_slot, num_uavs, uavs, uav_initial_counts);
            return;
        }
    }
    if (count > 0 && g_ctx_hooks[0].orig_om_uav) {
        g_ctx_hooks[0].orig_om_uav(ctx, num_rtvs, rtvs, dsv, uav_start_slot, num_uavs, uavs, uav_initial_counts);
    }
}

void HandleMainSwapChainResize(IDXGISwapChain* sc) {
    if (g_faulted.load(std::memory_order_relaxed) || !sc) return;
    std::lock_guard<std::mutex> d3d_lock(g_d3d_mutex);
    if (g_main_swapchain && sc != g_main_swapchain) {
        return;
    }
    {
        std::lock_guard<std::mutex> rl(g_rt_mutex);
        ClearRtVector(g_frame_candidates);
        ClearRtVector(g_committed_candidates);
        g_last_bound_res = nullptr;
    }
    ReleaseD3DResources();
    g_warmup_frames.store(kPostResizeWarmupStart, std::memory_order_relaxed);
}

HRESULT STDMETHODCALLTYPE HookedResizeBuffers(
    IDXGISwapChain* sc,
    UINT count,
    UINT w,
    UINT h,
    DXGI_FORMAT fmt,
    UINT flags) {
    HandleMainSwapChainResize(sc);
    return g_orig_resize ? g_orig_resize(sc, count, w, h, fmt, flags) : E_FAIL;
}

HRESULT STDMETHODCALLTYPE HookedResizeBuffers1(
    IDXGISwapChain3* sc3,
    UINT count,
    UINT w,
    UINT h,
    DXGI_FORMAT fmt,
    UINT flags,
    const UINT* creation_node_mask,
    IUnknown* const* present_queue) {
    HandleMainSwapChainResize(sc3);
    return g_orig_resize1 ? g_orig_resize1(sc3, count, w, h, fmt, flags, creation_node_mask, present_queue) : E_FAIL;
}

void OnPresent(IDXGISwapChain* sc) {
    if (g_shutting_down.load(std::memory_order_relaxed) ||
        g_faulted.load(std::memory_order_relaxed) ||
        !sc) {
        return;
    }
    std::unique_lock<std::mutex> d3d_lock(g_d3d_mutex, std::try_to_lock);
    if (!d3d_lock.owns_lock()) {
        return;
    }

    if (g_main_swapchain && g_game_hwnd && !IsWindow(g_game_hwnd)) {
        g_main_swapchain = nullptr;
        g_game_hwnd = NULL;
        g_warmup_frames.store(0u, std::memory_order_relaxed);
    }

    if (!g_main_swapchain) {
        if (!IsCandidateGameSwapChain(sc)) {
            return;
        }
        g_main_swapchain = sc;
    } else if (g_main_swapchain != sc) {
        // Ignore non-main swap chains (e.g. Overwolf/Discord/auxiliary windows)
        return;
    }

    const uint32_t warmup = g_warmup_frames.fetch_add(1u, std::memory_order_relaxed) + 1u;
    if (warmup < kWarmupPresentFrames) {
        OpenSharedMemory();
        UpdateCompatFlagsInSharedMemory();
        return;
    }

    if ((warmup == kWarmupPresentFrames || (g_present_count % 60u) == 0u)) {
        const uint32_t mask = DetectThirdPartyOverlayMask();
        g_overlay_mask.store(mask, std::memory_order_relaxed);
        if ((mask & kOverlayMaskOverwolf) != 0u && !g_overwolf_detected.load(std::memory_order_relaxed)) {
            g_overwolf_detected.store(true, std::memory_order_relaxed);
        }
    }

    if (!EnsureD3DResources(sc)) {
        return;
    }
    OpenSharedMemory();

    // Commit stabilized RT candidate catalog across frames
    {
        std::lock_guard<std::mutex> rl(g_rt_mutex);
        if (!g_frame_candidates.empty()) {
            std::sort(g_frame_candidates.begin(), g_frame_candidates.end(), [](const RtCandidate& a, const RtCandidate& b) {
                if (a.score != b.score) return a.score > b.score;
                return a.order < b.order;
            });
            ClearRtVector(g_committed_candidates);
            g_committed_candidates.swap(g_frame_candidates);
        }
        g_frame_rt_order = 0;
        g_last_bound_res = nullptr;
    }

    g_present_count += 1;
    if (!g_diag_logged && g_present_count >= 120) {
        g_diag_logged = true;
        char hdr_line[320] = {};
        std::snprintf(
            hdr_line,
            sizeof(hdr_line),
            "[diag] frame=%u bb=%ux%u ctx_hooks=%zu om_hits=%u nav_draws=%u overlay_mask=0x%X overwolf=%u delayed=%u faulted=%u",
            g_present_count,
            g_bb_width,
            g_bb_height,
            g_ctx_hook_count.load(std::memory_order_acquire),
            g_om_hook_hits.load(std::memory_order_relaxed),
            g_nav_draw_count.load(std::memory_order_relaxed),
            g_overlay_mask.load(std::memory_order_relaxed),
            g_overwolf_detected.load(std::memory_order_relaxed) ? 1u : 0u,
            g_hook_delayed.load(std::memory_order_relaxed) ? 1u : 0u,
            g_faulted.load(std::memory_order_relaxed) ? 1u : 0u);
        WriteDiagLogLine(hdr_line);
        std::lock_guard<std::mutex> rl(g_rt_mutex);
        for (size_t i = 0; i < g_committed_candidates.size(); ++i) {
            const auto& c = g_committed_candidates[i];
            char line[256] = {};
            std::snprintf(
                line,
                sizeof(line),
                "  cand[%zu] %ux%u rtv_fmt=%u tex_fmt=%u mips=%u dsv=%u score=%u",
                i,
                c.width,
                c.height,
                static_cast<unsigned>(c.rtv_format),
                static_cast<unsigned>(c.tex_format),
                c.mip_levels,
                c.has_dsv ? 1u : 0u,
                c.score);
            WriteDiagLogLine(line);
        }
    }

    if (g_frame_buf && g_frame_buf->header.magic == kFrameMagic) {
        // Handle commands sent from Desktop UI
        if (g_frame_buf->header.nav_cycle_seq != g_last_nav_cycle_seq) {
            g_last_nav_cycle_seq = g_frame_buf->header.nav_cycle_seq;
            CycleNavTarget();
        }
        if (g_frame_buf->header.extra_reset_seq != g_last_extra_reset_seq) {
            g_last_extra_reset_seq = g_frame_buf->header.extra_reset_seq;
            ResetNavTargetToAuto();
        }
        if (g_frame_buf->header.reserved[3] != g_last_rt_select_seq) {
            g_last_rt_select_seq = g_frame_buf->header.reserved[3];
            SetExplicitNavTarget(static_cast<int32_t>(g_frame_buf->header.reserved[4]));
        }

        g_frame_buf->header.game_heartbeat_ms = GetTickCount64();
        g_frame_buf->header.dx11_hook_active = 1;
        {
            std::lock_guard<std::mutex> rl(g_rt_mutex);
            g_frame_buf->header.detected_rt_count = static_cast<uint32_t>(g_committed_candidates.size());
        }
        // Extra 3D overlay and input injection are handled exclusively by the native overlay window.
        g_frame_buf->header.extra_visible = 0u;
        g_frame_buf->header.placement_mode = 0u;
        g_frame_buf->header.touch_mode = 0u;
        g_frame_buf->header.om_hook_hits = g_om_hook_hits.load(std::memory_order_relaxed);
        g_frame_buf->header.nav_draw_count = g_nav_draw_count.load(std::memory_order_relaxed);
        g_frame_buf->header.reserved[0] = ComputeCompatFlags();
        g_frame_buf->header.reserved[5] = g_overlay_mask.load(std::memory_order_relaxed);
    }

    // Upload the latest frame ahead of next frame's OMSetRenderTargets nav RT pass
    const uint32_t nav_flags = g_frame_buf ? g_frame_buf->header.flags : 0u;
    if ((nav_flags & kFlagNavEmbedEnabled) != 0) {
        UploadLatestFrameIfNeeded();
    }
}

#ifdef _MSC_VER
bool InvokeOnPresentSeh(IDXGISwapChain* sc, DWORD* out_code) {
    __try {
        OnPresent(sc);
        return true;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        if (out_code) *out_code = GetExceptionCode();
        return false;
    }
}
#endif

void SafeInvokeOnPresent(IDXGISwapChain* sc) {
#ifdef _MSC_VER
    DWORD ex_code = 0;
    if (!InvokeOnPresentSeh(sc, &ex_code)) {
        RecordDx11Fault("Present", ex_code);
    }
#else
    OnPresent(sc);
#endif
}

HRESULT STDMETHODCALLTYPE HookedPresent(IDXGISwapChain* sc, UINT sync_interval, UINT flags) {
    const bool already_in_present = g_in_present;
    ScopedThreadFlag present_guard(g_in_present);
    if (!already_in_present &&
        !g_faulted.load(std::memory_order_relaxed) &&
        !g_shutting_down.load(std::memory_order_relaxed)) {
        SafeInvokeOnPresent(sc);
    }
    return g_orig_present ? g_orig_present(sc, sync_interval, flags) : E_FAIL;
}

HRESULT STDMETHODCALLTYPE HookedPresent1(
    IDXGISwapChain1* sc1,
    UINT sync_interval,
    UINT present_flags,
    const DXGI_PRESENT_PARAMETERS* params) {
    const bool already_in_present = g_in_present;
    ScopedThreadFlag present_guard(g_in_present);
    if (!already_in_present &&
        !g_faulted.load(std::memory_order_relaxed) &&
        !g_shutting_down.load(std::memory_order_relaxed)) {
        SafeInvokeOnPresent(sc1);
    }
    return g_orig_present1 ? g_orig_present1(sc1, sync_interval, present_flags, params) : E_FAIL;
}

void PatchVTableEntry(void** vtable, size_t index, void* hook_fn, void** orig_out) {
    if (!vtable || !hook_fn) return;
    if (vtable[index] == hook_fn) return;
    DWORD old_prot = 0;
    if (VirtualProtect(&vtable[index], sizeof(void*), PAGE_EXECUTE_READWRITE, &old_prot)) {
        if (orig_out && !*orig_out) {
            *orig_out = vtable[index];
            std::atomic_thread_fence(std::memory_order_release);
        }
        InterlockedExchangePointer(&vtable[index], hook_fn);
        DWORD tmp_prot = 0;
        VirtualProtect(&vtable[index], sizeof(void*), old_prot, &tmp_prot);
    }
}

bool RestoreVTableEntryIfMatch(void** vtable, size_t index, void* expected_hook, void* orig_fn) {
    if (!vtable || !expected_hook || !orig_fn) return false;
    DWORD old_prot = 0;
    bool restored = false;
    if (VirtualProtect(&vtable[index], sizeof(void*), PAGE_EXECUTE_READWRITE, &old_prot)) {
        void* prev = InterlockedCompareExchangePointer(&vtable[index], orig_fn, expected_hook);
        restored = (prev == expected_hook);
        DWORD tmp_prot = 0;
        VirtualProtect(&vtable[index], sizeof(void*), old_prot, &tmp_prot);
    }
    return restored;
}

void EnsureContextVTableHooked(ID3D11DeviceContext* ctx) {
    if (!ctx) return;
    if (g_safe_skipped.load(std::memory_order_relaxed)) return;
    // Skip OMSetRenderTargets VTable patching if high-risk DXGI proxy overlays loaded late
    const uint32_t late_mask = DetectThirdPartyOverlayMask();
    if ((late_mask & (kOverlayMaskReShade | kOverlayMaskSpecialK)) != 0u) {
        if (!g_safe_skipped.exchange(true, std::memory_order_acq_rel)) {
            g_overlay_mask.store(late_mask, std::memory_order_relaxed);
            WriteDiagLogLine("[safe] High-risk DXGI proxy overlay detected late; skipping OMSetRenderTargets hook");
            UpdateCompatFlagsInSharedMemory();
        }
        return;
    }
    void** vt = *reinterpret_cast<void***>(ctx);
    if (!vt) return;
    const size_t fast_count = g_ctx_hook_count.load(std::memory_order_acquire);
    for (size_t i = 0; i < fast_count; ++i) {
        if (g_ctx_hooks[i].vtable == vt) {
            return;
        }
    }
    std::lock_guard<std::mutex> lock(g_ctx_hook_mutex);
    const size_t count = g_ctx_hook_count.load(std::memory_order_relaxed);
    for (size_t i = 0; i < count; ++i) {
        if (g_ctx_hooks[i].vtable == vt) {
            return;
        }
    }
    if (count >= kMaxContextHooks) {
        return;
    }
    ContextHookEntry entry = {};
    entry.vtable = vt;
    entry.orig_om = reinterpret_cast<OMSetRenderTargetsFn>(vt[33]);
    entry.orig_om_uav = reinterpret_cast<OMSetRenderTargetsAndUavFn>(vt[34]);
    // Publish original pointers BEFORE patching the vtable so a concurrent render thread
    // entering HookedOMSetRenderTargets immediately sees the exact original function.
    g_ctx_hooks[count] = entry;
    g_ctx_hook_count.store(count + 1, std::memory_order_release);
    PatchVTableEntry(vt, 33, reinterpret_cast<void*>(&HookedOMSetRenderTargets), nullptr);
    PatchVTableEntry(vt, 34, reinterpret_cast<void*>(&HookedOMSetRenderTargetsAndUav), nullptr);
}

void InstallDx11HooksThread() {
    try {
    // Wait up to 30 seconds for d3d11.dll and dxgi.dll (gracefully skip on OpenGL/Vulkan)
    for (int i = 0; i < 60 && g_running.load(); ++i) {
        if (GetModuleHandleW(L"d3d11.dll") && GetModuleHandleW(L"dxgi.dll")) {
            break;
        }
        SleepInterruptible(500);
    }
    if (!g_running.load() || g_shutting_down.load() || !GetModuleHandleW(L"d3d11.dll") || !GetModuleHandleW(L"dxgi.dll")) {
        WriteDiagLogLine("[init] d3d11.dll/dxgi.dll not loaded; hook skipped");
        return;
    }

    OpenSharedMemory();

    // Baseline settle wait so the game's primary D3D11 device & swapchain finish initializing first.
    SleepInterruptible(3000);
    if (!g_running.load() || g_shutting_down.load()) return;

    // Coexistence with Trucky / Overwolf / TruckersMP / ReShade overlays:
    // Wait for third-party hooks to finish initializing before attaching at the tail of the chain.
    uint32_t mask = DetectThirdPartyOverlayMask();
    if ((mask & kOverlayMaskOverwolf) == 0u && IsTruckyPluginLoaded()) {
        WriteDiagLogLine("[init] Third-party telemetry plugin detected; waiting up to 10s for overlay injection");
        g_hook_delayed.store(true, std::memory_order_relaxed);
        for (int i = 0; i < 40 && g_running.load() && !g_shutting_down.load(); ++i) {
            mask = DetectThirdPartyOverlayMask();
            if ((mask & kOverlayMaskOverwolf) != 0u) {
                break;
            }
            SleepInterruptible(250);
        }
    }
    if (!g_running.load() || g_shutting_down.load()) return;

    mask = DetectThirdPartyOverlayMask();
    g_overlay_mask.store(mask, std::memory_order_relaxed);
    if ((mask & (kOverlayMaskReShade | kOverlayMaskSpecialK)) != 0u) {
        g_safe_skipped.store(true, std::memory_order_relaxed);
        char skip_line[224] = {};
        std::snprintf(
            skip_line,
            sizeof(skip_line),
            "[safe] High-risk DXGI proxy overlay detected (mask=0x%X); skipping DX11 VTable hooks for safe coexistence",
            mask);
        WriteDiagLogLine(skip_line);
        UpdateCompatFlagsInSharedMemory();
        return;
    }
    if ((mask & (kOverlayMaskOverwolf | kOverlayMaskTruckersMp)) != 0u) {
        if ((mask & kOverlayMaskOverwolf) != 0u) {
            g_overwolf_detected.store(true, std::memory_order_relaxed);
        }
        g_hook_delayed.store(true, std::memory_order_relaxed);
        char wait_line[160] = {};
        std::snprintf(wait_line, sizeof(wait_line), "[init] Third-party overlay detected (mask=0x%X); waiting 3000ms for settle", mask);
        WriteDiagLogLine(wait_line);
        UpdateCompatFlagsInSharedMemory();
        SleepInterruptible(3000);
    }
    if (!g_running.load() || g_shutting_down.load()) return;

    WNDCLASSEXW wc = {};
    wc.cbSize = sizeof(WNDCLASSEXW);
    wc.lpfnWndProc = DefWindowProcW;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"EnjoyDtsDummyDx11";
    RegisterClassExW(&wc);
    HWND dummy = CreateWindowExW(0, wc.lpszClassName, L"", WS_OVERLAPPEDWINDOW, 0, 0, 8, 8, nullptr, nullptr, wc.hInstance, nullptr);
    if (!dummy) return;

    DXGI_SWAP_CHAIN_DESC sd = {};
    sd.BufferCount = 1;
    sd.BufferDesc.Width = 8;
    sd.BufferDesc.Height = 8;
    sd.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    sd.OutputWindow = dummy;
    sd.SampleDesc.Count = 1;
    sd.Windowed = TRUE;
    sd.SwapEffect = DXGI_SWAP_EFFECT_DISCARD;

    // Prefer software WARP driver first so we do not disturb GPU hardware context/overlay probes;
    // fall back to HARDWARE only if WARP is unavailable.
    IDXGISwapChain* sc = nullptr;
    ID3D11Device* dev = nullptr;
    ID3D11DeviceContext* ctx = nullptr;
    D3D_FEATURE_LEVEL fl = D3D_FEATURE_LEVEL_11_0;
    D3D_DRIVER_TYPE used_driver = D3D_DRIVER_TYPE_WARP;
    HRESULT hr = D3D11CreateDeviceAndSwapChain(
        nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, &fl, 1,
        D3D11_SDK_VERSION, &sd, &sc, &dev, nullptr, &ctx);
    if (FAILED(hr) || !sc || !ctx) {
        if (ctx) { ctx->Release(); ctx = nullptr; }
        if (dev) { dev->Release(); dev = nullptr; }
        if (sc) { sc->Release(); sc = nullptr; }
        used_driver = D3D_DRIVER_TYPE_HARDWARE;
        hr = D3D11CreateDeviceAndSwapChain(
            nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, 0, &fl, 1,
            D3D11_SDK_VERSION, &sd, &sc, &dev, nullptr, &ctx);
    }

    void** sc_vt = nullptr;
    void** sc1_vt = nullptr;
    void** sc3_vt = nullptr;
    if (SUCCEEDED(hr) && sc && ctx) {
        sc_vt = *reinterpret_cast<void***>(sc);
        IDXGISwapChain1* sc1 = nullptr;
        if (SUCCEEDED(sc->QueryInterface(__uuidof(IDXGISwapChain1), reinterpret_cast<void**>(&sc1))) && sc1) {
            sc1_vt = *reinterpret_cast<void***>(sc1);
            sc1->Release();
        }
        IDXGISwapChain3* sc3 = nullptr;
        if (SUCCEEDED(sc->QueryInterface(__uuidof(IDXGISwapChain3), reinterpret_cast<void**>(&sc3))) && sc3) {
            sc3_vt = *reinterpret_cast<void***>(sc3);
            sc3->Release();
        }
    }

    // Release probe objects BEFORE patching VTables so no overlay hook fires on the dummy swapchain.
    if (ctx) ctx->Release();
    if (dev) dev->Release();
    if (sc) sc->Release();

    if (sc_vt) {
        g_swapchain_vtable = sc_vt;
        if (!g_orig_present) {
            g_orig_present = reinterpret_cast<PresentFn>(g_swapchain_vtable[8]);
        }
        if (!g_orig_resize) {
            g_orig_resize = reinterpret_cast<ResizeBuffersFn>(g_swapchain_vtable[13]);
        }
        std::atomic_thread_fence(std::memory_order_release);
        PatchVTableEntry(g_swapchain_vtable, 8, reinterpret_cast<void*>(&HookedPresent), nullptr);
        PatchVTableEntry(g_swapchain_vtable, 13, reinterpret_cast<void*>(&HookedResizeBuffers), nullptr);

        if (sc1_vt) {
            g_swapchain1_vtable = sc1_vt;
            if (!g_orig_present1) {
                g_orig_present1 = reinterpret_cast<Present1Fn>(g_swapchain1_vtable[22]);
            }
            std::atomic_thread_fence(std::memory_order_release);
            PatchVTableEntry(g_swapchain1_vtable, 22, reinterpret_cast<void*>(&HookedPresent1), nullptr);
        }

        if (sc3_vt) {
            g_swapchain3_vtable = sc3_vt;
            if (!g_orig_resize1) {
                g_orig_resize1 = reinterpret_cast<ResizeBuffers1Fn>(g_swapchain3_vtable[39]);
            }
            std::atomic_thread_fence(std::memory_order_release);
            PatchVTableEntry(g_swapchain3_vtable, 39, reinterpret_cast<void*>(&HookedResizeBuffers1), nullptr);
        }

        g_hooks_installed.store(true, std::memory_order_release);
    }

    UpdateCompatFlagsInSharedMemory();

    char init_line[320] = {};
    std::snprintf(
        init_line,
        sizeof(init_line),
        "[init] hooks=%u driver=%s present1=%u resize1=%u overlay_mask=0x%X overwolf=%u delayed=%u hr=0x%08lX",
        g_hooks_installed.load() ? 1u : 0u,
        used_driver == D3D_DRIVER_TYPE_WARP ? "warp" : "hw",
        g_orig_present1 ? 1u : 0u,
        g_orig_resize1 ? 1u : 0u,
        g_overlay_mask.load(std::memory_order_relaxed),
        g_overwolf_detected.load(std::memory_order_relaxed) ? 1u : 0u,
        g_hook_delayed.load(std::memory_order_relaxed) ? 1u : 0u,
        static_cast<unsigned long>(hr));
    WriteDiagLogLine(init_line);

    DestroyWindow(dummy);
    UnregisterClassW(wc.lpszClassName, wc.hInstance);
    } catch (...) {
        g_safe_skipped.store(true, std::memory_order_relaxed);
        WriteDiagLogLine("[safe] Exception caught during DX11 hook init; safely disabled");
        UpdateCompatFlagsInSharedMemory();
    }
}

} // namespace detail

inline void Init(const char* telemetry_ini_path, bool enabled) {
    if (!enabled) {
        std::lock_guard<std::mutex> lock(detail::g_profile_mutex);
        detail::BuildProfilesIniPath(telemetry_ini_path);
        detail::WriteDiagLogLine("[init] DX11 hook disabled by enjoy_telemetry.ini (InGameDx11=0)");
        return;
    }
    if (detail::g_running.exchange(true)) return;
    detail::g_shutting_down.store(false);
    detail::g_faulted.store(false);
    detail::g_overwolf_detected.store(false);
    detail::g_hook_delayed.store(false);
    detail::g_safe_skipped.store(false);
    detail::g_overlay_mask.store(0u);
    detail::g_warmup_frames.store(0u);
    {
        std::lock_guard<std::mutex> lock(detail::g_profile_mutex);
        detail::BuildProfilesIniPath(telemetry_ini_path);
        detail::LoadProfileLocked("default");
    }
    detail::g_init_thread = std::thread(detail::InstallDx11HooksThread);
}

inline void UpdateTelemetry(
    const char* truck_id,
    float cabin_offset_x,
    float cabin_offset_y,
    float cabin_offset_z,
    bool low_beam,
    bool electric_enabled,
    bool engine_enabled) {
    detail::g_cabin_offset_x.store(cabin_offset_x);
    detail::g_cabin_offset_y.store(cabin_offset_y);
    detail::g_cabin_offset_z.store(cabin_offset_z);
    detail::g_low_beam.store(low_beam);
    detail::g_electric_on.store(electric_enabled);
    detail::g_engine_on.store(engine_enabled);

    const char* id = (truck_id && truck_id[0] != '\0') ? truck_id : "default";
    std::lock_guard<std::mutex> lock(detail::g_profile_mutex);
    if (std::strcmp(detail::g_current_truck_id, id) != 0) {
        std::strncpy(detail::g_current_truck_id, id, sizeof(detail::g_current_truck_id) - 1);
        detail::g_current_truck_id[sizeof(detail::g_current_truck_id) - 1] = '\0';
        detail::LoadProfileLocked(id);
        if (detail::g_frame_buf) {
            detail::g_frame_buf->header.desired_rt_index = detail::g_profile.desired_rt_index;
        }
    }
}

inline void Shutdown() {
    detail::g_shutting_down.store(true);
    if (!detail::g_running.exchange(false)) return;
    if (detail::g_init_thread.joinable()) {
        detail::g_init_thread.join();
    }
    if (detail::g_hooks_installed.exchange(false)) {
        if (detail::g_swapchain_vtable && detail::g_orig_present) {
            detail::RestoreVTableEntryIfMatch(
                detail::g_swapchain_vtable, 8,
                reinterpret_cast<void*>(&detail::HookedPresent),
                reinterpret_cast<void*>(detail::g_orig_present));
        }
        if (detail::g_swapchain_vtable && detail::g_orig_resize) {
            detail::RestoreVTableEntryIfMatch(
                detail::g_swapchain_vtable, 13,
                reinterpret_cast<void*>(&detail::HookedResizeBuffers),
                reinterpret_cast<void*>(detail::g_orig_resize));
        }
        if (detail::g_swapchain1_vtable && detail::g_orig_present1) {
            detail::RestoreVTableEntryIfMatch(
                detail::g_swapchain1_vtable, 22,
                reinterpret_cast<void*>(&detail::HookedPresent1),
                reinterpret_cast<void*>(detail::g_orig_present1));
        }
        if (detail::g_swapchain3_vtable && detail::g_orig_resize1) {
            detail::RestoreVTableEntryIfMatch(
                detail::g_swapchain3_vtable, 39,
                reinterpret_cast<void*>(&detail::HookedResizeBuffers1),
                reinterpret_cast<void*>(detail::g_orig_resize1));
        }
        std::lock_guard<std::mutex> lock(detail::g_ctx_hook_mutex);
        const size_t count = detail::g_ctx_hook_count.load(std::memory_order_acquire);
        for (size_t i = 0; i < count; ++i) {
            if (detail::g_ctx_hooks[i].vtable && detail::g_ctx_hooks[i].orig_om) {
                detail::RestoreVTableEntryIfMatch(
                    detail::g_ctx_hooks[i].vtable, 33,
                    reinterpret_cast<void*>(&detail::HookedOMSetRenderTargets),
                    reinterpret_cast<void*>(detail::g_ctx_hooks[i].orig_om));
            }
            if (detail::g_ctx_hooks[i].vtable && detail::g_ctx_hooks[i].orig_om_uav) {
                detail::RestoreVTableEntryIfMatch(
                    detail::g_ctx_hooks[i].vtable, 34,
                    reinterpret_cast<void*>(&detail::HookedOMSetRenderTargetsAndUav),
                    reinterpret_cast<void*>(detail::g_ctx_hooks[i].orig_om_uav));
            }
        }
        detail::g_ctx_hook_count.store(0, std::memory_order_release);
    }
    {
        std::lock_guard<std::mutex> rl(detail::g_rt_mutex);
        detail::ClearRtVector(detail::g_frame_candidates);
        detail::ClearRtVector(detail::g_committed_candidates);
        detail::g_last_bound_res = nullptr;
    }
    detail::g_game_hwnd = NULL;
    {
        std::unique_lock<std::mutex> d3d_lock(detail::g_d3d_mutex, std::try_to_lock);
        if (d3d_lock.owns_lock()) {
            detail::ReleaseD3DResources();
            detail::g_main_swapchain = nullptr;
        }
    }
    detail::CloseSharedMemory();
}

#else

inline void Init(const char*, bool) {}
inline void UpdateTelemetry(const char*, float, float, float, bool, bool, bool) {}
inline void Shutdown() {}

#endif

} // namespace enjoy_dx11
