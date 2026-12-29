import React, { useEffect, useState } from "react";
import { NumericKeypad } from "../components/shell/NumericKeypad";

interface LoginViewProps {
  loginId: string;
  loginName: string;
  linkedDriverName?: string;
  expectedEmployeeId: string;
  appVersion: string;
  icLicenseEnabled: boolean;
  onDigit: (d: string) => void;
  onBackspace: () => void;
  onClear: () => void;
  onConfirmLogin: () => void;
  onIcCardFastAuth: () => void;
  onOpenBrowserAuth: () => void;
  onOpenSettings?: () => void;
}

export const LoginView: React.FC<LoginViewProps> = ({
  loginId,
  loginName,
  linkedDriverName = "",
  expectedEmployeeId,
  appVersion,
  icLicenseEnabled,
  onDigit,
  onBackspace,
  onClear,
  onConfirmLogin,
  onIcCardFastAuth,
  onOpenBrowserAuth,
  onOpenSettings,
}) => {
  const [icScanning, setIcScanning] = useState(false);

  const isIdMatched = Boolean(
    loginId && expectedEmployeeId && loginId === expectedEmployeeId
  );
  const displayName = isIdMatched
    ? linkedDriverName || (loginName !== "乗務員不明" ? loginName : "認証ドライバー")
    : loginName;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      ) {
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) {
        return;
      }
      if (e.key >= "0" && e.key <= "9") {
        e.preventDefault();
        onDigit(e.key);
      } else if (e.key === "Backspace") {
        e.preventDefault();
        onBackspace();
      } else if (e.key === "Delete" || e.key === "Escape") {
        e.preventDefault();
        onClear();
      } else if (e.key === "Enter") {
        e.preventDefault();
        onConfirmLogin();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onDigit, onBackspace, onClear, onConfirmLogin]);

  const handleIcTap = () => {
    if (!expectedEmployeeId) {
      onOpenBrowserAuth();
      return;
    }
    setIcScanning(true);
    setTimeout(() => {
      setIcScanning(false);
      onIcCardFastAuth();
    }, 450);
  };

  return (
    <div className="flex-1 bg-black flex flex-col justify-between relative min-h-0">
      <div className="absolute top-1.5 right-3 text-[11px] text-zinc-400 font-sans pointer-events-none tabular-nums">
        Ver.{appVersion}
      </div>

      <div className="flex-1 flex flex-col justify-center px-8 space-y-5">
        <div className="flex items-center">
          <span className="w-32 text-[17px] font-bold text-white shrink-0">
            乗務員番号
          </span>
          <div className="flex-1 bg-white h-10 px-3 flex items-center justify-between border border-zinc-400/60">
            <span className="text-black text-2xl font-bold tracking-widest tabular-nums">
              {loginId}
            </span>
            {!expectedEmployeeId && (
              <span className="text-[11px] font-bold text-zinc-500">
                未連携
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center">
          <span className="w-32 text-[17px] font-bold text-white shrink-0">
            乗務員名
          </span>
          <div className="flex-1 flex items-center justify-between gap-2 min-w-0">
            <span
              className={`text-xl font-bold truncate ${
                isIdMatched ? "text-[#64c4ed]" : "text-white"
              }`}
            >
              {displayName}
            </span>

            <div className="flex items-center gap-1.5 shrink-0">
              {expectedEmployeeId && icLicenseEnabled && (
                <button
                  type="button"
                  onClick={handleIcTap}
                  className={`px-2.5 py-1 text-xs font-bold text-white rounded-[2px] border-t border-white/15 transition-colors ${
                    icScanning
                      ? "bg-[#1398a3]"
                      : "bg-[#3d3f44] hover:bg-[#4c4e54]"
                  }`}
                >
                  {icScanning ? "読取中..." : "IC免許証タッチ"}
                </button>
              )}
              <button
                type="button"
                onClick={onOpenBrowserAuth}
                className={`px-2.5 py-1 text-xs font-bold rounded-[2px] border-t border-white/15 transition-colors ${
                  expectedEmployeeId
                    ? "bg-[#222326] hover:bg-[#32343a] text-zinc-300"
                    : "bg-[#0e7a82] hover:bg-[#1398a3] text-white"
                }`}
              >
                {expectedEmployeeId ? "再連携" : "ブラウザ連携"}
              </button>
              {onOpenSettings && (
                <button
                  type="button"
                  onClick={onOpenSettings}
                  className="px-2 py-1 text-xs font-bold text-zinc-300 hover:text-white bg-[#1a1b1f] hover:bg-[#2a2c32] rounded-[2px] border-t border-white/10 transition-colors"
                >
                  設定
                </button>
              )}
            </div>
          </div>
        </div>
      </div>

      <NumericKeypad
        variant="login"
        onDigit={onDigit}
        onBackspace={onBackspace}
        onClear={onClear}
        onConfirm={onConfirmLogin}
      />
    </div>
  );
};
