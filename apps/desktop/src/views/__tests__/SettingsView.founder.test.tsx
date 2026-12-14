import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { DEFAULT_FEATURE_FLAGS } from "../../types/tachograph";
import {
  DEFAULT_EARTH_LAN_URL,
  SettingsView,
  invokeEarthExtractAndSync,
  invokeEarthScanSources,
  resolveEffectiveLanUrlOverride,
  sanitizeEarthError,
} from "../SettingsView";

const OS_EMOJI_REGEX = /\p{Extended_Pictographic}/u;

const BASE_PROPS = {
  smartAutoMode: true,
  voiceEnabled: true,
  drivingPattern: "A" as const,
  overlayState: {
    enabled: false,
    clickThrough: false,
    alwaysOnTop: false,
    opacity: 0.92,
  },
  companionInfo: null,
  featureFlags: DEFAULT_FEATURE_FLAGS,
  onToggleSmartAuto: () => {},
  onToggleVoice: () => {},
  onChangeDrivingPattern: () => {},
  onUpdateOverlay: () => {},
  onToggleCompanion: () => {},
  onToggleFeatureFlag: () => {},
  onBack: () => {},
};

describe("Task 1.6: SettingsView Founder-only ENJOY Earth Map Extraction & LAN Sync UI", () => {
  it("renders NOTHING from the ENJOY Earth panel when canExtractEarthMap is omitted", () => {
    const html = renderToStaticMarkup(React.createElement(SettingsView, BASE_PROPS));

    expect(html).not.toContain("ENJOY Earth マップ抽出・LAN同期 (Founder限定)");
    expect(html).not.toContain("抽出して LAN 転送");
    expect(html).not.toContain("ローカルフォルダ書き出し");
    expect(html).not.toContain("未指定時はポータル発行の LAN URL を自動使用");
    expect(html).not.toContain("10.0.0.103:9443");
    expect(html).not.toContain("SAKURAJIMAP");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("renders NOTHING from the ENJOY Earth panel when canExtractEarthMap is false", () => {
    const html = renderToStaticMarkup(
      React.createElement(SettingsView, {
        ...BASE_PROPS,
        canExtractEarthMap: false,
        telemetryToken: "tok_regular_driver",
      })
    );

    expect(html).not.toContain("ENJOY Earth マップ抽出・LAN同期 (Founder限定)");
    expect(html).not.toContain("抽出して LAN 転送");
    expect(html).not.toContain("ローカルフォルダ書き出し");
    expect(html).not.toContain("未指定時はポータル発行の LAN URL を自動使用");
    expect(html).not.toContain("10.0.0.103:9443");
    expect(html).not.toContain("Steam環境をスキャン");
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("renders the full Founder panel with dataset selector, LAN URL, and actions when canExtractEarthMap is true", () => {
    const html = renderToStaticMarkup(
      React.createElement(SettingsView, {
        ...BASE_PROPS,
        canExtractEarthMap: true,
        telemetryToken: "tok_founder_secret_never_in_dom",
        portalUrl: "https://portal.truckers.jp",
      })
    );

    expect(html).toContain("ENJOY Earth マップ抽出・LAN同期 (Founder限定)");
    expect(html).toContain("ETS2");
    expect(html).toContain("ATS");
    expect(html).toContain("SAKURAJIMAP");
    expect(html).toContain("Steam環境をスキャン");
    expect(DEFAULT_EARTH_LAN_URL).toBe("");
    expect(html).toContain("未指定時はポータル発行の LAN URL を自動使用");
    expect(html).toContain("抽出して LAN 転送");
    expect(html).toContain("ローカルフォルダ書き出し");
    // Must never leak telemetryToken into rendered DOM
    expect(html).not.toContain("tok_founder_secret_never_in_dom");
    // Must contain ZERO OS emojis
    expect(OS_EMOJI_REGEX.test(html)).toBe(false);
  });

  it("invokeEarthScanSources calls earth_scan_sources with exact arguments and sanitizes errors", async () => {
    const mockInvoke = vi.fn().mockResolvedValueOnce([
      {
        dataset: "ets2",
        gameDir: "C:\\Games\\ETS2",
        buildId: "12345678",
        scsFiles: ["base.scs", "base_map.scs", "dlc_iberia.scs"],
        dlcNames: ["dlc_iberia"],
      },
    ]);

    const sources = await invokeEarthScanSources(
      {
        token: "tok_founder_scan_999",
        portalUrl: "https://portal.truckers.jp",
      },
      mockInvoke
    );

    expect(mockInvoke).toHaveBeenCalledTimes(1);
    expect(mockInvoke).toHaveBeenCalledWith("earth_scan_sources", {
      token: "tok_founder_scan_999",
      portalUrl: "https://portal.truckers.jp",
    });
    expect(sources).toHaveLength(1);
    expect(sources[0].buildId).toBe("12345678");

    // Verify token redaction on error propagation
    const failingInvoke = vi
      .fn()
      .mockRejectedValueOnce(new Error("403 denied for tok_founder_scan_999"));
    await expect(
      invokeEarthScanSources(
        { token: "tok_founder_scan_999", portalUrl: "https://portal.truckers.jp" },
        failingInvoke
      )
    ).rejects.toThrow(/403 denied for \[REDACTED\]/);
  });

  it("invokeEarthExtractAndSync passes exact command name and args for LAN delta sync", async () => {
    const mockReport = {
      dataset: "ets2",
      buildId: "12345678",
      extractedSectors: 120,
      totalFiles: 510,
      uploadedFiles: 12,
      reusedFiles: 498,
      transferredBytes: 12_345_678,
      speedMbps: 845.2,
      versionPath: "/v12345678/ets2",
      exportedLocalDir: null,
    };
    const mockInvoke = vi.fn().mockResolvedValueOnce(mockReport);

    const report = await invokeEarthExtractAndSync(
      {
        token: "tok_founder_lan_111",
        dataset: "ets2",
        sourceDirOverride: null,
        modPaths: [],
        lanUrlOverride: "http://10.0.0.103:9443",
        exportLocalDir: null,
        portalUrl: "https://portal.truckers.jp",
      },
      mockInvoke
    );

    expect(mockInvoke).toHaveBeenCalledWith("earth_extract_and_lan_sync", {
      token: "tok_founder_lan_111",
      dataset: "ets2",
      sourceDirOverride: null,
      modPaths: [],
      lanUrlOverride: "http://10.0.0.103:9443",
      exportLocalDir: null,
      portalUrl: "https://portal.truckers.jp",
    });
    expect(report.versionPath).toBe("/v12345678/ets2");
    expect(report.reusedFiles).toBe(498);
  });

  it("invokeEarthExtractAndSync passes exportLocalDir and clears lanUrlOverride for offline USB/rsync export", async () => {
    const mockReport = {
      dataset: "sakurajimap",
      buildId: "local-1700000000",
      extractedSectors: 42,
      totalFiles: 180,
      uploadedFiles: 180,
      reusedFiles: 0,
      transferredBytes: 42_000_000,
      speedMbps: 0,
      versionPath: null,
      exportedLocalDir: "/mnt/usb/sakurajimap",
    };
    const mockInvoke = vi.fn().mockResolvedValueOnce(mockReport);

    const report = await invokeEarthExtractAndSync(
      {
        token: "tok_founder_usb_222",
        dataset: "sakurajimap",
        sourceDirOverride: null,
        modPaths: ["C:\\Mods\\sakurajimap_map.scs", "  "],
        lanUrlOverride: "http://10.0.0.103:9443",
        exportLocalDir: "/mnt/usb/sakurajimap",
        portalUrl: "https://portal.truckers.jp",
      },
      mockInvoke
    );

    expect(mockInvoke).toHaveBeenCalledWith("earth_extract_and_lan_sync", {
      token: "tok_founder_usb_222",
      dataset: "sakurajimap",
      sourceDirOverride: null,
      modPaths: ["C:\\Mods\\sakurajimap_map.scs"],
      lanUrlOverride: null,
      exportLocalDir: "/mnt/usb/sakurajimap",
      portalUrl: "https://portal.truckers.jp",
    });
    expect(report.exportedLocalDir).toBe("/mnt/usb/sakurajimap");
  });

  it("invokeEarthExtractAndSync propagates errors without leaking telemetryToken", async () => {
    const secret = "tok_ultra_secret_founder_xyz";
    const failingInvoke = vi
      .fn()
      .mockRejectedValueOnce(`Sync failed with token=${secret} at LAN endpoint`);

    await expect(
      invokeEarthExtractAndSync(
        {
          token: secret,
          dataset: "ats",
          lanUrlOverride: "http://10.0.0.103:9443",
        },
        failingInvoke
      )
    ).rejects.toThrow("Sync failed with token=[REDACTED] at LAN endpoint");

    expect(sanitizeEarthError(`err ${secret}`, [secret])).toBe("err [REDACTED]");
  });

  it("resolveEffectiveLanUrlOverride returns null for default/blank URL so Portal grant URL applies, and preserves custom overrides", async () => {
    expect(resolveEffectiveLanUrlOverride(DEFAULT_EARTH_LAN_URL)).toBeNull();
    expect(resolveEffectiveLanUrlOverride(`  ${DEFAULT_EARTH_LAN_URL}  `)).toBeNull();
    expect(resolveEffectiveLanUrlOverride("")).toBeNull();
    expect(resolveEffectiveLanUrlOverride("   ")).toBeNull();
    expect(resolveEffectiveLanUrlOverride(" http://10.0.0.200:9443 ")).toBe(
      "http://10.0.0.200:9443"
    );

    const mockInvoke = vi.fn().mockResolvedValueOnce({
      dataset: "ets2",
      buildId: "12345678",
      extractedSectors: 10,
      totalFiles: 20,
      uploadedFiles: 5,
      reusedFiles: 15,
      transferredBytes: 1024,
      speedMbps: 500,
      versionPath: "/v12345678/ets2",
      exportedLocalDir: null,
    });

    await invokeEarthExtractAndSync(
      {
        token: "tok_founder_default_lan",
        dataset: "ets2",
        lanUrlOverride: resolveEffectiveLanUrlOverride(DEFAULT_EARTH_LAN_URL),
        exportLocalDir: null,
        portalUrl: "https://portal.truckers.jp",
      },
      mockInvoke
    );

    expect(mockInvoke).toHaveBeenCalledWith("earth_extract_and_lan_sync", {
      token: "tok_founder_default_lan",
      dataset: "ets2",
      sourceDirOverride: null,
      modPaths: [],
      lanUrlOverride: null,
      exportLocalDir: null,
      portalUrl: "https://portal.truckers.jp",
    });
  });

  it("supports SAKURAJIMAP Phase 2 LAN sync invocation with Mod .scs paths cleanly", async () => {
    const mockInvoke = vi.fn().mockResolvedValueOnce({
      dataset: "sakurajimap",
      buildId: "20261214",
      extractedSectors: 24,
      totalFiles: 120,
      uploadedFiles: 20,
      reusedFiles: 100,
      transferredBytes: 4096,
      speedMbps: 920,
      versionPath: "/v20261214/sakurajimap",
      exportedLocalDir: null,
    });

    const report = await invokeEarthExtractAndSync(
      {
        token: "tok_founder_sakura_999",
        dataset: "sakurajimap",
        sourceDirOverride: "C:\\Games\\ETS2",
        modPaths: ["C:\\Mods\\sakurajimap_base.scs", "C:\\Mods\\sakurajimap_def.scs"],
        lanUrlOverride: "http://10.0.0.103:9443",
        exportLocalDir: null,
        portalUrl: "https://portal.truckers.jp",
      },
      mockInvoke
    );

    expect(mockInvoke).toHaveBeenCalledWith("earth_extract_and_lan_sync", {
      token: "tok_founder_sakura_999",
      dataset: "sakurajimap",
      sourceDirOverride: "C:\\Games\\ETS2",
      modPaths: ["C:\\Mods\\sakurajimap_base.scs", "C:\\Mods\\sakurajimap_def.scs"],
      lanUrlOverride: "http://10.0.0.103:9443",
      exportLocalDir: null,
      portalUrl: "https://portal.truckers.jp",
    });
    expect(report.versionPath).toBe("/v20261214/sakurajimap");
  });
});
