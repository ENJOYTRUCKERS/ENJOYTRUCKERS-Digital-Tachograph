import React from "react";
import { Check, Delete } from "lucide-react";

interface AlphanumericPadProps {
  value: string;
  placeholder?: string;
  maxLength?: number;
  onChange: (next: string) => void;
  onConfirm: () => void;
}

// DTS-G1D / G1D3 動画19〜20準拠: 0-9 / A-Z / - / / ＋ 右下「←」「✓」
const KEYS = [
  "1", "2", "3", "4", "5", "6", "7", "8", "9", "0",
  "A", "B", "C", "D", "E", "F", "G", "H", "I", "J",
  "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T",
  "U", "V", "W", "X", "Y", "Z", "-", "/",
];

export const AlphanumericPad: React.FC<AlphanumericPadProps> = ({
  value,
  placeholder = "英数字コード入力",
  maxLength = 24,
  onChange,
  onConfirm,
}) => {
  const appendKey = (k: string) => {
    if (value.length < maxLength) {
      onChange(value + k);
    }
  };

  return (
    <div className="bg-[#1b1e2e] border-t border-[#32344a] p-2 space-y-1.5 select-none shrink-0">
      <div className="flex items-center gap-2">
        <div className="flex-1 bg-white text-black h-8 px-2.5 flex items-center font-mono font-bold text-sm tracking-wide">
          {value || (
            <span className="text-zinc-400 text-xs font-sans font-normal">
              {placeholder}
            </span>
          )}
        </div>
        <span className="text-[11px] text-zinc-400 tabular-nums shrink-0">
          {value.length}/{maxLength}
        </span>
      </div>
      <div className="grid grid-cols-10 gap-1">
        {KEYS.map((k) => (
          <button
            key={k}
            type="button"
            onClick={() => appendKey(k)}
            className="h-7 rounded-[2px] bg-[#363a52] hover:bg-[#464b68] active:bg-[#2a2d40] text-white font-mono font-bold text-xs"
          >
            {k}
          </button>
        ))}
        <button
          type="button"
          aria-label="1文字削除"
          onClick={() => onChange(value.slice(0, -1))}
          className="h-7 rounded-[2px] bg-[#525074] hover:bg-[#62608a] text-white flex items-center justify-center"
        >
          <Delete className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          aria-label="入力完了"
          onClick={onConfirm}
          className="h-7 rounded-[2px] bg-gradient-to-b from-[#55b9ea] to-[#3999cb] hover:from-[#65c4f2] hover:to-[#45a5d6] text-white flex items-center justify-center font-bold"
        >
          <Check className="w-4 h-4" />
        </button>
      </div>
    </div>
  );
};
