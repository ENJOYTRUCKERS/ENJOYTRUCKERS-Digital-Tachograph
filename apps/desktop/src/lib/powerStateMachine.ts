export type IgnitionPowerMode = "always_on" | "electric" | "engine";
export type IgnitionOffBehavior = "blackout" | "hide_window";
export type PowerState = "off" | "booting" | "on" | "shutting_down";

export interface PowerMachineState {
  state: PowerState;
  shutdownRemainingSec: number | null;
  bootRemainingMs: number;
}

export interface PowerTransitionInput {
  mode: IgnitionPowerMode;
  offBehavior: IgnitionOffBehavior;
  shutdownDelaySec: number;
  hasTelemetryToken: boolean;
  isTraineeOrTestMode: boolean;
  isSettingsOpen?: boolean;
  manualOverride: boolean;
  isGameConnected: boolean;
  electricEnabled: boolean;
  engineEnabled: boolean;
  elapsedSec: number;
}

export interface PowerTransitionResult {
  next: PowerMachineState;
  shouldPlayBootChime: boolean;
  shouldShowWindow: boolean;
  shouldHideWindow: boolean;
  shouldShowSplash: boolean;
}

export function createInitialPowerState(mode: IgnitionPowerMode): PowerMachineState {
  return {
    state: mode === "always_on" ? "on" : "off",
    shutdownRemainingSec: null,
    bootRemainingMs: 0,
  };
}

export function isIgnitionPowerConditionMet(
  mode: IgnitionPowerMode,
  isGameConnected: boolean,
  electricEnabled: boolean,
  engineEnabled: boolean
): boolean {
  if (mode === "always_on") {
    return true;
  }
  if (!isGameConnected) {
    return false;
  }
  if (mode === "electric") {
    return Boolean(electricEnabled || engineEnabled);
  }
  return Boolean(engineEnabled);
}

export interface PostSplashViewInput {
  isTraineeOnly: boolean;
  isAcademyTestMode: boolean;
  workStatus: "Idle" | "Working" | "Resting";
  workType: string;
  isAuthenticatedDriver: boolean;
}

export type PostSplashTargetView =
  | "academy_exam"
  | "driving"
  | "active_work"
  | "pre_departure"
  | "login";

/**
 * Resolves where to navigate after splash completes (including ignition-linked re-boot).
 * Keeps active duty/rest sessions and authenticated drivers from being sent back to login.
 */
export function resolvePostSplashView(
  input: PostSplashViewInput
): PostSplashTargetView {
  if (input.isTraineeOnly || input.isAcademyTestMode) {
    return "academy_exam";
  }
  if (!input.isAuthenticatedDriver) {
    return "login";
  }
  if (input.workStatus !== "Idle") {
    return input.workType === "driving" || input.workType === "bus_deadhead"
      ? "driving"
      : "active_work";
  }
  return "pre_departure";
}

/**
 * Pure power state machine for ignition-linked tachograph boot/shutdown.
 * Never mutates or clears active duty/work sessions on engine stop.
 */
export function stepPowerState(
  prev: PowerMachineState,
  input: PowerTransitionInput
): PowerTransitionResult {
  const bypassActive =
    input.mode === "always_on" ||
    !input.hasTelemetryToken ||
    input.isTraineeOrTestMode ||
    Boolean(input.isSettingsOpen) ||
    input.manualOverride;

  if (bypassActive) {
    return {
      next: { state: "on", shutdownRemainingSec: null, bootRemainingMs: 0 },
      shouldPlayBootChime: false,
      shouldShowWindow: prev.state === "off",
      shouldHideWindow: false,
      shouldShowSplash: false,
    };
  }

  const elapsed = Math.max(0, Number.isFinite(input.elapsedSec) ? input.elapsedSec : 0);
  const delaySec = Math.max(0, Math.min(30, Math.round(input.shutdownDelaySec)));
  const powerOn = isIgnitionPowerConditionMet(
    input.mode,
    input.isGameConnected,
    input.electricEnabled,
    input.engineEnabled
  );

  if (prev.state === "off") {
    if (powerOn) {
      return {
        next: {
          state: "booting",
          shutdownRemainingSec: null,
          bootRemainingMs: 3000,
        },
        shouldPlayBootChime: true,
        shouldShowWindow: true,
        shouldHideWindow: false,
        shouldShowSplash: true,
      };
    }
    return {
      next: prev,
      shouldPlayBootChime: false,
      shouldShowWindow: false,
      shouldHideWindow: false,
      shouldShowSplash: false,
    };
  }

  if (prev.state === "booting") {
    if (!powerOn) {
      return {
        next: {
          state: "off",
          shutdownRemainingSec: null,
          bootRemainingMs: 0,
        },
        shouldPlayBootChime: false,
        shouldShowWindow: false,
        shouldHideWindow: input.offBehavior === "hide_window",
        shouldShowSplash: false,
      };
    }
    const remMs = Math.max(0, prev.bootRemainingMs - elapsed * 1000);
    if (remMs <= 0) {
      return {
        next: { state: "on", shutdownRemainingSec: null, bootRemainingMs: 0 },
        shouldPlayBootChime: false,
        shouldShowWindow: false,
        shouldHideWindow: false,
        shouldShowSplash: false,
      };
    }
    return {
      next: { state: "booting", shutdownRemainingSec: null, bootRemainingMs: remMs },
      shouldPlayBootChime: false,
      shouldShowWindow: false,
      shouldHideWindow: false,
      shouldShowSplash: true,
    };
  }

  if (prev.state === "on") {
    if (powerOn) {
      return {
        next: prev,
        shouldPlayBootChime: false,
        shouldShowWindow: false,
        shouldHideWindow: false,
        shouldShowSplash: false,
      };
    }
    if (delaySec === 0) {
      return {
        next: { state: "off", shutdownRemainingSec: null, bootRemainingMs: 0 },
        shouldPlayBootChime: false,
        shouldShowWindow: false,
        shouldHideWindow: input.offBehavior === "hide_window",
        shouldShowSplash: false,
      };
    }
    return {
      next: {
        state: "shutting_down",
        shutdownRemainingSec: delaySec,
        bootRemainingMs: 0,
      },
      shouldPlayBootChime: false,
      shouldShowWindow: false,
      shouldHideWindow: false,
      shouldShowSplash: false,
    };
  }

  // prev.state === "shutting_down"
  if (powerOn) {
    // Engine restarted during stall grace period -> cancel shutdown seamlessly
    return {
      next: { state: "on", shutdownRemainingSec: null, bootRemainingMs: 0 },
      shouldPlayBootChime: false,
      shouldShowWindow: false,
      shouldHideWindow: false,
      shouldShowSplash: false,
    };
  }

  const currentRem = prev.shutdownRemainingSec ?? delaySec;
  const nextRem = Math.max(0, currentRem - elapsed);
  if (nextRem <= 0) {
    return {
      next: { state: "off", shutdownRemainingSec: null, bootRemainingMs: 0 },
      shouldPlayBootChime: false,
      shouldShowWindow: false,
      shouldHideWindow: input.offBehavior === "hide_window",
      shouldShowSplash: false,
    };
  }
  return {
    next: {
      state: "shutting_down",
      shutdownRemainingSec: nextRem,
      bootRemainingMs: 0,
    },
    shouldPlayBootChime: false,
    shouldShowWindow: false,
    shouldHideWindow: false,
    shouldShowSplash: false,
  };
}
