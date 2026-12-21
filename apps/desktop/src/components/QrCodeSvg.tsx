import React, { useMemo } from "react";
import QRCode from "qrcode";

interface QrCodeSvgProps {
  value: string;
  size?: number;
  className?: string;
}

/**
 * Fully offline local SVG QR code renderer (no external API calls).
 */
export const QrCodeSvg: React.FC<QrCodeSvgProps> = ({
  value,
  size = 112,
  className = "",
}) => {
  const pathData = useMemo(() => {
    if (!value) return null;
    try {
      const qr = QRCode.create(value, { errorCorrectionLevel: "M" });
      const count = qr.modules.size;
      const data = qr.modules.data;
      const parts: string[] = [];
      for (let r = 0; r < count; r++) {
        for (let c = 0; c < count; c++) {
          if (data[r * count + c]) {
            parts.push(`M${c},${r}h1v1h-1z`);
          }
        }
      }
      return { count, d: parts.join("") };
    } catch {
      return null;
    }
  }, [value]);

  if (!pathData) return null;
  const quietZone = 2;
  const viewSize = pathData.count + quietZone * 2;

  return (
    <svg
      width={size}
      height={size}
      viewBox={`-${quietZone} -${quietZone} ${viewSize} ${viewSize}`}
      shapeRendering="crispEdges"
      className={`bg-white rounded p-1 shrink-0 ${className}`}
      role="img"
      aria-label={`QRコード: ${value}`}
    >
      <rect
        x={-quietZone}
        y={-quietZone}
        width={viewSize}
        height={viewSize}
        fill="#ffffff"
      />
      <path d={pathData.d} fill="#09090b" />
    </svg>
  );
};
