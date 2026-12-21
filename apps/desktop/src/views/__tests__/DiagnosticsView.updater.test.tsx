import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type {
  AutoUpdaterStatus,
  SystemDiagnosticsReport,
} from "../../types/tachograph";
import { DiagnosticsView } from "../DiagnosticsView";

const BASE_REPORT: SystemDiagnosticsReport = {
  tokenConfigured: true,
  portalReachable: true,
  pendingQueueCount: 0,
  localTelemetryPort: 3001,
  companionPort: 3002,
  distributionChannel: "direct",
  selfUpdaterEnabled: true,
  bundledPluginAvailable: true,
  bundledPluginSha256: "abcdef0123456789",
  lastError: null,
  games: [],
};

const BASE_PROPS = {
  report: BASE_REPORT,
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
};

const makeStatus = (
  overrides: Partial<AutoUpdaterStatus>
): AutoUpdaterStatus => ({
  enabled: true,
  phase: "idle",
  currentVersion: "0.1.47",
  availableVersion: null,
  lastCheckedUnix: null,
  blockedReason: null,
  lastError: null,
  ...overrides,
});

describe("DiagnosticsView auto-updater status display", () => {
  it("renders idle auto-update label by default for direct installer builds", () => {
    const html = renderToStaticMarkup(
      React.createElement(DiagnosticsView, BASE_PROPS)
    );
    expect(html).toContain("通常インストーラー版 (アイドル時自動更新)");
  });

  it("renders downloading status with target version", () => {
    const html = renderToStaticMarkup(
      React.createElement(DiagnosticsView, {
        ...BASE_PROPS,
        updaterStatus: makeStatus({
          phase: "downloading",
          availableVersion: "0.1.48",
        }),
      })
    );
    expect(html).toContain("v0.1.48 ダウンロード中");
  });

  it("renders waiting_for_idle status with target version", () => {
    const html = renderToStaticMarkup(
      React.createElement(DiagnosticsView, {
        ...BASE_PROPS,
        updaterStatus: makeStatus({
          phase: "waiting_for_idle",
          availableVersion: "0.1.48",
          blockedReason: "ゲーム起動中のため待機",
        }),
      })
    );
    expect(html).toContain("v0.1.48 待機中 (アイドル時に自動適用)");
  });

  it("renders installing status with target version", () => {
    const html = renderToStaticMarkup(
      React.createElement(DiagnosticsView, {
        ...BASE_PROPS,
        updaterStatus: makeStatus({
          phase: "installing",
          availableVersion: "0.1.48",
        }),
      })
    );
    expect(html).toContain("v0.1.48 自動適用中");
  });

  it("preserves Microsoft Store label regardless of updaterStatus", () => {
    const html = renderToStaticMarkup(
      React.createElement(DiagnosticsView, {
        ...BASE_PROPS,
        report: {
          ...BASE_REPORT,
          distributionChannel: "microsoft_store",
          selfUpdaterEnabled: false,
        },
        updaterStatus: makeStatus({
          phase: "waiting_for_idle",
          availableVersion: "0.1.48",
        }),
      })
    );
    expect(html).toContain("Microsoft Store (MSIX・Store管理)");
    expect(html).not.toContain("v0.1.48");
  });
});
