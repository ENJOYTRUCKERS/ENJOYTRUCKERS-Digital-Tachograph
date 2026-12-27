import {
  normalizeFallbackSpeechJa,
  TEXT_TO_PHRASE_ID,
  VERIFIED_REAL_DTS_PHRASES,
  type DtsPhraseId,
} from "./dtsVoiceCatalog";

export interface VoiceEngineConfig {
  portalUrl: string;
  telemetryToken: string;
  cabDspEnabled: boolean;
}

export interface SpeakOptions {
  interrupt?: boolean;
  delayMs?: number;
}

export type ChimeKind =
  | "beep"
  | "confirm"
  | "warning"
  | "critical"
  | "departure"
  | "return"
  | "ic_card"
  | "message"
  | "alarm";

const MAX_BUFFER_CACHE_ENTRIES = 100;

let audioCtx: AudioContext | null = null;
let engineConfig: VoiceEngineConfig = {
  portalUrl: "https://portal.truckers.jp",
  telemetryToken: "",
  cabDspEnabled: false,
};

const bufferCache = new Map<string, AudioBuffer>();
let currentSource: AudioBufferSourceNode | null = null;
let currentHtmlAudio: HTMLAudioElement | null = null;
let pendingBootPrompt = false;
let speechQueue: Promise<void> = Promise.resolve();
let activeRunToken = 0;
let resumeInFlight: Promise<void> | null = null;

function ensureAudioContextResumed(ctx: AudioContext): void {
  if (ctx.state === "suspended" && !resumeInFlight) {
    resumeInFlight = ctx
      .resume()
      .catch(() => {})
      .finally(() => {
        resumeInFlight = null;
      });
  }
}

export function getVoiceEngineConfig(): Readonly<VoiceEngineConfig> {
  return engineConfig;
}

export async function unlockVoiceAudio(): Promise<boolean> {
  const ctx = getAudioContext();
  if (!ctx) return false;
  if (ctx.state === "suspended") {
    try {
      await ctx.resume();
    } catch {
      return false;
    }
  }
  const unlocked = ctx.state === "running";
  if (unlocked && pendingBootPrompt) {
    pendingBootPrompt = false;
    void playDtsPhrase("boot_prompt", true, { interrupt: true });
  }
  return unlocked;
}

function getAudioContext(): AudioContext | null {
  if (typeof window === "undefined") return null;
  if (!audioCtx) {
    const Ctx =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (Ctx) {
      audioCtx = new Ctx();
    }
  }
  if (audioCtx) {
    ensureAudioContextResumed(audioCtx);
  }
  return audioCtx;
}

export function configureVoiceEngine(opts: Partial<VoiceEngineConfig>): void {
  engineConfig = {
    portalUrl: opts.portalUrl ?? engineConfig.portalUrl,
    telemetryToken: opts.telemetryToken ?? engineConfig.telemetryToken,
    cabDspEnabled: opts.cabDspEnabled ?? engineConfig.cabDspEnabled,
  };
}

function setCachedBuffer(key: string, buf: AudioBuffer): void {
  if (bufferCache.has(key)) {
    bufferCache.delete(key);
  }
  bufferCache.set(key, buf);
  while (bufferCache.size > MAX_BUFFER_CACHE_ENTRIES) {
    const oldest = bufferCache.keys().next().value;
    if (oldest !== undefined) {
      bufferCache.delete(oldest);
    } else {
      break;
    }
  }
}

function buildVoiceDestination(ctx: AudioContext): AudioNode {
  if (!engineConfig.cabDspEnabled) {
    return ctx.destination;
  }
  // Google Cloud TTS (telephony-class-application) 上の控えめな車載スピーカー仕上げ
  const hpf = ctx.createBiquadFilter();
  hpf.type = "highpass";
  hpf.frequency.value = 260;
  hpf.Q.value = 0.7;

  const peak = ctx.createBiquadFilter();
  peak.type = "peaking";
  peak.frequency.value = 2200;
  peak.Q.value = 1.0;
  peak.gain.value = 1.5;

  const comp = ctx.createDynamicsCompressor();
  comp.threshold.value = -20;
  comp.knee.value = 12;
  comp.ratio.value = 2.2;
  comp.attack.value = 0.003;
  comp.release.value = 0.14;

  hpf.connect(peak);
  peak.connect(comp);
  comp.connect(ctx.destination);
  return hpf;
}

function stopActiveSpeech(): void {
  activeRunToken += 1;
  if (currentSource) {
    try {
      currentSource.stop();
    } catch {
      // Ignore already stopped
    }
    currentSource = null;
  }
  if (currentHtmlAudio) {
    try {
      currentHtmlAudio.pause();
      currentHtmlAudio.currentTime = 0;
    } catch {
      // Ignore
    }
    currentHtmlAudio = null;
  }
  if (typeof window !== "undefined" && "speechSynthesis" in window) {
    try {
      window.speechSynthesis.cancel();
    } catch {
      // Ignore
    }
  }
}

async function playBuffer(ctx: AudioContext, buf: AudioBuffer, runToken: number): Promise<boolean> {
  if (runToken !== activeRunToken) {
    return true;
  }
  if (ctx.state === "suspended") {
    try {
      await ctx.resume();
    } catch {
      return false;
    }
  }
  if (ctx.state !== "running") {
    return false;
  }
  return new Promise((resolve) => {
    if (runToken !== activeRunToken) {
      resolve(true);
      return;
    }
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(buildVoiceDestination(ctx));
    currentSource = src;
    src.onended = () => {
      if (currentSource === src) currentSource = null;
      resolve(true);
    };
    try {
      src.start();
    } catch {
      if (currentSource === src) currentSource = null;
      resolve(false);
    }
  });
}

function playHtmlAudio(src: string, runToken: number): Promise<boolean> {
  return new Promise((resolve) => {
    if (runToken !== activeRunToken || typeof Audio === "undefined") {
      resolve(false);
      return;
    }
    try {
      const audio = new Audio(src);
      audio.preload = "auto";
      currentHtmlAudio = audio;
      const done = (ok: boolean) => {
        if (currentHtmlAudio === audio) currentHtmlAudio = null;
        audio.onended = null;
        audio.onerror = null;
        resolve(ok);
      };
      audio.onended = () => done(true);
      audio.onerror = () => done(false);
      const p = audio.play();
      if (p && typeof p.catch === "function") {
        p.catch(() => done(false));
      }
    } catch {
      resolve(false);
    }
  });
}

function fallbackSpeak(text: string, runToken: number): Promise<void> {
  return new Promise((resolve) => {
    if (
      runToken !== activeRunToken ||
      typeof window === "undefined" ||
      !("speechSynthesis" in window)
    ) {
      resolve();
      return;
    }
    try {
      const normalized = normalizeFallbackSpeechJa(text);
      const utter = new SpeechSynthesisUtterance(normalized);
      utter.lang = "ja-JP";
      utter.rate = 1.08;
      utter.pitch = 1.0;
      utter.volume = 0.9;
      utter.onend = () => resolve();
      utter.onerror = () => resolve();
      window.speechSynthesis.speak(utter);
    } catch {
      resolve();
    }
  });
}

async function loadBundledBuffer(phraseId: DtsPhraseId): Promise<AudioBuffer | null> {
  const ctx = getAudioContext();
  if (!ctx) return null;
  const cacheKey = `bundle:${phraseId}`;
  const hit = bufferCache.get(cacheKey);
  if (hit) return hit;

  const entry = VERIFIED_REAL_DTS_PHRASES[phraseId];
  const resp = await fetch(entry.audioPath);
  if (!resp.ok) return null;
  const ab = await resp.arrayBuffer();
  const decoded = await ctx.decodeAudioData(ab.slice(0));
  setCachedBuffer(cacheKey, decoded);
  return decoded;
}

async function loadPortalTtsBuffer(text: string): Promise<AudioBuffer | null> {
  const ctx = getAudioContext();
  if (!ctx || !engineConfig.portalUrl || !engineConfig.telemetryToken) return null;
  const cacheKey = `tts:${text}`;
  const hit = bufferCache.get(cacheKey);
  if (hit) return hit;

  const resp = await fetch(`${engineConfig.portalUrl}/api/desktop/tts`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${engineConfig.telemetryToken}`,
    },
    body: JSON.stringify({ text }),
  });
  if (!resp.ok) return null;
  const ab = await resp.arrayBuffer();
  const decoded = await ctx.decodeAudioData(ab.slice(0));
  setCachedBuffer(cacheKey, decoded);
  return decoded;
}

function enqueueTask(task: (runToken: number) => Promise<void>, opts?: SpeakOptions): Promise<void> {
  const interrupt = opts?.interrupt ?? true;
  const delayMs = opts?.delayMs ?? 0;

  if (interrupt) {
    stopActiveSpeech();
    const token = activeRunToken;
    const job = (async () => {
      if (delayMs > 0) {
        await new Promise((r) => setTimeout(r, delayMs));
      }
      if (token !== activeRunToken) return;
      await task(token);
    })();
    speechQueue = job.catch(() => {});
    return speechQueue;
  }

  const token = activeRunToken;
  speechQueue = speechQueue
    .catch(() => {})
    .then(async () => {
      if (delayMs > 0) {
        await new Promise((r) => setTimeout(r, delayMs));
      }
      if (token !== activeRunToken) return;
      await task(token);
    });
  return speechQueue;
}

/**
 * YouTube 実機動画で確認済みの固定フレーズを同梱 MP3 で即座に再生する
 */
export function playDtsPhrase(
  phraseId: DtsPhraseId,
  enabled = true,
  opts?: SpeakOptions
): Promise<void> {
  if (!enabled) return Promise.resolve();
  const entry = VERIFIED_REAL_DTS_PHRASES[phraseId];
  if (!entry) return Promise.resolve();

  return enqueueTask(async (runToken) => {
    const ctx = getAudioContext();
    try {
      if (ctx) {
        const buf = await loadBundledBuffer(phraseId);
        if (buf) {
          const played = await playBuffer(ctx, buf, runToken);
          if (played) {
            if (phraseId === "boot_prompt") pendingBootPrompt = false;
            return;
          }
        }
      }
    } catch {
      // Retry via HTMLAudioElement below (never fall back to OS speechSynthesis for bundled phrases)
    }
    const playedHtml = await playHtmlAudio(entry.audioPath, runToken);
    if (playedHtml) {
      if (phraseId === "boot_prompt") pendingBootPrompt = false;
    } else if (phraseId === "boot_prompt") {
      pendingBootPrompt = true;
    }
  }, opts);
}

/**
 * 動的テキストを読み上げる（固定フレーズ完全一致時は同梱 MP3 を自動利用）
 */
export function speakJapanese(
  text: string,
  enabled = true,
  opts?: SpeakOptions
): Promise<void> {
  const trimmed = text.trim();
  if (!enabled || !trimmed) return Promise.resolve();

  const exactPhraseId = TEXT_TO_PHRASE_ID.get(trimmed);
  if (exactPhraseId) {
    return playDtsPhrase(exactPhraseId, enabled, opts);
  }

  return enqueueTask(async (runToken) => {
    const ctx = getAudioContext();
    try {
      if (ctx) {
        const buf = await loadPortalTtsBuffer(trimmed);
        if (buf) {
          await playBuffer(ctx, buf, runToken);
          return;
        }
      }
    } catch {
      // Offline / API error fallback below
    }
    await fallbackSpeak(trimmed, runToken);
  }, opts);
}

/**
 * DTS-G1D 実機動画から実測した効果音を Web Audio API で再現する
 */
export function playDtsChime(kind: ChimeKind, enabled = true): void {
  if (!enabled) return;
  const ctx = getAudioContext();
  if (!ctx) return;
  if (ctx.state === "suspended") {
    ensureAudioContextResumed(ctx);
  }

  const now = ctx.currentTime;
  const playTone = (
    freq: number,
    startOffset: number,
    duration: number,
    gainVal = 0.12,
    decayTo = 0.001
  ) => {
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(freq, now + startOffset);
    gain.gain.setValueAtTime(0.0001, now + startOffset);
    gain.gain.linearRampToValueAtTime(gainVal, now + startOffset + 0.006);
    gain.gain.exponentialRampToValueAtTime(decayTo, now + startOffset + duration);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now + startOffset);
    osc.stop(now + startOffset + duration + 0.02);
  };

  switch (kind) {
    case "beep":
      // 実機動画 01/02 実測タッチ音: ~760Hz / 95ms
      playTone(760, 0, 0.095, 0.14);
      break;
    case "confirm":
    case "departure":
    case "return":
      // 実機は操作音として控えめな単音ビープ
      playTone(760, 0, 0.095, 0.13);
      break;
    case "ic_card":
      // 実機動画 01 実測 IC 免許証読取チャイム: G5 (784Hz) -> D5+D6 (587.3/1174.7Hz)
      playTone(784, 0, 0.155, 0.15, 0.05);
      playTone(1174.7, 0.16, 0.48, 0.14);
      playTone(587.3, 0.16, 0.48, 0.11);
      break;
    case "message":
      // 実機動画 13 実測着信ベル和音: Bb4 (466.2Hz) + D5 (587.3Hz) + 倍音 (1864.7/2349.3Hz)
      playTone(466.2, 0, 1.25, 0.13);
      playTone(587.3, 0, 1.2, 0.11);
      playTone(1864.7, 0, 0.9, 0.04);
      playTone(2349.3, 0, 0.85, 0.035);
      break;
    case "alarm":
      // 実機動画 05 実測アラーム音: B5 (987.8Hz+倍音) -> G5 (784Hz+倍音) を2回鳴動
      for (const offset of [0, 1.4]) {
        playTone(987.8, offset, 0.35, 0.11);
        playTone(1975.5, offset, 0.35, 0.13);
        playTone(2963.3, offset, 0.3, 0.045);
        playTone(784.0, offset + 0.35, 0.7, 0.12);
        playTone(1568.0, offset + 0.35, 0.65, 0.13);
        playTone(2352.0, offset + 0.35, 0.5, 0.04);
      }
      break;
    case "warning":
      playTone(1318, 0, 0.12, 0.14);
      playTone(987, 0.14, 0.18, 0.14);
      break;
    case "critical":
      playTone(2093, 0, 0.1, 0.18);
      playTone(1568, 0.11, 0.1, 0.18);
      playTone(2093, 0.22, 0.1, 0.18);
      playTone(1568, 0.33, 0.16, 0.18);
      break;
  }
}
