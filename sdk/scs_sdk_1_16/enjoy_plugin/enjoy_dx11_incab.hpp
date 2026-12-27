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
    if (w < 192u || w > 2048u || h < 128u || h > 1024u) {
        return 0u;
    }
    if (IsBackbufferOrFraction(w, h, bb_w, bb_h)) {
        return 0u;
    }

    int32_t score = 100;
    if (!has_dsv) {
        score += 80;
    }
    if (IsPowerOfTwo(w) && IsPowerOfTwo(h)) {
        score += 50;
    }
    if (w == 512u && h == 256u) {
        score += 120;
    } else if (w == 1024u && h == 512u) {
        score += 100;
    } else if (w == 512u && h == 512u) {
        score += 90;
    } else if ((w == 800u && h == 480u) || (w == 1024u && h == 256u) || (w == 640u && h == 360u)) {
        score += 80;
    } else if (w == 256u && h == 256u) {
        score += 30;
    }

    if (w > h && (w * 10u) <= (h * 30u)) {
        score += 40;
    } else if (h > w) {
        score -= 60;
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
    return float4(rgb, is_extra_screen > 0.5 ? 0.97 : 1.0);
}
)";

// Global state
std::atomic<bool> g_running(false);
std::atomic<bool> g_hooks_installed(false);
std::atomic<bool> g_shutting_down(false);
std::atomic<bool> g_faulted(false);
std::atomic<bool> g_overwolf_detected(false);
std::atomic<bool> g_hook_delayed(false);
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

std::atomic<bool> g_extra_visible(false);
std::atomic<bool> g_placement_mode(false);
std::atomic<bool> g_touch_mode(false);

uint32_t g_last_nav_cycle_seq = 0;
uint32_t g_last_extra_reset_seq = 0;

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

// Game window subclass
HWND g_game_hwnd = NULL;
WNDPROC g_orig_wndproc = nullptr;
bool g_dragging = false;
int g_drag_last_x = 0;
int g_drag_last_y = 0;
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
ID3D11RenderTargetView* g_last_bound_rtv = nullptr;

// Hotkey edge detection
bool g_prev_f8 = false;
bool g_prev_f9 = false;
bool g_prev_alt_q = false;
bool g_prev_alt_n = false;
bool g_prev_ctrl_1 = false;
bool g_prev_enter = false;
bool g_prev_esc = false;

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
    return flags;
}

void UpdateCompatFlagsInSharedMemory() {
    if (g_frame_buf && g_frame_buf->header.magic == kFrameMagic) {
        g_frame_buf->header.reserved[0] = ComputeCompatFlags();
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

void PushInputEvent(uint32_t kind, float x_norm, float y_norm, int32_t wheel_delta) {
    if (!g_input_ring || g_input_ring->magic != kInputMagic) return;
    const uint32_t seq = g_input_ring->write_seq + 1;
    const uint32_t idx = seq % kInputRingSize;
    g_input_ring->events[idx].seq = seq;
    g_input_ring->events[idx].kind = kind;
    g_input_ring->events[idx].x_norm = std::clamp(x_norm, 0.0f, 1.0f);
    g_input_ring->events[idx].y_norm = std::clamp(y_norm, 0.0f, 1.0f);
    g_input_ring->events[idx].wheel_delta = wheel_delta;
    std::atomic_thread_fence(std::memory_order_release);
    g_input_ring->write_seq = seq;
}

void ComputeExtraScreenBounds(float& out_left, float& out_top, float& out_right, float& out_bottom) {
    ScreenProfile p;
    {
        std::lock_guard<std::mutex> lock(g_profile_mutex);
        p = g_profile;
    }
    const float aspect = (g_bb_height > 0) ? (static_cast<float>(g_bb_width) / static_cast<float>(g_bb_height)) : (16.0f / 9.0f);
    const float sx = p.scale * (static_cast<float>(kFrameWidth) / static_cast<float>(kFrameHeight));
    const float sy = p.scale;
    const float inv_z = 1.0f / (std::max)(0.35f, p.distance);
    const float half_w = (sx * inv_z) / (std::max)(0.5f, aspect);
    const float half_h = sy * inv_z;
    out_left = p.pos_x - half_w;
    out_right = p.pos_x + half_w;
    out_bottom = p.pos_y - half_h;
    out_top = p.pos_y + half_h;
}

bool MapClientToExtraScreenUv(int cx, int cy, float& u, float& v) {
    if (g_bb_width == 0 || g_bb_height == 0) return false;
    const float nx = (static_cast<float>(cx) / static_cast<float>(g_bb_width)) * 2.0f - 1.0f;
    const float ny = 1.0f - (static_cast<float>(cy) / static_cast<float>(g_bb_height)) * 2.0f;
    float l = 0, t = 0, r = 0, b = 0;
    ComputeExtraScreenBounds(l, t, r, b);
    if (nx < l || nx > r || ny < b || ny > t) return false;
    u = (nx - l) / (std::max)(0.0001f, r - l);
    v = (t - ny) / (std::max)(0.0001f, t - b);
    return true;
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

void ResetExtraScreenProfile() {
    std::lock_guard<std::mutex> lock(g_profile_mutex);
    const int32_t keep_rt = g_profile.desired_rt_index;
    g_profile = ScreenProfile{};
    g_profile.desired_rt_index = keep_rt;
    SaveProfileLocked();
}

LRESULT CALLBACK HookedWndProc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (g_extra_visible.load() && g_placement_mode.load()) {
        switch (msg) {
            case WM_MOUSEWHEEL: {
                const short delta = GET_WHEEL_DELTA_WPARAM(wp);
                std::lock_guard<std::mutex> lock(g_profile_mutex);
                g_profile.scale = std::clamp(g_profile.scale + (delta > 0 ? 0.03f : -0.03f), 0.22f, 1.35f);
                return 0;
            }
            case WM_LBUTTONDOWN: {
                g_dragging = true;
                g_drag_last_x = GET_X_LPARAM(lp);
                g_drag_last_y = GET_Y_LPARAM(lp);
                return 0;
            }
            case WM_LBUTTONUP: {
                g_dragging = false;
                return 0;
            }
            case WM_MOUSEMOVE: {
                if (g_dragging && g_bb_width > 0 && g_bb_height > 0) {
                    const int x = GET_X_LPARAM(lp);
                    const int y = GET_Y_LPARAM(lp);
                    const float dx = static_cast<float>(x - g_drag_last_x) / static_cast<float>(g_bb_width) * 2.0f;
                    const float dy = static_cast<float>(y - g_drag_last_y) / static_cast<float>(g_bb_height) * 2.0f;
                    g_drag_last_x = x;
                    g_drag_last_y = y;
                    std::lock_guard<std::mutex> lock(g_profile_mutex);
                    g_profile.pos_x = std::clamp(g_profile.pos_x + dx, -1.2f, 1.2f);
                    g_profile.pos_y = std::clamp(g_profile.pos_y - dy, -1.2f, 1.2f);
                    return 0;
                }
                break;
            }
            default:
                break;
        }
    } else if (g_extra_visible.load() && g_touch_mode.load()) {
        switch (msg) {
            case WM_MOUSEMOVE:
            case WM_LBUTTONDOWN:
            case WM_LBUTTONUP:
            case WM_MOUSEWHEEL: {
                POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) };
                if (msg == WM_MOUSEWHEEL) {
                    ScreenToClient(hwnd, &pt);
                }
                float u = 0.0f, v = 0.0f;
                if (MapClientToExtraScreenUv(pt.x, pt.y, u, v)) {
                    uint32_t kind = kInputMove;
                    int32_t wheel = 0;
                    if (msg == WM_LBUTTONDOWN) kind = kInputDown;
                    else if (msg == WM_LBUTTONUP) kind = kInputUp;
                    else if (msg == WM_MOUSEWHEEL) {
                        kind = kInputWheel;
                        wheel = GET_WHEEL_DELTA_WPARAM(wp);
                    }
                    PushInputEvent(kind, u, v, wheel);
                    return 0;
                }
                break;
            }
            default:
                break;
        }
    }

    if (g_orig_wndproc) {
        return CallWindowProcW(g_orig_wndproc, hwnd, msg, wp, lp);
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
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
        g_orig_wndproc = reinterpret_cast<WNDPROC>(
            SetWindowLongPtrW(g_game_hwnd, GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(HookedWndProc)));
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
           fmt == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;
}

bool IsColorOrTypelessNavFormat(DXGI_FORMAT fmt) {
    return IsColorNavFormat(fmt) ||
           fmt == DXGI_FORMAT_R8G8B8A8_TYPELESS ||
           fmt == DXGI_FORMAT_B8G8R8A8_TYPELESS;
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

void PollHotkeysAndPlacement() {
    auto key_down = [](int vk) -> bool {
        return (GetAsyncKeyState(vk) & 0x8000) != 0;
    };
    const bool alt = key_down(VK_LMENU) || key_down(VK_MENU);
    const bool ctrl = key_down(VK_CONTROL);

    const bool f8 = key_down(VK_F8);
    const bool f9 = key_down(VK_F9);
    const bool alt_q = alt && key_down('Q');
    const bool alt_n = alt && key_down('N');
    const bool ctrl_1 = ctrl && key_down('1');
    const bool enter = key_down(VK_RETURN);
    const bool esc = key_down(VK_ESCAPE);

    HWND fg = GetForegroundWindow();
    DWORD fg_pid = 0;
    if (fg != NULL) {
        GetWindowThreadProcessId(fg, &fg_pid);
    }
    const bool game_foreground =
        (fg != NULL) && ((g_game_hwnd != NULL && fg == g_game_hwnd) || fg_pid == GetCurrentProcessId());

    if (!game_foreground) {
        g_prev_f8 = f8;
        g_prev_f9 = f9;
        g_prev_alt_q = alt_q;
        g_prev_alt_n = alt_n;
        g_prev_ctrl_1 = ctrl_1;
        g_prev_enter = enter;
        g_prev_esc = esc;
        return;
    }

    // F8: extra screen On / off
    if (ShouldTriggerGameHotkey(game_foreground, f8, g_prev_f8)) {
        const bool next = !g_extra_visible.load();
        g_extra_visible.store(next);
        if (!next) {
            g_placement_mode.store(false);
            g_touch_mode.store(false);
        }
    }
    g_prev_f8 = f8;

    // F9: placement mode toggle
    if (ShouldTriggerGameHotkey(game_foreground, f9, g_prev_f9)) {
        if (!g_placement_mode.load()) {
            g_extra_visible.store(true);
            g_touch_mode.store(false);
            {
                std::lock_guard<std::mutex> lock(g_profile_mutex);
                g_profile_backup = g_profile;
            }
            g_placement_mode.store(true);
        } else {
            {
                std::lock_guard<std::mutex> lock(g_profile_mutex);
                SaveProfileLocked();
            }
            g_placement_mode.store(false);
        }
    }
    g_prev_f9 = f9;

    // Left Alt + Q: Bring it back to default position
    if (ShouldTriggerGameHotkey(game_foreground, alt_q, g_prev_alt_q)) {
        g_extra_visible.store(true);
        ResetExtraScreenProfile();
    }
    g_prev_alt_q = alt_q;

    // Left Alt + N: Cycle detected native GPS render targets
    if (ShouldTriggerGameHotkey(game_foreground, alt_n, g_prev_alt_n)) {
        CycleNavTarget();
    }
    g_prev_alt_n = alt_n;

    // Ctrl + 1: Touch interaction mode On / off (Alt+D never used)
    if (ShouldTriggerGameHotkey(game_foreground, ctrl_1, g_prev_ctrl_1)) {
        if (g_extra_visible.load()) {
            g_placement_mode.store(false);
            g_touch_mode.store(!g_touch_mode.load());
        }
    }
    g_prev_ctrl_1 = ctrl_1;

    // Continuous keys while in placement mode
    if (g_placement_mode.load()) {
        if (ShouldTriggerGameHotkey(game_foreground, enter, g_prev_enter)) {
            std::lock_guard<std::mutex> lock(g_profile_mutex);
            SaveProfileLocked();
            g_placement_mode.store(false);
        }
        g_prev_enter = enter;

        if (ShouldTriggerGameHotkey(game_foreground, esc, g_prev_esc)) {
            std::lock_guard<std::mutex> lock(g_profile_mutex);
            g_profile = g_profile_backup;
            g_placement_mode.store(false);
        }
        g_prev_esc = esc;

        std::lock_guard<std::mutex> lock(g_profile_mutex);
        if (key_down('A')) g_profile.yaw_deg = std::clamp(g_profile.yaw_deg - 1.2f, -45.0f, 45.0f);
        if (key_down('D')) g_profile.yaw_deg = std::clamp(g_profile.yaw_deg + 1.2f, -45.0f, 45.0f);
        if (key_down('W')) g_profile.pitch_deg = std::clamp(g_profile.pitch_deg + 1.0f, -35.0f, 35.0f);
        if (key_down('S')) g_profile.pitch_deg = std::clamp(g_profile.pitch_deg - 1.0f, -35.0f, 35.0f);
        if (key_down('Q')) g_profile.distance = std::clamp(g_profile.distance - 0.015f, 0.55f, 2.0f);
        if (key_down('E')) g_profile.distance = std::clamp(g_profile.distance + 0.015f, 0.55f, 2.0f);
        if (key_down(VK_LEFT)) g_profile.pos_x = std::clamp(g_profile.pos_x - 0.01f, -1.2f, 1.2f);
        if (key_down(VK_RIGHT)) g_profile.pos_x = std::clamp(g_profile.pos_x + 0.01f, -1.2f, 1.2f);
        if (key_down(VK_UP)) g_profile.pos_y = std::clamp(g_profile.pos_y + 0.01f, -1.2f, 1.2f);
        if (key_down(VK_DOWN)) g_profile.pos_y = std::clamp(g_profile.pos_y - 0.01f, -1.2f, 1.2f);
    } else {
        g_prev_enter = enter;
        g_prev_esc = esc;
    }
}

void ClearRtVector(std::vector<RtCandidate>& vec) {
    for (auto& c : vec) {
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
    std::unique_lock<std::mutex> d3d_lock(g_d3d_mutex, std::try_to_lock);
    if (!d3d_lock.owns_lock()) {
        return;
    }
    if (!g_context || g_context != ctx) {
        return;
    }
    g_om_hook_hits.fetch_add(1, std::memory_order_relaxed);

    // When ETS2 switches away from the selected committed GPS RT, draw DTS-G1D3 onto it.
    // Do NOT limit to once per frame so multi-pass GPS rendering cannot overwrite our output.
    const uint32_t flags = g_frame_buf ? g_frame_buf->header.flags : kFlagNavEmbedEnabled;
    const bool nav_enabled = (flags & kFlagNavEmbedEnabled) != 0;
    if (nav_enabled && g_last_bound_rtv) {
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
            if (sel >= 0 && g_committed_candidates[static_cast<size_t>(sel)].rtv == g_last_bound_rtv) {
                matched = g_committed_candidates[static_cast<size_t>(sel)];
                if (matched.rtv) matched.rtv->AddRef();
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
                }
            }
            matched.rtv->Release();
        }
    }

    g_last_bound_rtv = (num_views == 1 && rtvs && rtvs[0]) ? rtvs[0] : nullptr;

    // Track 2D offscreen dashboard/GPS RT candidates (including DSV-clipped & mipmapped RTs)
    if (num_views == 1 && rtvs && rtvs[0]) {
        D3D11_RENDER_TARGET_VIEW_DESC rtvd = {};
        rtvs[0]->GetDesc(&rtvd);
        if (rtvd.ViewDimension == D3D11_RTV_DIMENSION_TEXTURE2D && IsColorNavFormat(rtvd.Format)) {
            ID3D11Resource* res = nullptr;
            rtvs[0]->GetResource(&res);
            if (res) {
                ID3D11Texture2D* tex = nullptr;
                if (SUCCEEDED(res->QueryInterface(__uuidof(ID3D11Texture2D), reinterpret_cast<void**>(&tex))) && tex) {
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
                            if (c.rtv == rtvs[0]) {
                                if (score > c.score) {
                                    c.score = score;
                                    c.has_dsv = has_dsv;
                                }
                                updated = true;
                                break;
                            }
                        }
                        if (!updated && g_frame_candidates.size() < kMaxRtCandidates) {
                            rtvs[0]->AddRef();
                            g_frame_candidates.push_back(RtCandidate{
                                rtvs[0],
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
                res->Release();
            }
        }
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
        g_last_bound_rtv = nullptr;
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
        g_orig_wndproc = nullptr;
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

    if ((warmup == kWarmupPresentFrames || (g_present_count % 60u) == 0u) &&
        !g_overwolf_detected.load(std::memory_order_relaxed) &&
        IsOverwolfOverlayLoaded()) {
        g_overwolf_detected.store(true, std::memory_order_relaxed);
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
        g_last_bound_rtv = nullptr;
    }

    g_present_count += 1;
    if (!g_diag_logged && g_present_count >= 120) {
        g_diag_logged = true;
        char hdr_line[320] = {};
        std::snprintf(
            hdr_line,
            sizeof(hdr_line),
            "[diag] frame=%u bb=%ux%u ctx_hooks=%zu om_hits=%u nav_draws=%u overwolf=%u delayed=%u faulted=%u",
            g_present_count,
            g_bb_width,
            g_bb_height,
            g_ctx_hook_count.load(std::memory_order_acquire),
            g_om_hook_hits.load(std::memory_order_relaxed),
            g_nav_draw_count.load(std::memory_order_relaxed),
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
            g_extra_visible.store(true);
            ResetExtraScreenProfile();
        }

        g_frame_buf->header.game_heartbeat_ms = GetTickCount64();
        g_frame_buf->header.dx11_hook_active = 1;
        {
            std::lock_guard<std::mutex> rl(g_rt_mutex);
            g_frame_buf->header.detected_rt_count = static_cast<uint32_t>(g_committed_candidates.size());
        }
        g_frame_buf->header.extra_visible = g_extra_visible.load() ? 1u : 0u;
        g_frame_buf->header.placement_mode = g_placement_mode.load() ? 1u : 0u;
        g_frame_buf->header.touch_mode = g_touch_mode.load() ? 1u : 0u;
        g_frame_buf->header.om_hook_hits = g_om_hook_hits.load(std::memory_order_relaxed);
        g_frame_buf->header.nav_draw_count = g_nav_draw_count.load(std::memory_order_relaxed);
        g_frame_buf->header.reserved[0] = ComputeCompatFlags();
    }

    PollHotkeysAndPlacement();
    UploadLatestFrameIfNeeded();

    if (g_extra_visible.load() && g_uploaded_seq != 0) {
        ID3D11Texture2D* bb = nullptr;
        if (SUCCEEDED(sc->GetBuffer(0, __uuidof(ID3D11Texture2D), reinterpret_cast<void**>(&bb))) && bb) {
            ID3D11RenderTargetView* bb_rtv = nullptr;
            if (SUCCEEDED(g_device->CreateRenderTargetView(bb, nullptr, &bb_rtv)) && bb_rtv) {
                D3D11StateGuard guard(g_context);
                {
                    ScopedThreadFlag draw_guard(g_in_internal_draw);
                    CallOrigOMSetRenderTargets(g_context, 1, &bb_rtv, nullptr);
                }

                ScreenProfile p;
                {
                    std::lock_guard<std::mutex> lock(g_profile_mutex);
                    p = g_profile;
                }
                const uint32_t frame_flags = g_frame_buf ? g_frame_buf->header.flags : 0u;
                const bool powered_off = (frame_flags & kFlagPoweredOff) != 0;
                const bool dimmer = (frame_flags & kFlagNightDimmer) != 0 && g_low_beam.load();

                ShaderConstants sc_data = {};
                sc_data.pos_x = p.pos_x;
                sc_data.pos_y = p.pos_y;
                sc_data.scale_x = p.scale * (static_cast<float>(kFrameWidth) / static_cast<float>(kFrameHeight));
                sc_data.scale_y = p.scale;
                sc_data.yaw_rad = p.yaw_deg * 0.0174532925f;
                sc_data.pitch_rad = p.pitch_deg * 0.0174532925f;
                sc_data.distance = p.distance;
                sc_data.aspect = (g_bb_height > 0) ? (static_cast<float>(g_bb_width) / static_cast<float>(g_bb_height)) : (16.0f / 9.0f);
                sc_data.shake_x = std::clamp(g_cabin_offset_x.load() * 0.08f, -0.015f, 0.015f);
                sc_data.shake_y = std::clamp(g_cabin_offset_y.load() * 0.08f, -0.015f, 0.015f);
                sc_data.dimmer = dimmer ? 0.72f : 1.0f;
                sc_data.powered_off = powered_off ? 1.0f : 0.0f;
                sc_data.is_extra_screen = 1.0f;
                sc_data.is_srgb_rt = 0.0f;

                DrawQuadToCurrentTarget(sc_data, static_cast<float>(g_bb_width), static_cast<float>(g_bb_height));
                bb_rtv->Release();
            }
            bb->Release();
        }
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

    // Coexistence with Trucky / Overwolf overlay:
    // Let Overwolf inject (typically ~4s after SCS telemetry init) and finish its DXGI/VTable hooks
    // before enjoy_dx11 attaches on top of the chain.
    if (!IsOverwolfOverlayLoaded() && IsTruckyPluginLoaded()) {
        WriteDiagLogLine("[init] TruckyTelemetry.dll detected; waiting up to 10s for Overwolf overlay injection");
        g_hook_delayed.store(true, std::memory_order_relaxed);
        for (int i = 0; i < 40 && g_running.load() && !g_shutting_down.load(); ++i) {
            if (IsOverwolfOverlayLoaded()) {
                break;
            }
            SleepInterruptible(250);
        }
    }
    if (!g_running.load() || g_shutting_down.load()) return;

    if (IsOverwolfOverlayLoaded()) {
        g_overwolf_detected.store(true, std::memory_order_relaxed);
        g_hook_delayed.store(true, std::memory_order_relaxed);
        WriteDiagLogLine("[init] Overwolf overlay detected; waiting 3000ms for graphics hook settle");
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

    IDXGISwapChain* sc = nullptr;
    ID3D11Device* dev = nullptr;
    ID3D11DeviceContext* ctx = nullptr;
    D3D_FEATURE_LEVEL fl = D3D_FEATURE_LEVEL_11_0;
    const HRESULT hr = D3D11CreateDeviceAndSwapChain(
        nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, 0, &fl, 1,
        D3D11_SDK_VERSION, &sd, &sc, &dev, nullptr, &ctx);

    if (SUCCEEDED(hr) && sc && ctx) {
        g_swapchain_vtable = *reinterpret_cast<void***>(sc);
        if (!g_orig_present) {
            g_orig_present = reinterpret_cast<PresentFn>(g_swapchain_vtable[8]);
        }
        if (!g_orig_resize) {
            g_orig_resize = reinterpret_cast<ResizeBuffersFn>(g_swapchain_vtable[13]);
        }
        std::atomic_thread_fence(std::memory_order_release);
        PatchVTableEntry(g_swapchain_vtable, 8, reinterpret_cast<void*>(&HookedPresent), nullptr);
        PatchVTableEntry(g_swapchain_vtable, 13, reinterpret_cast<void*>(&HookedResizeBuffers), nullptr);

        IDXGISwapChain1* sc1 = nullptr;
        if (SUCCEEDED(sc->QueryInterface(__uuidof(IDXGISwapChain1), reinterpret_cast<void**>(&sc1))) && sc1) {
            g_swapchain1_vtable = *reinterpret_cast<void***>(sc1);
            if (!g_orig_present1) {
                g_orig_present1 = reinterpret_cast<Present1Fn>(g_swapchain1_vtable[22]);
            }
            std::atomic_thread_fence(std::memory_order_release);
            PatchVTableEntry(g_swapchain1_vtable, 22, reinterpret_cast<void*>(&HookedPresent1), nullptr);
            sc1->Release();
        }

        IDXGISwapChain3* sc3 = nullptr;
        if (SUCCEEDED(sc->QueryInterface(__uuidof(IDXGISwapChain3), reinterpret_cast<void**>(&sc3))) && sc3) {
            g_swapchain3_vtable = *reinterpret_cast<void***>(sc3);
            if (!g_orig_resize1) {
                g_orig_resize1 = reinterpret_cast<ResizeBuffers1Fn>(g_swapchain3_vtable[39]);
            }
            std::atomic_thread_fence(std::memory_order_release);
            PatchVTableEntry(g_swapchain3_vtable, 39, reinterpret_cast<void*>(&HookedResizeBuffers1), nullptr);
            sc3->Release();
        }

        EnsureContextVTableHooked(ctx);
        g_hooks_installed.store(true, std::memory_order_release);
    }

    if (ctx) ctx->Release();
    if (dev) dev->Release();
    if (sc) sc->Release();

    // Also pre-hook the single-threaded ID3D11DeviceContext vtable (used by ETS2/ATS)
    ID3D11Device* st_dev = nullptr;
    ID3D11DeviceContext* st_ctx = nullptr;
    const HRESULT st_hr = D3D11CreateDevice(
        nullptr,
        D3D_DRIVER_TYPE_HARDWARE,
        nullptr,
        D3D11_CREATE_DEVICE_SINGLETHREADED,
        &fl,
        1,
        D3D11_SDK_VERSION,
        &st_dev,
        nullptr,
        &st_ctx);
    if (SUCCEEDED(st_hr) && st_ctx) {
        EnsureContextVTableHooked(st_ctx);
    }
    if (st_ctx) st_ctx->Release();
    if (st_dev) st_dev->Release();

    UpdateCompatFlagsInSharedMemory();

    char init_line[320] = {};
    std::snprintf(
        init_line,
        sizeof(init_line),
        "[init] hooks=%u present1=%u resize1=%u ctx_vtables=%zu overwolf=%u delayed=%u hr=0x%08lX st_hr=0x%08lX",
        g_hooks_installed.load() ? 1u : 0u,
        g_orig_present1 ? 1u : 0u,
        g_orig_resize1 ? 1u : 0u,
        g_ctx_hook_count.load(std::memory_order_acquire),
        g_overwolf_detected.load(std::memory_order_relaxed) ? 1u : 0u,
        g_hook_delayed.load(std::memory_order_relaxed) ? 1u : 0u,
        static_cast<unsigned long>(hr),
        static_cast<unsigned long>(st_hr));
    WriteDiagLogLine(init_line);

    DestroyWindow(dummy);
    UnregisterClassW(wc.lpszClassName, wc.hInstance);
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
        detail::g_last_bound_rtv = nullptr;
    }
    if (detail::g_game_hwnd && detail::g_orig_wndproc) {
        if (IsWindow(detail::g_game_hwnd)) {
            const LONG_PTR current_proc = GetWindowLongPtrW(detail::g_game_hwnd, GWLP_WNDPROC);
            if (current_proc == reinterpret_cast<LONG_PTR>(detail::HookedWndProc)) {
                SetWindowLongPtrW(detail::g_game_hwnd, GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(detail::g_orig_wndproc));
            }
        }
        detail::g_orig_wndproc = nullptr;
        detail::g_game_hwnd = NULL;
    }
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
