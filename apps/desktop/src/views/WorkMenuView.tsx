import React, { useState } from "react";
import {
  Activity,
  Anchor,
  Bus,
  CloudUpload,
  Database,
  Eye,
  FileText,
  Gauge,
  Mail,
  Map as MapIcon,
  Power,
  RefreshCw,
  RotateCcw,
  Scale,
  Settings,
  ShieldAlert,
  Siren,
  Sparkles,
  Stethoscope,
  TrainFront,
  Undo2,
  UserCheck,
  Users,
  Volume2,
} from "lucide-react";
import {
  DtsBreakIcon,
  DtsBusBoardIcon,
  DtsBusDeadheadIcon,
  DtsBusTourIcon,
  DtsInspectIcon,
  DtsLoadIcon,
  DtsRefuelIcon,
  DtsRestIcon,
  DtsReturnIcon,
  DtsUnloadIcon,
  DtsWaitIcon,
  DtsWashIcon,
} from "../components/shell/DtsIcons";
import type { DtsViewId, VehicleMode, WorkType } from "../types/tachograph";

interface WorkMenuTile {
  key: string;
  label: string;
  icon: React.ReactNode;
  action: () => void;
  danger?: boolean;
}

interface WorkMenuViewProps {
  canSyncCities: boolean;
  vehicleMode?: VehicleMode;
  tealTheme?: boolean;
  customLabels?: Record<string, string>;
  onSelectWorkType: (wt: WorkType, displayLabel: string) => void;
  onNavigate: (view: DtsViewId) => void;
  onOpenDrivingPattern: (pattern: "A" | "B" | "C" | "D") => void;
  onToggleOverlay: () => void;
  onToggleVoice: () => void;
  onSyncDlc: () => void;
  onSyncCities: () => void;
  onFlushQueue: () => void;
  onScsInputCommand: (cmd: string) => void;
  onTriggerSos: () => void;
  onSoftResetUnit?: () => void;
}

export const WorkMenuView: React.FC<WorkMenuViewProps> = ({
  canSyncCities,
  vehicleMode = "truck",
  tealTheme = true,
  customLabels = {},
  onSelectWorkType,
  onNavigate,
  onOpenDrivingPattern,
  onToggleOverlay,
  onToggleVoice,
  onSyncDlc,
  onSyncCities,
  onFlushQueue,
  onScsInputCommand,
  onTriggerSos,
  onSoftResetUnit,
}) => {
  const lbl = (key: string, fallback: string) =>
    customLabels[key]?.trim() || fallback;
  // Real DTS-G1D lands on Page 2 (index 1, dots: ○ ● ○ ○)
  const [page, setPage] = useState<number>(1);

  const page1Tiles: WorkMenuTile[] = [
    {
      key: "drive_a",
      label: "走行画面",
      icon: <Gauge className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onOpenDrivingPattern("A"),
    },
    {
      key: "drive_c",
      label: "運転状況",
      icon: <Activity className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onOpenDrivingPattern("C"),
    },
    {
      key: "dispatch",
      label: "指示書",
      icon: <FileText className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("dispatch"),
    },
    {
      key: "contact",
      label: "事務所連絡",
      icon: <Mail className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("contact"),
    },
    {
      key: "ferry",
      label: vehicleMode === "bus" ? "回送" : "フェリー",
      icon:
        vehicleMode === "bus" ? (
          <Bus className="w-8 h-8 mb-1.5" strokeWidth={1.8} />
        ) : (
          <Anchor className="w-8 h-8 mb-1.5" strokeWidth={1.8} />
        ),
      action: () =>
        vehicleMode === "bus"
          ? onSelectWorkType("bus_deadhead", "回送中")
          : onSelectWorkType("ferry", "フェリー"),
    },
    {
      key: "train",
      label: vehicleMode === "bus" ? "ガイド打合せ" : "鉄道移動",
      icon:
        vehicleMode === "bus" ? (
          <Users className="w-8 h-8 mb-1.5" strokeWidth={1.8} />
        ) : (
          <TrainFront className="w-8 h-8 mb-1.5" strokeWidth={1.8} />
        ),
      action: () =>
        vehicleMode === "bus"
          ? onSelectWorkType("bus_guide_meeting", "ガイド打合せ")
          : onSelectWorkType("train", "鉄道移動"),
    },
    {
      key: "settings",
      label: "設定確認",
      icon: <Settings className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("settings"),
    },
    {
      key: "overlay",
      label: "透過切替",
      icon: <Eye className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onToggleOverlay(),
    },
    {
      key: "sos",
      label: "緊急SOS",
      icon: <ShieldAlert className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onTriggerSos(),
      danger: true,
    },
  ];

  // Authentic real DTS-G1D3 primary 3x3 work menu (White silhouette SVGs + Truck / Coach DLC Bus)
  const page2Tiles: WorkMenuTile[] =
    vehicleMode === "bus"
      ? [
          {
            key: "bus_boarding",
            label: lbl("bus_boarding", "乗降"),
            icon: <DtsBusBoardIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("bus_boarding", "乗降中"),
          },
          {
            key: "bus_passenger_wait",
            label: lbl("bus_passenger_wait", "乗客待機"),
            icon: <DtsWaitIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("bus_passenger_wait", "乗客待機"),
          },
          {
            key: "bus_sightseeing_wait",
            label: lbl("bus_sightseeing_wait", "観光待機"),
            icon: <DtsBusTourIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("bus_sightseeing_wait", "観光待機"),
          },
          {
            key: "rest",
            label: lbl("rest", "休憩"),
            icon: <DtsRestIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("rest", "休憩中"),
          },
          {
            key: "inspect",
            label: lbl("inspect", "点検"),
            icon: <DtsInspectIcon className="w-9 h-9 mb-1" />,
            action: () => onNavigate("diagnostics"),
          },
          {
            key: "refuel",
            label: lbl("refuel", "給油"),
            icon: <DtsRefuelIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("refuel", "給油中"),
          },
          {
            key: "wash",
            label: lbl("wash", "洗車"),
            icon: <DtsWashIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("wash", "洗車中"),
          },
          {
            key: "break",
            label: lbl("break", "休息"),
            icon: <DtsBreakIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("break", "休息中"),
          },
          {
            key: "return",
            label: lbl("return", "帰庫"),
            icon: <DtsReturnIcon className="w-9 h-9 mb-1" />,
            action: () => onNavigate("return_garage"),
          },
        ]
      : [
          {
            key: "loading",
            label: lbl("loading", "荷積"),
            icon: <DtsLoadIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("loading", "荷積中"),
          },
          {
            key: "wait",
            label: lbl("wait", "待機"),
            icon: <DtsWaitIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("wait", "待機中"),
          },
          {
            key: "unloading",
            label: lbl("unloading", "荷卸"),
            icon: <DtsUnloadIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("unloading", "荷卸中"),
          },
          {
            key: "rest",
            label: lbl("rest", "休憩"),
            icon: <DtsRestIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("rest", "休憩中"),
          },
          {
            key: "inspect",
            label: lbl("inspect", "点検"),
            icon: <DtsInspectIcon className="w-9 h-9 mb-1" />,
            action: () => onNavigate("diagnostics"),
          },
          {
            key: "refuel",
            label: lbl("refuel", "給油"),
            icon: <DtsRefuelIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("refuel", "給油中"),
          },
          {
            key: "wash",
            label: lbl("wash", "洗車"),
            icon: <DtsWashIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("wash", "洗車中"),
          },
          {
            key: "break",
            label: lbl("break", "休息"),
            icon: <DtsBreakIcon className="w-9 h-9 mb-1" />,
            action: () => onSelectWorkType("break", "休息中"),
          },
          {
            key: "return",
            label: lbl("return", "帰庫"),
            icon: <DtsReturnIcon className="w-9 h-9 mb-1" />,
            action: () => onNavigate("return_garage"),
          },
        ];

  const page3Tiles: WorkMenuTile[] = [
    {
      key: "dlc",
      label: "DLC同期",
      icon: <RefreshCw className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onSyncDlc(),
    },
    canSyncCities
      ? {
          key: "cities",
          label: "都市辞書",
          icon: <Database className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
          action: () => onSyncCities(),
        }
      : {
          key: "flush",
          label: "未送信再送",
          icon: <CloudUpload className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
          action: () => onFlushQueue(),
        },
    {
      key: "voice",
      label: "音声切替",
      icon: <Volume2 className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onToggleVoice(),
    },
    {
      key: "hazard",
      label: "ハザード",
      icon: <Siren className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onScsInputCommand("hazard_warning"),
    },
    {
      key: "beacon",
      label: "回転灯",
      icon: <Power className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onScsInputCommand("beacon"),
    },
    {
      key: "diag",
      label: "システム診断",
      icon: <Stethoscope className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("diagnostics"),
    },
    {
      key: "pre",
      label: "始業画面",
      icon: <Undo2 className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("pre_departure"),
    },
    {
      key: "driver",
      label: "乗務員切替",
      icon: <UserCheck className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("login"),
    },
    {
      key: "map",
      label: "地図ナビ",
      icon: <MapIcon className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("nav"),
    },
  ];

  const page4Tiles: (WorkMenuTile | null)[] = [
    {
      key: "drive_b",
      label: "シンプル走行",
      icon: <Gauge className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onOpenDrivingPattern("B"),
    },
    {
      key: "drive_d",
      label: "法令順守",
      icon: <Scale className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onOpenDrivingPattern("D"),
    },
    {
      key: "bus_deadhead_quick",
      label: vehicleMode === "bus" ? "回送" : "430詳細",
      icon:
        vehicleMode === "bus" ? (
          <DtsBusDeadheadIcon className="w-8 h-8 mb-1.5" />
        ) : (
          <Scale className="w-8 h-8 mb-1.5" strokeWidth={1.8} />
        ),
      action: () =>
        vehicleMode === "bus"
          ? onSelectWorkType("bus_deadhead", "回送中")
          : onOpenDrivingPattern("C"),
    },
    {
      key: "ai_review",
      label: "AI講評",
      icon: <Sparkles className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("return_garage"),
    },
    {
      key: "academy_exam",
      label: "技能試験",
      icon: <UserCheck className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onNavigate("academy_exam"),
    },
    {
      key: "soft_reset",
      label: "本体リセット",
      icon: <RotateCcw className="w-8 h-8 mb-1.5" strokeWidth={1.8} />,
      action: () => onSoftResetUnit?.(),
    },
    null,
    null,
    null,
  ];

  const pages: (WorkMenuTile | null)[][] = [
    page1Tiles,
    page2Tiles,
    page3Tiles,
    page4Tiles,
  ];
  const currentTiles = pages[page] || page2Tiles;

  return (
    <div className="flex-1 bg-black flex flex-col items-center justify-center relative px-3 py-2 min-h-0">
      <div className="flex items-center justify-center gap-3 w-full">
        <button
          type="button"
          aria-label="前のページ"
          onClick={() => setPage((p) => (p + 3) % 4)}
          className="text-zinc-200 hover:text-white active:scale-95 p-1 transition-all shrink-0"
        >
          <svg width="22" height="32" viewBox="0 0 22 32" fill="currentColor">
            <polygon points="18,2 2,16 18,30" />
          </svg>
        </button>

        <div className="grid grid-cols-3 gap-2.5 w-full max-w-[540px]">
          {currentTiles.map((btn, idx) =>
            btn ? (
              <button
                key={btn.key}
                type="button"
                onClick={btn.action}
                className={`flex flex-col items-center justify-center h-[88px] rounded-[3px] shadow transition-colors text-white ${
                  btn.danger
                    ? "bg-gradient-to-b from-[#b93848] to-[#8e2230] hover:from-[#cc4253] hover:to-[#a12a3a]"
                    : tealTheme
                    ? "bg-gradient-to-b from-[#138a94] to-[#0b6870] hover:from-[#179da8] hover:to-[#0d7882] active:from-[#0b6870] active:to-[#084e54] border-t border-white/15"
                    : "bg-gradient-to-b from-[#2f9cc8] to-[#217fa6] hover:from-[#38aad6] hover:to-[#288db7] active:from-[#1f759a] active:to-[#185d7c] border-t border-white/15"
                }`}
              >
                {btn.icon}
                <span className="text-[15px] font-bold tracking-wider">
                  {btn.label}
                </span>
              </button>
            ) : (
              <div
                key={`empty-${idx}`}
                className="h-[88px] rounded-[3px] bg-[#141518] border border-[#222327]"
                aria-hidden="true"
              />
            )
          )}
        </div>

        <button
          type="button"
          aria-label="次のページ"
          onClick={() => setPage((p) => (p + 1) % 4)}
          className="text-zinc-200 hover:text-white active:scale-95 p-1 transition-all shrink-0"
        >
          <svg width="22" height="32" viewBox="0 0 22 32" fill="currentColor">
            <polygon points="4,2 20,16 4,30" />
          </svg>
        </button>
      </div>

      {/* 4 Pagination Dots */}
      <div className="mt-3 flex items-center justify-center gap-2.5">
        {[0, 1, 2, 3].map((idx) => (
          <button
            key={idx}
            type="button"
            aria-label={`ページ ${idx + 1}`}
            onClick={() => setPage(idx)}
            className={`w-2.5 h-2.5 rounded-full transition-colors ${
              page === idx
                ? tealTheme
                  ? "bg-[#1398a3] ring-1 ring-white"
                  : "bg-[#3fa7da] ring-1 ring-white"
                : "border border-zinc-400 bg-transparent hover:border-white"
            }`}
          />
        ))}
      </div>
    </div>
  );
};
