import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CheckCircle2, RefreshCw, Usb } from "lucide-react";
import type {
  PeripheralConfig,
  PeripheralDeviceInfo,
  PeripheralTestResult,
} from "../types/tachograph";

interface PeripheralManagerPanelProps {
  hardwareFrameEnabled?: boolean;
  sixStatusWidgetEnabled?: boolean;
  dtsTealTheme?: boolean;
  onToggleHardwareFrame?: () => void;
  onToggleSixStatusWidget?: () => void;
  onToggleTealTheme?: () => void;
}

export const PeripheralManagerPanel: React.FC<PeripheralManagerPanelProps> = ({
  hardwareFrameEnabled = true,
  sixStatusWidgetEnabled = false,
  dtsTealTheme = true,
  onToggleHardwareFrame,
  onToggleSixStatusWidget,
  onToggleTealTheme,
}) => {
  const [devices, setDevices] = useState<PeripheralDeviceInfo[]>([]);
  const [config, setConfig] = useState<PeripheralConfig>({
    preferRealHardware: {},
    alcoholWatchDir: "",
    localIcSalt: "",
    sixStatusBindings: [],
  });
  const [scanning, setScanning] = useState(false);
  const [testMsg, setTestMsg] = useState<string | null>(null);

  const scan = async () => {
    setScanning(true);
    try {
      const [list, cfg] = await Promise.all([
        invoke<PeripheralDeviceInfo[]>("scan_hardware_peripherals"),
        invoke<PeripheralConfig>("get_peripheral_config"),
      ]);
      setDevices(list);
      setConfig(cfg);
    } catch {
      setTestMsg("周辺機器スキャンに失敗しました");
    } finally {
      setScanning(false);
    }
  };

  useEffect(() => {
    void scan();
  }, []);

  const togglePreferReal = async (kind: string) => {
    const nextCfg: PeripheralConfig = {
      ...config,
      preferRealHardware: {
        ...config.preferRealHardware,
        [kind]: !(config.preferRealHardware[kind] ?? true),
      },
    };
    setConfig(nextCfg);
    try {
      await invoke("save_peripheral_config", { config: nextCfg });
      await scan();
    } catch {
      // ignore
    }
  };

  const runTest = async (deviceId: string) => {
    try {
      const res = await invoke<PeripheralTestResult>("test_peripheral_device", {
        deviceId,
      });
      setTestMsg(res.message);
    } catch (e) {
      setTestMsg(String(e));
    }
  };

  const saveWatchDir = async () => {
    try {
      await invoke("save_peripheral_config", { config });
      setTestMsg("アルコール連携監視フォルダを保存しました");
    } catch (e) {
      setTestMsg(String(e));
    }
  };

  return (
    <div className="bg-[#151828] border border-[#2a2e45] p-2.5 space-y-2.5">
      <div className="flex items-center justify-between">
        <div className="font-bold text-[#64c4ed] flex items-center gap-1.5 text-xs">
          <Usb className="w-3.5 h-3.5" />
          <span>実物周辺機器マネージャ（IC・ALC・血圧・体温・6ステータスSW）</span>
        </div>
        <button
          type="button"
          onClick={scan}
          disabled={scanning}
          className="px-2 py-0.5 bg-[#0c6b73] hover:bg-[#108690] text-white text-[10px] font-bold rounded-[2px] flex items-center gap-1"
        >
          <RefreshCw className={`w-3 h-3 ${scanning ? "animate-spin" : ""}`} />
          再スキャン
        </button>
      </div>

      {/* 実機外観トグル */}
      <div className="grid grid-cols-3 gap-1.5 text-[10px]">
        <button
          type="button"
          onClick={onToggleHardwareFrame}
          className={`px-2 py-1 border font-bold ${
            hardwareFrameEnabled
              ? "bg-[#0c6b73] border-[#49c5cf] text-white"
              : "bg-[#0e101c] border-[#25283d] text-zinc-400"
          }`}
        >
          実機筐体・物理3キー {hardwareFrameEnabled ? "ON" : "OFF"}
        </button>
        <button
          type="button"
          onClick={onToggleTealTheme}
          className={`px-2 py-1 border font-bold ${
            dtsTealTheme
              ? "bg-[#0c6b73] border-[#49c5cf] text-white"
              : "bg-[#0e101c] border-[#25283d] text-zinc-400"
          }`}
        >
          G1D3 ティール配色 {dtsTealTheme ? "ON" : "OFF"}
        </button>
        <button
          type="button"
          onClick={onToggleSixStatusWidget}
          className={`px-2 py-1 border font-bold ${
            sixStatusWidgetEnabled
              ? "bg-[#0c6b73] border-[#49c5cf] text-white"
              : "bg-[#0e101c] border-[#25283d] text-zinc-400"
          }`}
        >
          外付け6ステータスSW {sixStatusWidgetEnabled ? "ON" : "OFF"}
        </button>
      </div>

      <div className="space-y-1.5">
        {devices.map((d) => {
          const preferReal = config.preferRealHardware[d.kind] ?? true;
          return (
            <div
              key={d.id}
              className="bg-[#0e101c] border border-[#25283d] px-2 py-1.5 flex items-center justify-between gap-2 text-[10px]"
            >
              <div className="min-w-0">
                <div className="font-bold text-white truncate">
                  {d.vendor} / {d.model}
                </div>
                <div className="text-zinc-400 truncate">
                  {d.transport} ・ {d.connected ? "実機接続" : "仮想待機"} ・ {d.notes}
                </div>
              </div>
              <div className="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  onClick={() => togglePreferReal(d.kind)}
                  className={`px-1.5 py-0.5 rounded-[2px] font-bold ${
                    preferReal
                      ? "bg-[#26939e] text-white"
                      : "bg-[#2d2f45] text-zinc-300"
                  }`}
                >
                  {preferReal ? "実機優先" : "仮想強制"}
                </button>
                <button
                  type="button"
                  onClick={() => runTest(d.id)}
                  className="px-1.5 py-0.5 bg-[#3ca4d4] hover:bg-[#4eb4e4] text-white rounded-[2px] font-bold"
                >
                  テスト
                </button>
              </div>
            </div>
          );
        })}
      </div>

      <div className="flex items-center gap-1.5 text-[10px]">
        <input
          type="text"
          value={config.alcoholWatchDir}
          onChange={(e) =>
            setConfig((c) => ({ ...c, alcoholWatchDir: e.target.value }))
          }
          placeholder="アルコールチェッカー CSV 監視フォルダ（任意）"
          className="flex-1 bg-[#0e101c] border border-[#2a2e45] px-2 py-1 text-white rounded-[2px]"
        />
        <button
          type="button"
          onClick={saveWatchDir}
          className="px-2 py-1 bg-[#494968] hover:bg-[#5b5b82] text-white font-bold rounded-[2px] shrink-0"
        >
          保存
        </button>
      </div>

      {testMsg && (
        <div className="text-[10px] text-emerald-300 flex items-center gap-1 bg-emerald-950/50 border border-emerald-700/50 px-2 py-1">
          <CheckCircle2 className="w-3 h-3 shrink-0" />
          <span>{testMsg}</span>
        </div>
      )}
    </div>
  );
};
