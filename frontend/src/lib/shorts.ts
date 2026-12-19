// Shorts Studio client: every operation goes through the same tool layer as the MCP server and HTTP API.
import { invoke, convertFileSrc } from "@tauri-apps/api/core";

/** A look key from `shorts.styles()`: papercraft | pixelcore | stickman | isometric, or an installed CALakon style (garis, krayon:storybook, ...). */
export type Style = string;
export interface StyleInfo {
  key: string; id: string; look: string | null;
  name: { id: string; en: string }; description: { id: string; en: string };
  version: string; mode: "engine" | "agent"; langs: string[]; formats: string[]; preview: string | null; dir: string; source: "builtin" | "calakon";
}

export interface Beat { id: string; start: number; end: number; caption: string; vo: string; visual: string }
export interface VoiceConfig { provider: string; voice: string; model: string; en_model: string; speed: number; stability: number; similarity: number }
export interface Bed { file: string; from: number; to: number; gain: number; fade: number }
export interface Job { kind: string; state: string; started_at: number; finished_at: number; message: string; pid: number }
export interface Episode {
  id: string; title: string; project_id: string | null; style: Style; lang: string; topic: string; duration: number;
  beats: Beat[]; voice: VoiceConfig; beds: Bed[]; end_card: { enabled: boolean; at: number; append: number };
  burn_captions: boolean; approvals: { script: boolean; stills: boolean; final: boolean }; job: Job;
  sources?: { document_id: string; title: string }[];
  created_at: number; updated_at: number;
}
export interface EpisodeView {
  episode: Episode; stage: string; dir: string;
  voice: { lines: number; ready: number; done: boolean };
  paths: { film?: string; output?: string; contact_sheet?: string; qa_report?: string; agent_brief?: string; scene?: string; scene_contact_sheet?: string };
}
export interface EpisodeSummary { id: string; title: string; style: Style; project_id: string | null; stage: string; job_state: string; updated_at: number; output: string | null }
export interface BrandKit {
  name: string; tagline: string; badge: string; platforms: string; cta: string; domain: string; domain_spoken: string;
  secondary_url: string; studio: string; logo_path: string; color_primary: string; color_ink: string; color_card: string;
  caption_font: string; en_terms: string[]; sound_dir: string; voice: VoiceConfig;
}
export interface PlatformPost { title: string; description: string; caption: string; hashtags: string[]; tags: string[] }
export interface PublishPack { cover_text: string; cover_at: number; youtube: PlatformPost; tiktok: PlatformPost; instagram: PlatformPost; x: PlatformPost; facebook: PlatformPost; threads: PlatformPost; video: string; cover: string }
export const PLATFORMS: [keyof PublishPack & string, string][] = [["youtube", "YouTube Shorts"], ["tiktok", "TikTok"], ["instagram", "Instagram Reels"], ["facebook", "Facebook Reels"], ["threads", "Threads"], ["x", "X"]];
export interface JobView { id: string; job: Job; result: any; log_tail: string }
export interface ShortsSettings { elevenlabs_api_key: string; elevenlabs_max_chars: number; shorts_dir: string; sf_engine: string; ffmpeg: string }
export interface AgentSettings { base_url: string; api_key: string; model: string }
export interface ChatReply { session_id: string; reply: string; actions: { tool: string; args: any; ok: boolean; summary: string }[]; model: string; episode_id: string | null }
export interface Suggestion { title: string; topic: string; style: Style; lang: string; duration: number }

export const call = <T = any>(tool: string, args: Record<string, unknown> = {}) => invoke<T>("cmd_shorts_call", { tool, args });

export const shorts = {
  styles: () => call<StyleInfo[]>("shorts_styles"),
  doctor: () => call<{ name: string; ok: boolean; detail: string }[]>("shorts_doctor"),
  list: (project_id?: string) => call<EpisodeSummary[]>("shorts_list", project_id ? { project_id } : {}),
  get: (id: string) => call<EpisodeView>("shorts_get", { id }),
  create: (a: { title: string; topic: string; style: Style; lang: string; duration: number; project_id?: string }) => call<EpisodeView>("shorts_create", a),
  fromDocuments: (document_ids: string[], o: { style?: Style; lang?: string; duration?: number } = {}) => call<EpisodeView>("shorts_from_document", { document_ids, ...o }),
  update: (id: string, patch: Partial<Episode>) => call<EpisodeView>("shorts_update", { id, patch }),
  suggest: (idea: string, project_id?: string) => call<Suggestion>("shorts_suggest", project_id ? { idea, project_id } : { idea }),
  script: (id: string) => call<EpisodeView>("shorts_generate_script", { id }),
  approve: (id: string, stage: string, approved = true) => call<EpisodeView>("shorts_approve", { id, stage, approved }),
  brief: (id: string) => call<{ prompt: string; brief_path: string; markdown: string; skill: string; episode_dir: string }>("shorts_agent_brief", { id }),
  scene: (id: string) => call<JobView>("shorts_stickman_scene", { id }),
  voice: (id: string, only: string[] = []) => call<JobView>("shorts_voice", { id, only }),
  build: (id: string) => call<JobView>("shorts_build", { id }),
  finish: (id: string) => call<JobView>("shorts_finish", { id }),
  job: (id: string) => call<JobView>("shorts_job", { id }),
  stills: (id: string, at?: number[]) => call<string[]>("shorts_stills", at ? { id, at } : { id }),
  sounds: (project_id?: string) => call<{ sound_dir: string; files: string[] }>("shorts_sounds", project_id ? { project_id } : {}),
  del: (id: string) => call("shorts_delete", { id }),
  brandGet: (project_id?: string) => call<BrandKit>("shorts_brand_get", project_id ? { project_id } : {}),
  brandSave: (brand: BrandKit, project_id?: string) => call<BrandKit>("shorts_brand_save", project_id ? { brand, project_id } : { brand }),
  packMake: (id: string, cover_at?: number, cover_text?: string) => call<JobView>("shorts_publish_pack", { id, ...(cover_at != null ? { cover_at } : {}), ...(cover_text ? { cover_text } : {}) }),
  packGet: (id: string) => call<PublishPack | null>("shorts_get_publish_pack", { id }),
  packSave: (id: string, pack: PublishPack) => call<PublishPack>("shorts_publish_pack_save", { id, pack }),
  push: (id: string, platforms: string[], scheduled_at?: number) => call<{ platform: string; schedule_id: string; scheduled_at: number }[]>("shorts_push", { id, platforms, ...(scheduled_at ? { scheduled_at } : {}) }),
};

export const settingsGet = () => invoke<ShortsSettings>("cmd_shorts_settings_get");
export const settingsSave = (settings: ShortsSettings) => invoke<void>("cmd_shorts_settings_save", { settings });
export const agentGet = () => invoke<AgentSettings>("cmd_agent_settings_get");
export const agentSave = (settings: AgentSettings) => invoke<void>("cmd_agent_settings_save", { settings });
export const agentModels = () => invoke<string[]>("cmd_agent_models");
export const chatSend = (message: string, sessionId?: string, episodeId?: string, projectId?: string) =>
  invoke<ChatReply>("cmd_shorts_chat", { sessionId: sessionId ?? null, episodeId: episodeId ?? null, projectId: projectId ?? null, message });
export interface ConnectInfo { mcp_command: string; http_base: string; api_base: string; mcp_http_url: string; bind: string; http_token: string; shorts_dir: string; tools: number }
export const connectInfo = () => invoke<ConnectInfo>("cmd_shorts_connect_info");
export const exportFile = (src: string, dest: string) => invoke<void>("cmd_shorts_export_file", { src, dest });
export const readText = (path: string) => invoke<string>("cmd_shorts_read_text", { path });
export const reveal = (path: string) => invoke<void>("cmd_shorts_reveal", { path });

/** URL the webview can load for a file in the Shorts folder; `v` busts the cache after a re-render. */
export const fileUrl = (path?: string | null, v?: number) => (path ? `${convertFileSrc(path)}${v ? `?v=${v}` : ""}` : "");

export const OPENCODE_GO_URL = "https://opencode.ai/inference/go/openai/v1";

export function postText(p: PlatformPost): string {
  const body = (p.description || "").trim() || (p.caption || "").trim();
  const tags = (p.hashtags || []).map((t) => "#" + t.replace(/^#/, "").replace(/\s+/g, "")).join(" ");
  return tags && !body.includes(tags) ? `${body}\n\n${tags}` : body;
}

export interface ModelInfo { id: string; name: string; chat: boolean; tools: boolean; efforts: string[] }
/** Models at any OpenAI-compatible base URL; an empty key uses the saved main AI key. */
export const aiModels = (base_url: string, api_key: string) => invoke<ModelInfo[]>("cmd_ai_models", { baseUrl: base_url, apiKey: api_key });
