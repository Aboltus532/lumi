import { Channel, invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { useEvent } from "./useEvent";

export type ProviderKind = "ollama" | "open_ai_compatible";

export interface CloudVoice {
  /** OpenRouter speech model; empty keeps speech on this computer. */
  model: string;
  voice: string;
  mood: boolean;
}

export interface CloudModel {
  id: string;
  title: string;
  /** US dollars per 1000 characters. */
  price: number;
  voices: [string, string][];
  custom: boolean;
}

export interface VoiceSettings {
  stt_model: string;
  language: string;
  speak_replies: boolean;
  tts_voice: string;
  cloud: CloudVoice;
  /** 0..1 */
  volume: number;
  push_to_talk: string;
}

export interface AvatarSettings {
  enabled: boolean;
  character: string;
  click_through: boolean;
}

export type ReactionMode = "off" | "phrases" | "ai";
export interface ReactionSettings {
  games: ReactionMode;
  every_minutes: number;
  speak: boolean;
  added: string[];
  ignored: string[];
}

export interface VisionSettings {
  enabled: boolean;
  /** Program names of the games Lumi may look at. */
  games: string[];
  every_seconds: number;
  daily_looks: number;
  /** Empty means the chat model. */
  model: string;
}

export interface VisionStatus {
  phase: "off" | "watching" | "looking" | "limit";
  usage: { looks: number; tokens: number; cost: number };
  error: string | null;
}

export interface PersonaSettings {
  enabled: boolean;
  /** Personality text by character id. */
  texts: Record<string, string>;
}

/** Something the character says on her own, with moods and gestures. */
export interface Line {
  text: string;
  tags: string[];
}

export interface GamesStatus {
  current: { exe: string; name: string; session_minutes: number; total_minutes: number } | null;
  /** Programs with a window: file name and title. */
  programs: [string, string][];
  /** Games seen before: file name and title. */
  seen: [string, string][];
}

export interface McpServerConfig {
  command: string;
  args: string[];
  env: Record<string, string>;
  disabled: boolean;
}

export interface Settings {
  provider: ProviderKind;
  base_url: string;
  model: string;
  system_prompt: string;
  temperature: number;
  voice: VoiceSettings;
  avatar: AvatarSettings;
  reactions: ReactionSettings;
  persona: PersonaSettings;
  vision: VisionSettings;
  check_updates: boolean;
  tools_enabled: boolean;
  mcp_servers: Record<string, McpServerConfig>;
}

export interface ComponentStatus {
  id: string;
  title: string;
  license: string;
  size: number;
  installed: boolean;
}

export type DownloadEvent =
  | { type: "progress"; done: number; total: number }
  | { type: "verifying" }
  | { type: "done" }
  | { type: "error"; message: string };

export interface VoiceInfo {
  name: string;
  title: string;
  language: string;
}

export type VoicePhase = "idle" | "listening" | "transcribing";
export interface VoiceStateEvent {
  phase: VoicePhase;
  error: string | null;
}

export interface Message {
  role: "user" | "assistant";
  content: string;
}

export type ToolStatus = "waiting" | "running" | "done" | "failed" | "denied" | "stopped";
export type Decision = "allow" | "always" | "deny";

export type StreamEvent =
  | { type: "delta"; text: string }
  | { type: "mood"; tag: string }
  | { type: "tool_start"; id: number; name: string; source: string; arguments: unknown; needs_confirmation: boolean }
  | { type: "tool_end"; id: number; status: "done" | "failed" | "denied"; result: string }
  | { type: "done" }
  | { type: "error"; message: string };

export interface ToolInfo {
  name: string;
  description: string;
}

export interface PluginPage {
  id: string;
  slot: string;
  label: string;
  url: string;
  height: number;
}

export interface InstalledPlugin {
  version: string;
  enabled: boolean;
  status: "running" | "starting" | "stopped" | "error";
  error: string | null;
  granted: string[];
  has_settings: boolean;
  tools: ToolInfo[];
  pages: PluginPage[];
}

export interface Plugin {
  id: string;
  name: string;
  description: string;
  author: string;
  license: string;
  repository: string;
  icon: string;
  version: string;
  size: number;
  updated_at: string;
  reviewed: boolean;
  capabilities: string[];
  permissions: { id: string; reason: string }[];
  compat: "full" | "partial" | "none";
  missing: string[];
  revoked: string | null;
  installed: InstalledPlugin | null;
}

export interface Catalog {
  plugins: Plugin[];
  issued_at: string;
  offline: boolean;
}

export interface McpStatus {
  name: string;
  status: "running" | "starting" | "disabled" | "error";
  error: string | null;
  tools: ToolInfo[];
}

export interface JournalEntry {
  time: string;
  tool: string;
  source: string;
  arguments: unknown;
  status: string;
}

export interface Game {
  id: number;
  name: string;
  size: number;
  playtime_minutes: number;
  last_played: number;
}

export interface SteamLibrary {
  installed: boolean;
  games: Game[];
  running: number | null;
}

export const getSettings = () => invoke<Settings>("get_settings");
export const saveSettings = (settings: Settings) => invoke<void>("save_settings", { settings });
export const hasApiKey = () => invoke<boolean>("has_api_key");
export const setApiKey = (key: string) => invoke<void>("set_api_key", { key });
export const listModels = () => invoke<string[]>("list_models");
export const stopChat = () => invoke<void>("stop_chat");

/** Starts a reply; `onEvent` receives text pieces, then `done` or `error`. */
export function chat(messages: Message[], onEvent: (e: StreamEvent) => void) {
  const channel = new Channel<StreamEvent>();
  channel.onmessage = onEvent;
  return invoke<void>("chat", { messages, onEvent: channel });
}

export const voiceComponents = () => invoke<ComponentStatus[]>("voice_components");
export const voiceToggle = () => invoke<void>("voice_toggle");
export const voiceListVoices = () => invoke<VoiceInfo[]>("voice_list_voices");
export const voiceTest = (text: string, name: string) => invoke<void>("voice_test", { text, name });
export const cloudVoices = () => invoke<CloudModel[]>("cloud_voices");
export const cloudVoiceTest = (text: string, cloud: CloudVoice) => invoke<void>("cloud_voice_test", { text, cloud });
export const speechKeySource = () => invoke<"own" | "chat" | null>("speech_key_source");
export const setSpeechKey = (key: string) => invoke<void>("set_speech_key", { key });
/** Heard at once; `null` returns the saved volume. */
export const voiceVolume = (volume: number | null) => invoke<void>("voice_volume", { volume });
export const voiceStopSpeaking = () => invoke<void>("voice_stop_speaking");

export function voiceDownload(id: string, onEvent: (e: DownloadEvent) => void) {
  const channel = new Channel<DownloadEvent>();
  channel.onmessage = onEvent;
  return invoke<void>("voice_download", { id, onEvent: channel });
}

export const toolDecide = (id: number, decision: Decision) => invoke<void>("tool_decide", { id, decision });
export const toolJournal = () => invoke<JournalEntry[]>("tool_journal");
export const mcpStatus = () => invoke<McpStatus[]>("mcp_status");

export const pluginsBrowse = (refresh = false) => invoke<Catalog>("plugins_browse", { refresh });
export const pluginUninstall = (id: string) => invoke<void>("plugin_uninstall", { id });
export const pluginSetEnabled = (id: string, enabled: boolean) => invoke<void>("plugin_set_enabled", { id, enabled });
export const pluginSettings = (id: string) => invoke<{ schema: unknown; values: Record<string, unknown> | null }>("plugin_settings", { id });
export const pluginSaveSettings = (id: string, values: Record<string, unknown>) => invoke<void>("plugin_save_settings", { id, values });
export const pluginLogs = (id: string) => invoke<string[]>("plugin_logs", { id });
export const pluginUiCall = (id: string, method: string, params: unknown) => invoke<unknown>("plugin_ui_call", { id, method, params });

export interface InstallProgress {
  done: number;
  total: number;
  phase: string;
}
export function pluginInstall(id: string, granted: string[], onEvent: (e: InstallProgress) => void) {
  const channel = new Channel<InstallProgress>();
  channel.onmessage = onEvent;
  return invoke<void>("plugin_install", { id, granted, onEvent: channel });
}

export const steamLibrary = () => invoke<SteamLibrary>("steam_library");
export const steamRunning = () => invoke<number | null>("steam_running");
export const steamCover = (id: number) => invoke<ArrayBuffer>("steam_cover", { id });
export const steamLaunch = (id: number) => invoke<void>("steam_launch", { id });

export const avatarModel = () => invoke<ArrayBuffer>("avatar_model");
export interface Character {
  id: string;
  title: string;
  license: string;
  size: number;
  installed: boolean;
  custom: boolean;
}
export const avatarList = () => invoke<Character[]>("avatar_list");
export const avatarSet = (avatar: AvatarSettings) => invoke<void>("avatar_set", { avatar });
export const avatarAdd = () => invoke<string | null>("avatar_add");
export const avatarRemove = (id: string) => invoke<void>("avatar_remove", { id });
/** Whether messages to this server leave the computer. */
export const isCloud = (url: string) => !/^https?:\/\/(localhost|127\.|\[::1\])/.test(url.trim());
/** `picture` is a JPEG in base64; `seen` tells whether the model looked at it. */
export const personaCreate = (picture: string, hint: string) => invoke<{ text: string; seen: boolean }>("persona_create", { picture, hint });
export const personaKeep = (character: string, text: string, replace: boolean) => invoke<void>("persona_keep", { character, text, replace });
export const gamesStatus = () => invoke<GamesStatus>("games_status");
export const companionPoke = (part: string) => invoke<void>("companion_poke", { part });
export const visionStatus = () => invoke<VisionStatus>("vision_status");
export const visionLook = () => invoke<void>("vision_look");
/** Follows whether Lumi may look at the game, is looking, and what it took today. */
export function useVision() {
  const [status, setStatus] = useState<VisionStatus | null>(null);
  useEvent<VisionStatus>("vision", setStatus);
  useEffect(() => void visionStatus().then(setStatus).catch(() => {}), []);
  return status;
}
export const companionPreview = () => invoke<void>("companion_preview");
export interface UpdateInfo {
  version: string;
  notes: string;
}
export const updateCheck = () => invoke<UpdateInfo | null>("update_check");
/** On success the installer closes Lumi, so the promise never resolves. */
export function updateInstall(onProgress: (p: { done: number; total: number | null }) => void) {
  const channel = new Channel<{ done: number; total: number | null }>();
  channel.onmessage = onProgress;
  return invoke<void>("update_install", { onProgress: channel });
}
export const openLink = (url: string) => invoke<void>("open_link", { url });

export const EVENT_COMPANION = "companion";
export const EVENT_MOOD = "mood";
export const EVENT_SPEECH_LEVEL = "speech-level";
export const EVENT_SPEECH_ERROR = "speech-error";
export const EVENT_CHAT_BUSY = "chat-busy";
export const EVENT_VOICE_STATE = "voice-state";
export const EVENT_VOICE_TRANSCRIPT = "voice-transcript";

export const formatMB = (bytes: number) => `${(bytes / 1024 / 1024).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0)} МБ`;

export const errorText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
