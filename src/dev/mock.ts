// Made-up data so the interface can be opened in a browser with `npm run dev`. Never in a build.
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { Catalog, ComponentStatus, Plugin, Settings, StreamEvent } from "../lib/api";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

let settings: Settings = {
  provider: "ollama",
  base_url: "http://localhost:11434",
  model: "qwen3:8b",
  system_prompt: "Ты — Lumi, дружелюбный голосовой ассистент.",
  temperature: 0.7,
  voice: { stt_model: "stt-base", language: "ru", speak_replies: true, tts_voice: "neural:tts-denis", cloud: { model: "elevenlabs/eleven-v4-turbo", voice: "sarah", mood: true }, volume: 0.6, push_to_talk: "F9" },
  avatar: { enabled: false, character: "avatar-cardigan", click_through: false },
  vision: { enabled: true, games: ["lighthouse.exe"], every_seconds: 30, daily_looks: 500, model: "" },
  reactions: { games: "phrases", every_minutes: 45, speak: true, added: [], ignored: ["player.exe"] },
  persona: { enabled: true, texts: {} },
  check_updates: true,
  tools_enabled: true,
  mcp_servers: { files: { command: "npx", args: ["-y", "demo-server"], env: {}, disabled: false } },
};

const part = (id: string, title: string, size: number, installed: boolean): ComponentStatus => ({ id, title, license: "MIT", size: size * 1048576, installed });
const parts = [
  part("whisper-cli", "whisper.cpp (движок распознавания)", 5, true),
  part("stt-base", "Модель base", 141, true),
  part("stt-small", "Модель small", 465, false),
  part("tts-engine", "sherpa-onnx (движок нейронных голосов)", 24, true),
  part("tts-denis", "Денис (нейронный голос)", 64, true),
  part("tts-dmitri", "Дмитрий (нейронный голос)", 64, false),
];

const plugin = (id: string, name: string, description: string, over: Partial<Plugin> = {}): Plugin => ({
  id,
  name,
  description,
  author: "Demo Author",
  license: "MIT",
  repository: "https://example.com",
  icon: "",
  version: "1.2.0",
  size: 420000,
  updated_at: "",
  reviewed: true,
  capabilities: ["tools"],
  permissions: [
    { id: "speak", reason: "Озвучивает результат" },
    { id: "push_to_ui", reason: "Обновляет поле" },
  ],
  compat: "full",
  missing: [],
  revoked: null,
  installed: null,
  ...over,
});
const catalog: Catalog = {
  issued_at: "",
  offline: false,
  plugins: [
    plugin("demo-dice", "Кости", "Бросает кубики по просьбе в чате: «брось 2d6».", {
      installed: {
        version: "1.1.0",
        enabled: true,
        status: "running",
        error: null,
        granted: ["speak"],
        has_settings: true,
        tools: [{ name: "roll", description: "Бросить кубики" }],
        pages: [{ id: "main", slot: "page.custom", label: "Кости", url: "about:blank", height: 300 }],
      },
    }),
    plugin("demo-sea", "Морской бой", "Классическая игра на поле десять на десять. Ходить можно мышью или голосом, а Lumi комментирует каждый выстрел и иногда поддаётся.", { compat: "partial", missing: ["события приложения"] }),
    plugin("demo-notes", "Заметки", "Хранит короткие заметки и находит их по смыслу.", { reviewed: false }),
    plugin("demo-dom", "Тема окна", "Меняет вид окна Astra.", { compat: "none", missing: ["встраивание в окно Astra"] }),
  ],
};
const games = ["Полярная станция", "Северный экспресс", "Маяк", "Каменный сад", "Ночной дозор", "Долгая зима", "Картограф", "Белый шум"].map((name, i) => ({
  id: i + 1,
  name,
  size: 1e9,
  playtime_minutes: [5400, 32, 0, 780, 61, 12000, 240, 0][i],
  last_played: 100 - i,
}));

async function reply(text: string, send: (e: StreamEvent) => void) {
  await emit("chat-busy", true);
  await wait(700);
  if (/погод/i.test(text)) {
    send({ type: "tool_start", id: 1, name: "get_weather", source: "Lumi", arguments: { city: "Киев" }, needs_confirmation: false });
    await wait(700);
    send({ type: "tool_end", id: 1, status: "done", result: '{"temperature_2m": 3.4}' });
  }
  if (/запусти/i.test(text)) {
    send({ type: "tool_start", id: 2, name: "steam_launch", source: "Lumi", arguments: { game: "Маяк" }, needs_confirmation: true });
    await new Promise<void>((r) => (decided = r));
    send({ type: "tool_end", id: 2, status: "done", result: "Launching Маяк" });
  }
  for (const word of "Сейчас **+3 °C**, облачно и сыро. На завтра:\n\n- днём до +3 °C\n- вечером дождь, `80 %`\n\nЗонт пригодится.".split(/(?<= )/)) {
    send({ type: "delta", text: word });
    await emit("speech-level", Math.random());
    await wait(35);
  }
  await emit("speech-level", 0);
  await emit("chat-busy", false);
  send({ type: "done" });
}
let decided = () => {};

export function install() {
  mockWindows("main");
  mockIPC(
    async (cmd, payload) => {
      const args = payload as Record<string, never> & { [k: string]: never };
      switch (cmd) {
        case "get_settings":
          return settings;
        case "save_settings":
          return void (settings = args.settings);
        case "has_api_key":
          return false;
        case "list_models":
          return ["qwen3:8b", "llama3.1:8b"];
        case "chat": {
          const channel = args.onEvent as unknown as { onmessage: (e: StreamEvent) => void };
          const messages = args.messages as unknown as { content: string }[];
          return void reply(messages[messages.length - 1].content, (e) => channel.onmessage(e));
        }
        case "tool_decide":
          return decided();
        case "tool_journal":
          return [{ time: "2026-12-24 03:10:00", tool: "get_weather", source: "Lumi", arguments: { city: "Киев" }, status: "done" }];
        case "mcp_status":
          return [{ name: "files", status: "error", error: "Не удалось запустить «npx»", tools: [] }];
        case "voice_components":
          return parts;
        case "cloud_voices":
          return [
            { id: "elevenlabs/eleven-v4-turbo", title: "ElevenLabs v4 Turbo", price: 0.04, voices: [["sarah", "Sarah, женский"], ["adam", "Adam, мужской"]], custom: true },
            { id: "fish-audio/s3-pro:free", title: "Fish Audio S3 Pro, бесплатный", price: 0, voices: [], custom: true },
          ];
        case "speech_key_source":
          return null;
        case "voice_list_voices":
          return [
            { name: "neural:tts-denis", title: "Денис (нейронный голос)", language: "419" },
            { name: "Irina", title: "Microsoft Irina Desktop", language: "419" },
          ];
        case "plugins_browse":
          return structuredClone(catalog);
        case "plugin_settings":
          return {
            schema: { properties: { sides: { type: "integer", title: "Граней у кубика", default: 6 }, theme: { type: "string", enum: ["wood", "ice"], title: "Стиль" }, sound: { type: "boolean", title: "Звук", description: "Стук по столу" } } },
            values: {},
          };
        case "plugin_logs":
          return ["started"];
        case "steam_library":
          return { installed: true, games, running: 3 };
        case "steam_running":
          return 3;
        case "steam_cover":
          return new ArrayBuffer(0);
        case "avatar_list":
          return [...["cardigan", "violet", "jacket", "vita", "vivi", "victoria", "shino", "shibu", "fumiriya", "seed-san"].map((id, i) => ({ id: `avatar-${id}`, title: id, license: "pixiv, CC0", size: 15e6, installed: i === 0, custom: false })), { id: "file:my.vrm", title: "my", license: "", size: 9e6, installed: true, custom: true }];
        case "update_check":
          return { version: "0.6.0", notes: "- Новые персонажи\n- Быстрее отвечает" };
        case "plugin:app|version":
          return "0.5.2";
        case "persona_create":
          await wait(400);
          console.log("portrait", (args.picture as string).length);
          return { text: "Ты мягкая и внимательная. Говоришь негромко, любишь слова «давай по порядку» и вечера с какао.", seen: true };
        case "games_status":
          return { current: { exe: "lighthouse.exe", name: "Маяк", session_minutes: 72, total_minutes: 1300 }, programs: [["notes.exe", "Заметки"], ["paint.exe", "Рисунок"]], seen: [["garden.exe", "Каменный сад"]] };
        case "vision_status":
          return { phase: "watching", usage: { looks: 42, tokens: 79800, cost: 0.0091 }, error: null };
        case "companion_poke":
        case "companion_preview":
          return void emit("companion", { text: "Маяк! Поехали! Только не забудьте про воду.", tags: ["happy", "cheer"] });
        case "avatar_set":
          return void (settings = { ...settings, avatar: args.avatar });
        case "avatar_model":
          return (await fetch(`/src/dev/vrm/${new URLSearchParams(location.search).get("vrm") ?? "cardigan"}.vrm`)).arrayBuffer();
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}
