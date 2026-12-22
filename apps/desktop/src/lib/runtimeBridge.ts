import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import type {
  DesktopFeatureFlags,
  DispatchEventItem,
  DispatchOrderItem,
  DtsViewId,
  TachographMessageItem,
  TelemetryData,
  WorkState,
} from "../types/tachograph";

export interface CompanionUiStatePayload {
  currentView: DtsViewId;
  drivingPattern: "A" | "B" | "C" | "D";
  driverDisplayName: string;
  isOnline: boolean;
  powerState: "off" | "booting" | "on" | "shutting_down";
  shutdownCountdownSec: number | null;
  alarmMinutesRemaining: number | null;
  featureFlags: DesktopFeatureFlags;
  dispatchOrders: DispatchOrderItem[];
  officeMessages: TachographMessageItem[];
  version?: number;
}

export interface CompanionBootstrapResponse {
  telemetry: TelemetryData;
  workState: WorkState;
  uiState: CompanionUiStatePayload;
  connectedClients: number;
  dispatchEvents?: DispatchEventItem[];
}

export function isTauriRuntime(): boolean {
  if (typeof window === "undefined") {
    return false;
  }
  return "__TAURI_INTERNALS__" in window;
}

export async function postCompanionAction(
  action: string,
  payload: Record<string, unknown> = {}
): Promise<boolean> {
  const res = await fetch("/api/companion/action", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    credentials: "same-origin",
    body: JSON.stringify({ action, payload }),
  });
  return res.ok;
}

export async function verifyCompanionPin(pin: string): Promise<boolean> {
  const res = await fetch("/api/companion/pin", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    credentials: "same-origin",
    body: JSON.stringify({ pin }),
  });
  return res.ok;
}

export async function bridgeInvoke<T = unknown>(
  cmd: string,
  args?: Record<string, unknown>
): Promise<T> {
  if (isTauriRuntime()) {
    return tauriInvoke<T>(cmd, args);
  }
  const map: Record<string, string> = {
    set_detailed_work_type: "set_detailed_work_type",
    set_road_type: "set_road_type",
    set_loaded_state: "set_loaded_state",
    set_smart_auto_mode: "set_smart_auto_mode",
    trigger_sos: "trigger_sos",
    send_scs_input_command: "send_scs_input_command",
    capture_dashcam_screenshot: "capture_dashcam",
  };
  const action = map[cmd];
  if (action) {
    await postCompanionAction(action, args ?? {});
  }
  return undefined as T;
}

export function subscribeCompanionEvents(handlers: {
  onState: (data: CompanionBootstrapResponse) => void;
  onPinRequired: () => void;
  onConnectionChange?: (connected: boolean) => void;
}): () => void {
  let disposed = false;
  let source: EventSource | null = null;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;

  const connect = async () => {
    if (disposed) return;
    try {
      const res = await fetch("/api/companion/bootstrap", {
        credentials: "same-origin",
        cache: "no-store",
      });
      if (res.status === 401) {
        handlers.onPinRequired();
        handlers.onConnectionChange?.(false);
        return;
      }
      if (!res.ok) {
        throw new Error(`HTTP ${res.status}`);
      }
      const data = (await res.json()) as CompanionBootstrapResponse;
      if (disposed) return;
      handlers.onState(data);
      handlers.onConnectionChange?.(true);

      source?.close();
      source = new EventSource("/api/companion/events", { withCredentials: true });
      source.addEventListener("state", (ev) => {
        if (disposed) return;
        try {
          const parsed = JSON.parse((ev as MessageEvent).data) as CompanionBootstrapResponse;
          handlers.onState(parsed);
          handlers.onConnectionChange?.(true);
        } catch {
          // Ignore malformed SSE frame
        }
      });
      source.onerror = () => {
        if (disposed) return;
        handlers.onConnectionChange?.(false);
        source?.close();
        source = null;
        if (!retryTimer) {
          retryTimer = setTimeout(() => {
            retryTimer = null;
            connect();
          }, 2000);
        }
      };
    } catch {
      if (disposed) return;
      handlers.onConnectionChange?.(false);
      if (!retryTimer) {
        retryTimer = setTimeout(() => {
          retryTimer = null;
          connect();
        }, 2500);
      }
    }
  };

  connect();

  return () => {
    disposed = true;
    source?.close();
    if (retryTimer) clearTimeout(retryTimer);
  };
}
