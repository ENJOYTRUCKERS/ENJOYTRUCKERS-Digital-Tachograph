#include <cassert>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <string>
#include <vector>

#define ENJOY_TELEMETRY_UNIT_TEST
#include "enjoy_telemetry.cpp"

namespace {

struct RegisteredChannel {
    std::string name;
    scs_u32_t index;
    scs_value_type_t type;
    scs_telemetry_channel_callback_t callback;
    scs_context_t context;
};

struct RegisteredEvent {
    scs_event_t event;
    scs_telemetry_event_callback_t callback;
    scs_context_t context;
};

std::vector<RegisteredChannel> g_channels;
std::vector<RegisteredEvent> g_events;

SCSAPI_RESULT fake_register_for_event(
    const scs_event_t event,
    const scs_telemetry_event_callback_t callback,
    const scs_context_t context) {
    g_events.push_back({event, callback, context});
    return SCS_RESULT_ok;
}

SCSAPI_RESULT fake_unregister_from_event(const scs_event_t) {
    return SCS_RESULT_ok;
}

SCSAPI_RESULT fake_register_for_channel(
    const scs_string_t name,
    const scs_u32_t index,
    const scs_value_type_t type,
    const scs_u32_t,
    const scs_telemetry_channel_callback_t callback,
    const scs_context_t context) {
    g_channels.push_back({name ? std::string(name) : "", index, type, callback, context});
    return SCS_RESULT_ok;
}

SCSAPI_RESULT fake_unregister_from_channel(
    const scs_string_t,
    const scs_u32_t,
    const scs_value_type_t) {
    return SCS_RESULT_ok;
}

void fake_log(const scs_log_type_t, const scs_string_t) {}

const RegisteredChannel* FindChannel(const char* name, scs_u32_t index = SCS_U32_NIL) {
    for (const auto& ch : g_channels) {
        if (ch.name == name && ch.index == index) {
            return &ch;
        }
    }
    return nullptr;
}

const RegisteredEvent* FindEvent(scs_event_t ev) {
    for (const auto& item : g_events) {
        if (item.event == ev) {
            return &item;
        }
    }
    return nullptr;
}

int g_failures = 0;

void Expect(bool cond, const std::string& msg) {
    if (!cond) {
        std::cerr << "FAIL: " << msg << "\n";
        ++g_failures;
    }
}

void SetWheelState(scs_u32_t wheelIdx, bool onGround, scs_u32_t substanceIdx) {
    const auto* groundCh = FindChannel(SCS_TELEMETRY_TRUCK_CHANNEL_wheel_on_ground, wheelIdx);
    const auto* subCh = FindChannel(SCS_TELEMETRY_TRUCK_CHANNEL_wheel_substance, wheelIdx);
    assert(groundCh != nullptr && subCh != nullptr);

    scs_value_t groundVal{};
    groundVal.type = SCS_VALUE_TYPE_bool;
    groundVal.value_bool.value = onGround ? 1 : 0;
    groundCh->callback(groundCh->name.c_str(), wheelIdx, &groundVal, groundCh->context);

    scs_value_t subVal{};
    subVal.type = SCS_VALUE_TYPE_u32;
    subVal.value_u32.value = substanceIdx;
    subCh->callback(subCh->name.c_str(), wheelIdx, &subVal, subCh->context);
}

} // namespace

int main() {
    scs_telemetry_init_params_v101_t params{};
    params.common.game_id = "eut2";
    params.common.game_name = "Euro Truck Simulator 2";
    params.common.game_version = SCS_MAKE_VERSION(1, 53);
    params.common.log = fake_log;
    params.register_for_event = fake_register_for_event;
    params.unregister_from_event = fake_unregister_from_event;
    params.register_for_channel = fake_register_for_channel;
    params.unregister_from_channel = fake_unregister_from_channel;

    const scs_result_t initRes = scs_telemetry_init(SCS_TELEMETRY_VERSION_1_01, &params);
    Expect(initRes == SCS_RESULT_ok, "scs_telemetry_init should return SCS_RESULT_ok");

    // 1. Auxiliary front/roof lights must be registered as u32 (not bool)
    const auto* auxFrontCh = FindChannel(SCS_TELEMETRY_TRUCK_CHANNEL_light_aux_front);
    const auto* auxRoofCh = FindChannel(SCS_TELEMETRY_TRUCK_CHANNEL_light_aux_roof);
    Expect(auxFrontCh != nullptr, "truck.light.aux.front channel must be registered");
    Expect(auxRoofCh != nullptr, "truck.light.aux.roof channel must be registered");
    if (auxFrontCh) {
        Expect(
            auxFrontCh->type == SCS_VALUE_TYPE_u32,
            "truck.light.aux.front must be registered with SCS_VALUE_TYPE_u32");
        if (auxFrontCh->type == SCS_VALUE_TYPE_u32) {
            scs_value_t v{};
            v.type = SCS_VALUE_TYPE_u32;
            v.value_u32.value = 1; // dimmed
            auxFrontCh->callback(auxFrontCh->name.c_str(), SCS_U32_NIL, &v, auxFrontCh->context);
            Expect(current_state.aux_front == true, "aux_front should be true for level 1 (dimmed)");

            v.value_u32.value = 2; // full
            auxFrontCh->callback(auxFrontCh->name.c_str(), SCS_U32_NIL, &v, auxFrontCh->context);
            Expect(current_state.aux_front == true, "aux_front should be true for level 2 (full)");

            v.value_u32.value = 0; // off
            auxFrontCh->callback(auxFrontCh->name.c_str(), SCS_U32_NIL, &v, auxFrontCh->context);
            Expect(current_state.aux_front == false, "aux_front should be false for level 0 (off)");
        }
    }
    if (auxRoofCh) {
        Expect(
            auxRoofCh->type == SCS_VALUE_TYPE_u32,
            "truck.light.aux.roof must be registered with SCS_VALUE_TYPE_u32");
        if (auxRoofCh->type == SCS_VALUE_TYPE_u32) {
            scs_value_t v{};
            v.type = SCS_VALUE_TYPE_u32;
            v.value_u32.value = 2; // full
            auxRoofCh->callback(auxRoofCh->name.c_str(), SCS_U32_NIL, &v, auxRoofCh->context);
            Expect(current_state.aux_roof == true, "aux_roof should be true for level 2 (full)");

            v.value_u32.value = 0; // off
            auxRoofCh->callback(auxRoofCh->name.c_str(), SCS_U32_NIL, &v, auxRoofCh->context);
            Expect(current_state.aux_roof == false, "aux_roof should be false for level 0 (off)");
        }
    }

    // 2. Wheel substance offroad detection
    const std::vector<std::string> substances = {
        "asphalt",               // 0 - paved
        "static",                // 1 - ubiquitous bridge/prefab/model surface (must NOT be offroad)
        "generic",               // 2 - generic surface (must NOT be offroad)
        "concrete",              // 3 - paved
        "bridge",                // 4 - bridge deck
        "metal",                 // 5 - metal/ferry/bridge
        "wood",                  // 6 - wooden deck/bridge
        "brick",                 // 7 - brick pavement
        "rumble",                // 8 - rumble strip
        "curb",                  // 9 - curb
        "rail",                  // 10 - railway crossing
        "road_snow",             // 11 - winter mod paved road
        "promods_custom_surface",// 12 - unknown mod surface (safe default)
        "asphalt_dirty",         // 13 - dirty asphalt (paved takes precedence)
        "grass",                 // 14 - offroad
        "gravel",                // 15 - offroad
        "dirt",                  // 16 - offroad
        "sand",                  // 17 - offroad
        "mud",                   // 18 - offroad
        "road_gravel",           // 19 - unpaved gravel road
        "dirt_road",             // 20 - unpaved dirt road
        "shoulder",              // 21 - soft shoulder
    };

    std::vector<scs_named_value_t> attrs(substances.size() + 1);
    for (size_t i = 0; i < substances.size(); ++i) {
        attrs[i].name = "id";
        attrs[i].index = static_cast<scs_u32_t>(i);
        attrs[i].value.type = SCS_VALUE_TYPE_string;
        attrs[i].value.value_string.value = substances[i].c_str();
    }
    attrs[substances.size()].name = nullptr;

    scs_telemetry_configuration_t cfg{};
    cfg.id = SCS_TELEMETRY_CONFIG_substances;
    cfg.attributes = attrs.data();

    const auto* cfgEv = FindEvent(SCS_TELEMETRY_EVENT_configuration);
    assert(cfgEv != nullptr);
    cfgEv->callback(SCS_TELEMETRY_EVENT_configuration, &cfg, cfgEv->context);

    // Ensure all wheels start on paved asphalt
    for (scs_u32_t w = 0; w < kTrackedWheels; ++w) {
        SetWheelState(w, true, 0);
    }

    for (size_t i = 0; i <= 13; ++i) {
        SetWheelState(0, true, static_cast<scs_u32_t>(i));
        Expect(
            current_state.wheel_offroad == false,
            "substance '" + substances[i] + "' must NOT trigger wheel_offroad");
    }

    for (size_t i = 14; i < substances.size(); ++i) {
        SetWheelState(0, true, static_cast<scs_u32_t>(i));
        Expect(
            current_state.wheel_offroad == true,
            "substance '" + substances[i] + "' MUST trigger wheel_offroad");
    }

    // Off-ground wheel over grass must NOT trigger wheel_offroad
    SetWheelState(0, false, 14);
    Expect(current_state.wheel_offroad == false, "off-ground wheel must not trigger wheel_offroad");

    // 3. Game foreground hotkey guard
    Expect(
        enjoy_dx11::ShouldTriggerGameHotkey(false, true, false) == false,
        "hotkey must not trigger when game window is not foreground");
    Expect(
        enjoy_dx11::ShouldTriggerGameHotkey(false, false, false) == false,
        "hotkey must not trigger when unpressed and not foreground");
    Expect(
        enjoy_dx11::ShouldTriggerGameHotkey(true, true, false) == true,
        "hotkey must trigger on rising edge while game window is foreground");
    Expect(
        enjoy_dx11::ShouldTriggerGameHotkey(true, true, true) == false,
        "hotkey must not repeat while held down");
    Expect(
        enjoy_dx11::ShouldTriggerGameHotkey(true, false, true) == false,
        "hotkey must not trigger on key release");

    // 4. Nav RT candidate scoring & selection invariants
    const uint32_t score_gps_512 = enjoy_dx11::ScoreNavRtCandidate(
        512, 256, 1920, 1080, 1, 1, 1, true, true, false);
    const uint32_t score_gps_1024 = enjoy_dx11::ScoreNavRtCandidate(
        1024, 512, 1920, 1080, 1, 1, 1, true, true, false);
    const uint32_t score_gps_800 = enjoy_dx11::ScoreNavRtCandidate(
        800, 480, 1920, 1080, 1, 1, 1, true, true, false);
    const uint32_t score_mirror_dsv = enjoy_dx11::ScoreNavRtCandidate(
        512, 256, 1920, 1080, 1, 1, 1, true, true, true);
    const uint32_t score_bb_full = enjoy_dx11::ScoreNavRtCandidate(
        1920, 1080, 1920, 1080, 1, 1, 1, true, true, false);
    const uint32_t score_bb_half = enjoy_dx11::ScoreNavRtCandidate(
        960, 540, 1920, 1080, 1, 1, 1, true, true, false);
    const uint32_t score_bb_quarter = enjoy_dx11::ScoreNavRtCandidate(
        480, 270, 1920, 1080, 1, 1, 1, true, true, false);
    const uint32_t score_bb_eighth = enjoy_dx11::ScoreNavRtCandidate(
        240, 135, 1920, 1080, 1, 1, 1, true, true, false);

    Expect(score_gps_512 > score_mirror_dsv, "2D 512x256 GPS must outrank 3D mirror with DSV");
    Expect(score_gps_1024 > score_mirror_dsv, "2D 1024x512 GPS must outrank 3D mirror with DSV");
    Expect(score_gps_800 > score_mirror_dsv, "2D 800x480 GPS must outrank 3D mirror with DSV");
    Expect(score_mirror_dsv >= 1u, "DSV candidate must remain selectable manually");
    Expect(score_bb_full == 0u, "backbuffer size must be rejected");
    Expect(score_bb_half == 0u, "half backbuffer size must be rejected");
    Expect(score_bb_quarter == 0u, "quarter backbuffer size must be rejected");
    Expect(score_bb_eighth == 0u, "eighth backbuffer size must be rejected");

    Expect(enjoy_dx11::SelectCommittedRtIndex(-1, 3) == 0, "auto selects index 0");
    Expect(enjoy_dx11::SelectCommittedRtIndex(-1, 0) == -1, "auto returns -1 when empty");
    Expect(enjoy_dx11::SelectCommittedRtIndex(-2, 3) == -1, "off (-2) always returns -1");
    Expect(enjoy_dx11::SelectCommittedRtIndex(2, 3) == 2, "explicit valid index preserved");
    Expect(enjoy_dx11::SelectCommittedRtIndex(9, 3) == 0, "out-of-range index falls back to 0");

    scs_telemetry_shutdown();

    if (g_failures > 0) {
        std::cerr << "TOTAL FAILURES: " << g_failures << "\n";
        return 1;
    }
    std::cout << "ALL C++ TELEMETRY TESTS PASSED\n";
    return 0;
}
