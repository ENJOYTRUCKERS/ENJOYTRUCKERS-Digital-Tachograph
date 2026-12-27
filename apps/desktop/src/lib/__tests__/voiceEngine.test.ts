import { afterEach, describe, expect, it, vi } from "vitest";
import { getVoiceEngineConfig, playDtsChime, playDtsPhrase } from "../voiceEngine";

describe("voiceEngine", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("defaults cabDspEnabled to false to match the auditioned Google TTS telephony voice", () => {
    expect(getVoiceEngineConfig().cabDspEnabled).toBe(false);
  });

  it("retries resume() when AudioContext remains suspended on subsequent chime playback", async () => {
    const resumeMock = vi.fn(() => Promise.resolve());
    const oscMock = {
      type: "sine",
      frequency: { setValueAtTime: vi.fn() },
      connect: vi.fn(),
      start: vi.fn(),
      stop: vi.fn(),
    };
    const gainMock = {
      gain: {
        setValueAtTime: vi.fn(),
        linearRampToValueAtTime: vi.fn(),
        exponentialRampToValueAtTime: vi.fn(),
      },
      connect: vi.fn(),
    };
    class SuspendedAudioContext {
      state = "suspended";
      currentTime = 0;
      destination = {};
      resume = resumeMock;
      createOscillator() {
        return oscMock;
      }
      createGain() {
        return gainMock;
      }
    }
    vi.stubGlobal("window", {
      AudioContext: SuspendedAudioContext,
    });

    playDtsChime("beep", true);
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    playDtsChime("beep", true);
    expect(resumeMock).toHaveBeenCalledTimes(2);
  });

  it("never falls back to OS speechSynthesis when playing bundled DTS phrases", async () => {
    const speakMock = vi.fn();
    const cancelMock = vi.fn();
    vi.stubGlobal("window", {
      speechSynthesis: {
        speak: speakMock,
        cancel: cancelMock,
      },
    });
    vi.stubGlobal(
      "Audio",
      class MockAudio {
        preload = "auto";
        onended: (() => void) | null = null;
        onerror: (() => void) | null = null;
        play() {
          queueMicrotask(() => this.onerror?.());
          return Promise.resolve();
        }
        pause() {}
        currentTime = 0;
      }
    );

    await playDtsPhrase("depart", true, { interrupt: true });
    expect(speakMock).not.toHaveBeenCalled();
  });
});
