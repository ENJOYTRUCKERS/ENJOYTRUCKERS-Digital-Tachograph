import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { DEFAULT_FEATURE_FLAGS } from "../../types/tachograph";
import { InCabPlacementOverlay } from "../../components/shell/InCabPlacementOverlay";
import { DiagnosticsView } from "../DiagnosticsView";
import { PowerOffView } from "../PowerOffView";
import { SettingsView } from "../SettingsView";

const OS_EMOJI_REGEX = /\p{Extended_Pictographic}/u;

describe("Hardware & UX upgrade UI components", () => {
  it("renders PowerOffView cleanly for engine and electric modes with zero OS emojis", () => {
    const engineHtml = renderToStaticMarkup(
      React.createElement(PowerOffView, {
        ignitionMode: "engine",
        isGameConnected: true,
        electricEnabled: true,
        engineEnabled: false,
        onManualPowerOn: () => {},
      })
    );
    expect(engineHtml).toContain("電源待機中（エンジン始動待ち）");
    expect(engineHtml).toContain("手動電源ON（設定・整備）");
    expect(engineHtml).toContain("ゲーム:接続中");
    expect(engineHtml).toContain("ACC:ON");
    expect(engineHtml).toContain("ENG:OFF");
    expect(OS_EMOJI_REGEX.test(engineHtml)).toBe(false);

    const accHtml = renderToStaticMarkup(
      React.createElement(PowerOffView, {
        ignitionMode: "electric",
        onManualPowerOn: () => {},
      })
    );
    expect(accHtml).toContain("電源待機中（ACC電源ON待ち）");
    expect(OS_EMOJI_REGEX.test(accHtml)).toBe(false);
  });

  it("renders InCabPlacementOverlay with 4 corner handles and truck key without OS emojis", () => {
    const html = renderToStaticMarkup(
      React.createElement(InCabPlacementOverlay, {
        truckId: "scania.s_2016",
        profile: {
          truck_id: "scania.s_2016",
          x: 24,
          y: 24,
          width: 420,
          height: 252,
          tilt_x_deg: 5,
          tilt_y_deg: -8,
          rotate_z_deg: 0,
          perspective_px: 900,
          corner_offsets: null,
          opacity: 0.94,
          bezel_enabled: true,
          dimmer_enabled: true,
          cabin_shake_strength: 0.35,
          hide_on_pause: true,
        },
        onChangeProfile: () => {},
        onSaveProfile: () => {},
        onResetProfile: () => {},
        onClose: () => {},
      })
    );
    expect(html).toContain("インキャブ 3D 配置調整モード");
    expect(html).toContain("scania.s_2016");
    expect(html).toContain("ダッシュボードナビ (標準)");
    expect(html).toContain("右下ナビ枠");
    expect(html).toContain("左下");
    expect(html).toContain("左上コーナーを調整");
    expect(html).toContain("右上コーナーを調整");
    expect(html).toContain("右下コーナーを調整");
    expect(html).toContain("左下コーナーを調整");
    expect(html).toContain("この車種に保存");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("renders DiagnosticsView with port fallback status and bind error without OS emojis", () => {
    const html = renderToStaticMarkup(
      React.createElement(DiagnosticsView, {
        report: {
          tokenConfigured: true,
          portalReachable: true,
          pendingQueueCount: 0,
          localTelemetryPort: 39101,
          preferredTelemetryPort: 3001,
          telemetryPortFallbackActive: true,
          telemetryListenerRunning: true,
          telemetryBindError: "sample bind error",
          companionPort: 39202,
          companionPortFallbackActive: true,
          games: [],
        },
        isRunning: false,
        isRepairing: false,
        canSyncCities: false,
        isSyncingDlc: false,
        isSyncingCities: false,
        citySyncResult: null,
        onRunDiagnostics: () => {},
        onRepairPlugin: () => {},
        onManualInstallPlugin: () => {},
        onFlushQueue: () => {},
        onSyncDlc: () => {},
        onSyncCities: () => {},
        onBack: () => {},
      })
    );
    expect(html).toContain("127.0.0.1:39101 (自動回避)");
    expect(html).toContain(":39202 (自動回避)");
    expect(html).toContain("sample bind error");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("renders SettingsView with all 5 new hardware/UX sections and offline QR SVG without OS emojis", () => {
    const html = renderToStaticMarkup(
      React.createElement(SettingsView, {
        smartAutoMode: true,
        voiceEnabled: true,
        drivingPattern: "A",
        overlayState: {
          enabled: false,
          clickThrough: false,
          alwaysOnTop: false,
          opacity: 0.92,
        },
        companionInfo: {
          running: true,
          port: 3002,
          url: "http://192.0.2.50:3002",
          lanIp: "192.0.2.50",
          connectedClients: 2,
          pinEnabled: true,
          pinCode: "4821",
        },
        featureFlags: DEFAULT_FEATURE_FLAGS,
        portStatus: {
          activePort: 39101,
          preferredPort: 3001,
          fallbackActive: true,
          running: true,
          bindError: null,
        },
        inCabConfig: {
          enabled: true,
          toggle_visible_hotkey: "F8",
          placement_mode_hotkey: "F9",
          interact_hotkey: "Ctrl+1",
          profiles: {},
        },
        windowDisplayConfig: {
          targetMonitorName: "DISPLAY2",
          alwaysFullscreen: true,
          windowLocked: true,
          borderlessFixed: true,
          alwaysOnTop: true,
          savedBounds: null,
          layoutPresets: [
            {
              id: "p1",
              name: "実機ナビ全画面",
              targetMonitorName: "DISPLAY2",
              alwaysFullscreen: true,
              windowLocked: true,
              borderlessFixed: true,
              alwaysOnTop: true,
              bounds: null,
            },
          ],
        },
        monitors: [
          {
            name: "DISPLAY1",
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scaleFactor: 1,
            isPrimary: true,
          },
          {
            name: "DISPLAY2",
            x: 1920,
            y: 0,
            width: 800,
            height: 480,
            scaleFactor: 1,
            isPrimary: false,
          },
        ],
        ignitionPowerMode: "engine",
        ignitionOffBehavior: "blackout",
        ignitionShutdownDelaySec: 5,
        isGameConnected: true,
        electricEnabled: true,
        engineEnabled: false,
        manualPowerOverride: true,
        onResumeAutoIgnition: () => {},
        onTestVoicePhrase: () => {},
        inGameStatus: {
          dx11HookActive: true,
          navEmbedEnabled: true,
          detectedRtCount: 3,
          activeRtIndex: 0,
          activeRtWidth: 512,
          activeRtHeight: 256,
          desiredRtIndex: -1,
          extraVisible: false,
          placementMode: false,
          touchMode: false,
        },
        inGameNavEmbedEnabled: true,
        onToggleInGameNavEmbed: () => {},
        onCycleInGameNavTarget: () => {},
        onResetInGameExtraScreen: () => {},
        onToggleSmartAuto: () => {},
        onToggleVoice: () => {},
        onChangeDrivingPattern: () => {},
        onUpdateOverlay: () => {},
        onToggleCompanion: () => {},
        onToggleCompanionPin: () => {},
        onRebindTelemetryPort: () => {},
        onUpdateInCabConfig: () => {},
        onOpenInCabPlacement: () => {},
        onRefreshMonitors: () => {},
        onUpdateWindowDisplay: () => {},
        onSaveWindowPreset: () => {},
        onApplyWindowPreset: () => {},
        onDeleteWindowPreset: () => {},
        onResetWindowNormal: () => {},
        onChangeIgnitionSettings: () => {},
        onToggleFeatureFlag: () => {},
        onBack: () => {},
      })
    );
    expect(html).toContain("ローカル受信ポート設定");
    expect(html).toContain("使用中: 39101 (自動回避)");
    expect(html).toContain("エンジン始動（電源投入）連動");
    expect(html).toContain("ACC:ON");
    expect(html).toContain("ENG:OFF");
    expect(html).toContain("手動電源ON中");
    expect(html).toContain("車載スピーカー強調 EQ（OFF=試聴基準）");
    expect(html).toContain("試聴: 起動案内");
    expect(html).toContain("試聴: 出庫");
    expect(html).toContain("試聴: 帰庫確認");
    expect(html).toContain("試聴: 高速道");
    expect(html).toContain("試聴: 荷積み");
    expect(html).toContain("ゲーム内ナビ自動埋め込み ＆ 3D 追加スクリーン");
    expect(html).not.toContain("YMN");
    expect(html).not.toContain("ymn");
    expect(html).not.toContain("Trucky");
    expect(html).toContain("ハイブリッド（推奨）");
    expect(html).toContain("ネイティブ透過のみ（完全非干渉）");
    expect(html).toContain("DX11稼働中 (候補:3)");
    expect(html).toContain("Left Alt+Q");
    expect(html).toContain("Left Alt+N");
    expect(html).not.toContain("Alt+D");
    expect(html).toContain("専用ディスプレイ・ウィンドウ固定");
    expect(html).toContain("実機ナビ全画面");
    expect(html).toContain("スマホ・タブレット完全ミラー配信中");
    expect(html).toContain("接続中: 2/8台");
    expect(html).toContain("PIN: 4821");
    expect(html).toContain("QRコード: http://192.0.2.50:3002");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("shows active nav embed and minimized status badges in SettingsView", () => {
    const baseProps = {
      smartAutoMode: true,
      voiceEnabled: true,
      drivingPattern: "D" as const,
      overlayState: {
        enabled: false,
        clickThrough: false,
        alwaysOnTop: false,
        opacity: 0.92,
      },
      companionInfo: {
        running: false,
        url: "",
        ip: "",
        lanIp: null,
        port: 3002,
        activeClients: 0,
        maxClients: 8,
        pinEnabled: false,
        fallbackActive: false,
      },
      featureFlags: DEFAULT_FEATURE_FLAGS,
      inCabConfig: {
        enabled: false,
        toggle_visible_hotkey: "F8",
        placement_mode_hotkey: "F9",
        interact_hotkey: "Ctrl+1",
        profiles: {},
      },
      inGameNavEmbedEnabled: true,
      onToggleSmartAuto: () => {},
      onToggleVoice: () => {},
      onChangeDrivingPattern: () => {},
      onUpdateOverlay: () => {},
      onToggleCompanion: () => {},
      onUpdateInCabConfig: () => {},
      onToggleFeatureFlag: () => {},
      onBack: () => {},
    };

    const activeHtml = renderToStaticMarkup(
      React.createElement(SettingsView, {
        ...baseProps,
        inGameStatus: {
          dx11HookActive: true,
          navEmbedEnabled: true,
          detectedRtCount: 4,
          activeRtIndex: 0,
          activeRtWidth: 512,
          activeRtHeight: 256,
          desiredRtIndex: -1,
          extraVisible: false,
          placementMode: false,
          touchMode: false,
          navDrawCount: 42,
          windowMinimized: false,
        },
      })
    );
    expect(activeHtml).toContain("ナビ埋込稼働中 [0: 512x256]");
    expect(activeHtml).not.toContain("YMN");
    expect(activeHtml).not.toContain("Trucky");

    const minimizedHtml = renderToStaticMarkup(
      React.createElement(SettingsView, {
        ...baseProps,
        inGameStatus: {
          dx11HookActive: true,
          navEmbedEnabled: true,
          detectedRtCount: 4,
          activeRtIndex: 0,
          activeRtWidth: 512,
          activeRtHeight: 256,
          desiredRtIndex: -1,
          extraVisible: false,
          placementMode: false,
          touchMode: false,
          navDrawCount: 10,
          windowMinimized: true,
        },
      })
    );
    expect(minimizedHtml).toContain("最小化中（映像停止）");
    expect(OS_EMOJI_REGEX.test(activeHtml)).toBe(false);
    expect(OS_EMOJI_REGEX.test(minimizedHtml)).toBe(false);
  });
});
