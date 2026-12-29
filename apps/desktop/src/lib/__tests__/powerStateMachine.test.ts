import { describe, expect, it } from "vitest";
import {
  createInitialPowerState,
  isIgnitionPowerConditionMet,
  resolvePostSplashView,
  stepPowerState,
} from "../powerStateMachine";

describe("powerStateMachine", () => {
  it("evaluates ignition power conditions per mode", () => {
    expect(isIgnitionPowerConditionMet("always_on", false, false, false)).toBe(true);
    expect(isIgnitionPowerConditionMet("electric", false, true, true)).toBe(false);
    expect(isIgnitionPowerConditionMet("electric", true, true, false)).toBe(true);
    expect(isIgnitionPowerConditionMet("electric", true, false, false)).toBe(false);
    expect(isIgnitionPowerConditionMet("engine", true, true, false)).toBe(false);
    expect(isIgnitionPowerConditionMet("engine", true, true, true)).toBe(true);
  });

  it("starts off in engine mode and boots with chime when engine turns on", () => {
    const s0 = createInitialPowerState("engine");
    expect(s0.state).toBe("off");

    const r1 = stepPowerState(s0, {
      mode: "engine",
      offBehavior: "blackout",
      shutdownDelaySec: 5,
      hasTelemetryToken: true,
      isTraineeOrTestMode: false,
      manualOverride: false,
      isGameConnected: true,
      electricEnabled: true,
      engineEnabled: true,
      elapsedSec: 1,
    });
    expect(r1.next.state).toBe("booting");
    expect(r1.shouldPlayBootChime).toBe(true);
    expect(r1.shouldShowWindow).toBe(true);
    expect(r1.shouldShowSplash).toBe(true);

    const r2 = stepPowerState(r1.next, {
      mode: "engine",
      offBehavior: "blackout",
      shutdownDelaySec: 5,
      hasTelemetryToken: true,
      isTraineeOrTestMode: false,
      manualOverride: false,
      isGameConnected: true,
      electricEnabled: true,
      engineEnabled: true,
      elapsedSec: 3,
    });
    expect(r2.next.state).toBe("on");
    expect(r2.shouldShowSplash).toBe(false);
  });

  it("cancels shutdown when engine restarts during stall grace period", () => {
    const baseInput = {
      mode: "engine" as const,
      offBehavior: "blackout" as const,
      shutdownDelaySec: 5,
      hasTelemetryToken: true,
      isTraineeOrTestMode: false,
      manualOverride: false,
      isGameConnected: true,
      electricEnabled: true,
      elapsedSec: 1,
    };
    const onState = { state: "on" as const, shutdownRemainingSec: null, bootRemainingMs: 0 };

    const down1 = stepPowerState(onState, { ...baseInput, engineEnabled: false });
    expect(down1.next.state).toBe("shutting_down");
    expect(down1.next.shutdownRemainingSec).toBe(5);

    const down2 = stepPowerState(down1.next, { ...baseInput, engineEnabled: false, elapsedSec: 3 });
    expect(down2.next.state).toBe("shutting_down");
    expect(down2.next.shutdownRemainingSec).toBe(2);

    // Engine restarts -> back to ON cleanly
    const recovered = stepPowerState(down2.next, { ...baseInput, engineEnabled: true });
    expect(recovered.next.state).toBe("on");
    expect(recovered.shouldHideWindow).toBe(false);
  });

  it("shuts down after grace period expires and requests hide_window when configured", () => {
    const input = {
      mode: "engine" as const,
      offBehavior: "hide_window" as const,
      shutdownDelaySec: 5,
      hasTelemetryToken: true,
      isTraineeOrTestMode: false,
      manualOverride: false,
      isGameConnected: true,
      electricEnabled: true,
      engineEnabled: false,
      elapsedSec: 5,
    };
    const shuttingDown = {
      state: "shutting_down" as const,
      shutdownRemainingSec: 5,
      bootRemainingMs: 0,
    };
    const res = stepPowerState(shuttingDown, input);
    expect(res.next.state).toBe("off");
    expect(res.shouldHideWindow).toBe(true);
  });

  it("bypasses auto power-off when unauthenticated, in trainee/test mode, or manually overridden", () => {
    const off = createInitialPowerState("engine");
    const common = {
      mode: "engine" as const,
      offBehavior: "blackout" as const,
      shutdownDelaySec: 5,
      isGameConnected: false,
      electricEnabled: false,
      engineEnabled: false,
      elapsedSec: 1,
    };

    expect(
      stepPowerState(off, {
        ...common,
        hasTelemetryToken: false,
        isTraineeOrTestMode: false,
        manualOverride: false,
      }).next.state
    ).toBe("on");

    expect(
      stepPowerState(off, {
        ...common,
        hasTelemetryToken: true,
        isTraineeOrTestMode: true,
        manualOverride: false,
      }).next.state
    ).toBe("on");

    expect(
      stepPowerState(off, {
        ...common,
        hasTelemetryToken: true,
        isTraineeOrTestMode: false,
        manualOverride: true,
      }).next.state
    ).toBe("on");

    expect(
      stepPowerState(off, {
        ...common,
        hasTelemetryToken: true,
        isTraineeOrTestMode: false,
        isSettingsOpen: true,
        manualOverride: false,
      }).next.state
    ).toBe("on");
  });

  it("resolves post-splash view preserving active duty, rest, and authenticated driver", () => {
    expect(
      resolvePostSplashView({
        isTraineeOnly: true,
        isAcademyTestMode: false,
        workStatus: "Resting",
        workType: "rest",
        isAuthenticatedDriver: true,
      })
    ).toBe("academy_exam");

    expect(
      resolvePostSplashView({
        isTraineeOnly: false,
        isAcademyTestMode: true,
        workStatus: "Working",
        workType: "driving",
        isAuthenticatedDriver: true,
      })
    ).toBe("academy_exam");

    expect(
      resolvePostSplashView({
        isTraineeOnly: false,
        isAcademyTestMode: false,
        workStatus: "Working",
        workType: "driving",
        isAuthenticatedDriver: true,
      })
    ).toBe("driving");

    expect(
      resolvePostSplashView({
        isTraineeOnly: false,
        isAcademyTestMode: false,
        workStatus: "Working",
        workType: "bus_deadhead",
        isAuthenticatedDriver: true,
      })
    ).toBe("driving");

    expect(
      resolvePostSplashView({
        isTraineeOnly: false,
        isAcademyTestMode: false,
        workStatus: "Resting",
        workType: "rest",
        isAuthenticatedDriver: true,
      })
    ).toBe("active_work");

    expect(
      resolvePostSplashView({
        isTraineeOnly: false,
        isAcademyTestMode: false,
        workStatus: "Idle",
        workType: "idle",
        isAuthenticatedDriver: true,
      })
    ).toBe("pre_departure");

    expect(
      resolvePostSplashView({
        isTraineeOnly: false,
        isAcademyTestMode: false,
        workStatus: "Idle",
        workType: "idle",
        isAuthenticatedDriver: false,
      })
    ).toBe("login");

    // Cold boot with WAL-restored Working/Resting session must still show login first when unauthenticated
    expect(
      resolvePostSplashView({
        isTraineeOnly: false,
        isAcademyTestMode: false,
        workStatus: "Working",
        workType: "driving",
        isAuthenticatedDriver: false,
      })
    ).toBe("login");

    expect(
      resolvePostSplashView({
        isTraineeOnly: false,
        isAcademyTestMode: false,
        workStatus: "Resting",
        workType: "rest",
        isAuthenticatedDriver: false,
      })
    ).toBe("login");
  });
});
