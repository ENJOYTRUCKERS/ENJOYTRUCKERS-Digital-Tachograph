export type DtsPhraseId =
  | "boot_prompt"
  | "depart"
  | "return_confirm"
  | "otsukare"
  | "road_local"
  | "road_highway"
  | "load_loaded"
  | "load_empty"
  | "resume_highway_loaded"
  | "resume_highway_empty"
  | "resume_local_loaded"
  | "resume_local_empty"
  | "work_loading"
  | "work_unloading"
  | "work_wait"
  | "work_rest"
  | "work_refuel"
  | "work_wash"
  | "prompt_input"
  | "prompt_select"
  | "setting_saved"
  | "setting_saved_input"
  | "msg_received"
  | "nav_start"
  | "card_cover"
  | "rule430_warning"
  | "rule430_violation"
  | "alcohol_pre_prompt"
  | "alcohol_post_prompt"
  | "geofence_caution"
  | "bus_boarding"
  | "bus_deadhead";

export interface DtsPhraseEntry {
  text: string;
  audioPath: string;
  sourceVideos: string;
}

/**
 * YouTube 実機 DTS-G1D 動画 (01〜20) で一字一句確認済みの同梱固定フレーズ（全 25 本）
 */
export const VERIFIED_REAL_DTS_PHRASES: Record<DtsPhraseId, DtsPhraseEntry> = {
  boot_prompt: {
    text: "安全運転でいきましょう。乗務員コードを入力するか、免許証をかざしてください。",
    audioPath: "/audio/dts/boot_prompt.mp3",
    sourceVideos: "01",
  },
  depart: {
    text: "出庫をします。",
    audioPath: "/audio/dts/depart.mp3",
    sourceVideos: "01,15,17",
  },
  return_confirm: {
    text: "帰庫をします。確認してください。",
    audioPath: "/audio/dts/return_confirm.mp3",
    sourceVideos: "10,17",
  },
  otsukare: {
    text: "お疲れ様でした。",
    audioPath: "/audio/dts/otsukare.mp3",
    sourceVideos: "10,17",
  },
  road_local: {
    text: "一般道です。",
    audioPath: "/audio/dts/road_local.mp3",
    sourceVideos: "02",
  },
  road_highway: {
    text: "高速道です。",
    audioPath: "/audio/dts/road_highway.mp3",
    sourceVideos: "02",
  },
  load_loaded: {
    text: "実車です。",
    audioPath: "/audio/dts/load_loaded.mp3",
    sourceVideos: "03",
  },
  load_empty: {
    text: "空車です。",
    audioPath: "/audio/dts/load_empty.mp3",
    sourceVideos: "03,08",
  },
  resume_highway_loaded: {
    text: "高速道です。実車です。",
    audioPath: "/audio/dts/resume_highway_loaded.mp3",
    sourceVideos: "06",
  },
  resume_highway_empty: {
    text: "高速道です。空車です。",
    audioPath: "/audio/dts/resume_highway_empty.mp3",
    sourceVideos: "04,09",
  },
  resume_local_loaded: {
    text: "一般道です。実車です。",
    audioPath: "/audio/dts/resume_local_loaded.mp3",
    sourceVideos: "02+03",
  },
  resume_local_empty: {
    text: "一般道です。空車です。",
    audioPath: "/audio/dts/resume_local_empty.mp3",
    sourceVideos: "02+03",
  },
  work_loading: {
    text: "荷積みを開始します。",
    audioPath: "/audio/dts/work_loading.mp3",
    sourceVideos: "06",
  },
  work_unloading: {
    text: "荷卸しを開始します。",
    audioPath: "/audio/dts/work_unloading.mp3",
    sourceVideos: "08",
  },
  work_wait: {
    text: "待機を開始します。",
    audioPath: "/audio/dts/work_wait.mp3",
    sourceVideos: "04",
  },
  work_rest: {
    text: "休憩を開始します。",
    audioPath: "/audio/dts/work_rest.mp3",
    sourceVideos: "04",
  },
  work_refuel: {
    text: "給油を開始します。",
    audioPath: "/audio/dts/work_refuel.mp3",
    sourceVideos: "07",
  },
  work_wash: {
    text: "洗車を開始します。",
    audioPath: "/audio/dts/work_wash.mp3",
    sourceVideos: "09",
  },
  prompt_input: {
    text: "入力してください。",
    audioPath: "/audio/dts/prompt_input.mp3",
    sourceVideos: "05,07,14,18",
  },
  prompt_select: {
    text: "選択してください。",
    audioPath: "/audio/dts/prompt_select.mp3",
    sourceVideos: "18,20",
  },
  setting_saved: {
    text: "設定しました。",
    audioPath: "/audio/dts/setting_saved.mp3",
    sourceVideos: "05,07,18",
  },
  setting_saved_input: {
    text: "設定しました。入力してください。",
    audioPath: "/audio/dts/setting_saved_input.mp3",
    sourceVideos: "18",
  },
  msg_received: {
    text: "メッセージを受信しました。",
    audioPath: "/audio/dts/msg_received.mp3",
    sourceVideos: "13",
  },
  nav_start: {
    text: "ルート案内を開始します。実際の交通規制に従って走行してください。",
    audioPath: "/audio/dts/nav_start.mp3",
    sourceVideos: "01,12,13,14,15",
  },
  card_cover: {
    text: "カードを挿入したら、蓋を閉めてください。",
    audioPath: "/audio/dts/card_cover.mp3",
    sourceVideos: "11",
  },
  rule430_warning: {
    text: "連続運転時間が3時間30分を超えました。まもなく休憩を取得してください。",
    audioPath: "/audio/dts/rule430_warning.mp3",
    sourceVideos: "DTS-G1D3",
  },
  rule430_violation: {
    text: "連続運転時間が4時間を超えました。速やかに安全な場所へ停車し休憩してください。",
    audioPath: "/audio/dts/rule430_violation.mp3",
    sourceVideos: "DTS-G1D3",
  },
  alcohol_pre_prompt: {
    text: "出庫前アルコールチェックを実施してください。",
    audioPath: "/audio/dts/alcohol_pre_prompt.mp3",
    sourceVideos: "17",
  },
  alcohol_post_prompt: {
    text: "帰庫後アルコールチェックを実施してください。",
    audioPath: "/audio/dts/alcohol_post_prompt.mp3",
    sourceVideos: "17",
  },
  geofence_caution: {
    text: "注意エリアに進入しました。速度を落とし安全確認をお願いします。",
    audioPath: "/audio/dts/geofence_caution.mp3",
    sourceVideos: "ITP-V3",
  },
  bus_boarding: {
    text: "乗降を開始します。",
    audioPath: "/audio/dts/bus_boarding.mp3",
    sourceVideos: "ITP-V3-Bus",
  },
  bus_deadhead: {
    text: "回送運行を開始します。",
    audioPath: "/audio/dts/bus_deadhead.mp3",
    sourceVideos: "ITP-V3-Bus",
  },
};

export const TEXT_TO_PHRASE_ID: Map<string, DtsPhraseId> = new Map(
  (Object.entries(VERIFIED_REAL_DTS_PHRASES) as [DtsPhraseId, DtsPhraseEntry][]).map(
    ([id, entry]) => [entry.text, id]
  )
);

const FALLBACK_READING_DICT: ReadonlyArray<readonly [string, string]> = [
  ["車間距離", "しゃかんきょり"],
  ["急減速", "きゅうげんそく"],
  ["高速道", "こうそくどう"],
  ["一般道", "いっぱんどう"],
  ["荷積み", "にづみ"],
  ["荷積", "にづみ"],
  ["荷卸し", "におろし"],
  ["荷卸", "におろし"],
  ["積込", "つみこみ"],
  ["４３０", "よんさんまる"],
  ["430", "よんさんまる"],
  ["出庫", "しゅっこ"],
  ["帰庫", "きこ"],
  ["実車", "じっしゃ"],
  ["空車", "くうしゃ"],
];

const FALLBACK_DICT_REGEX = new RegExp(
  FALLBACK_READING_DICT.map(([w]) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|"),
  "g"
);
const FALLBACK_DICT_MAP = new Map<string, string>(FALLBACK_READING_DICT);

export function normalizeFallbackSpeechJa(text: string): string {
  const cleaned = text.trim();
  if (!cleaned) return "";
  return cleaned.replace(FALLBACK_DICT_REGEX, (m) => FALLBACK_DICT_MAP.get(m) ?? m);
}
