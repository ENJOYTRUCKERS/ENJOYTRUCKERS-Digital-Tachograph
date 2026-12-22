import { afterEach, describe, expect, it, vi } from "vitest";
import { getVoiceEngineConfig, playDtsPhrase } from "../voiceEngine";

describe("voiceEngine", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("defaults cabDspEnabled to false to match the auditioned Google TTS telephony voice", () => {
    expect(getVoiceEngineConfig().cabDspEnabled).toBe(false);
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
