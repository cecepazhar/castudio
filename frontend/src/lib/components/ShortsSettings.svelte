<script lang="ts">
  import type { ConnectInfo } from "$lib/shorts";
  import { onMount } from "svelte";
  import {
    shorts, settingsGet, settingsSave, agentGet, agentSave, agentModels, connectInfo, OPENCODE_GO_URL,
    type BrandKit, type ShortsSettings, type AgentSettings,
  } from "$lib/shorts";

  let { projectId, onClose, inline = false }: { projectId?: string; onClose: () => void; inline?: boolean } = $props();

  let tab = $state<"brand" | "voice" | "agent" | "connect" | "doctor">("brand");
  let brand = $state<BrandKit | null>(null);
  let terms = $state("");
  let st = $state<ShortsSettings | null>(null);
  let ag = $state<AgentSettings>({ base_url: "", api_key: "", model: "" });
  let models = $state<string[]>([]);
  let info = $state<ConnectInfo | null>(null);
  let doctor = $state<{ name: string; ok: boolean; detail: string }[]>([]);
  let msg = $state("");
  let err = $state("");

  onMount(async () => {
    try {
      brand = await shorts.brandGet(projectId);
      terms = brand.en_terms.join(", ");
      st = await settingsGet();
      ag = await agentGet();
      info = await connectInfo();
      doctor = await shorts.doctor();
    } catch (e) { err = String(e); }
  });

  async function run(f: () => Promise<unknown>, ok: string) {
    err = ""; msg = "";
    try { await f(); msg = ok; } catch (e) { err = String(e); }
  }

  const saveBrand = () => run(async () => {
    brand!.en_terms = terms.split(",").map((s) => s.trim()).filter(Boolean);
    brand = await shorts.brandSave($state.snapshot(brand!) as BrandKit, projectId);
  }, projectId ? "Brand kit proyek disimpan." : "Brand kit global disimpan.");

  const mcpJson = $derived(info ? JSON.stringify({ mcpServers: { castudio: { command: info.mcp_command, args: [] } } }, null, 2) : "");
  const claudeCmd = $derived(info ? `claude mcp add castudio -- ${info.mcp_command}` : "");
  const hermesYaml = $derived(info ? `mcp_servers:\n  castudio:\n    command: ${info.mcp_command}\n    args: []` : "");
  const curl = $derived(info ? `curl -s -X POST ${info.api_base}/call/queue_list \\\n  -H "Authorization: Bearer ${info.http_token}" -d '{"state":"active"}'` : "");
</script>

<div class="text-xs {inline ? 'w-full' : 'fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4'}">
  <div class="bg-[#121217] border border-[#272732] rounded-xl w-full max-w-3xl flex flex-col overflow-hidden {inline ? '' : 'max-h-[88vh]'}">
    <div class="px-5 py-3 border-b border-[#272732] flex items-center gap-2">
      <h3 class="font-bold text-white text-sm flex-1">Shorts Studio — Pengaturan</h3>
      {#if !inline}<button class="btn-ghost" onclick={onClose} aria-label="Tutup">✕</button>{/if}
    </div>
    <div class="px-5 pt-2 flex gap-1 border-b border-[#272732]">
      {#each [["brand", "Brand kit"], ["voice", "Suara & kunci"], ["agent", "Chat AI"], ["connect", "Koneksi agent"], ["doctor", "Cek alat"]] as [k, l]}
        <button class="px-3 py-2 {tab === k ? 'text-white border-b-2 border-[#8B5CF6]' : 'text-[#9CA3AF]'}" onclick={() => (tab = k as typeof tab)}>{l}</button>
      {/each}
    </div>
    <div class="p-5 overflow-y-auto space-y-3 flex-1">
      {#if err}<div class="text-[#F87171]">{err}</div>{/if}
      {#if msg}<div class="text-[#34D399]">{msg}</div>{/if}

      {#if tab === "brand" && brand}
        <p class="text-[#9CA3AF]">Dipakai end card, cover, naskah AI, dan suara. {projectId ? "Tersimpan untuk proyek aktif." : "Global (tidak ada proyek aktif)."}</p>
        <div class="grid grid-cols-2 gap-3">
          <div><span class="lbl">Nama produk</span><input class="inp" bind:value={brand.name} /></div>
          <div><span class="lbl">Tagline</span><input class="inp" bind:value={brand.tagline} /></div>
          <div><span class="lbl">Domain (tampil)</span><input class="inp" bind:value={brand.domain} placeholder="cacalm.fathforce.com" /></div>
          <div><span class="lbl">Domain diucapkan</span><input class="inp" bind:value={brand.domain_spoken} placeholder="cacalm dot fathforce dot com" /></div>
          <div><span class="lbl">Badge</span><input class="inp" bind:value={brand.badge} /></div>
          <div><span class="lbl">Platform</span><input class="inp" bind:value={brand.platforms} placeholder="Windows · macOS · Linux" /></div>
          <div><span class="lbl">Ajakan (di atas domain)</span><input class="inp" bind:value={brand.cta} /></div>
          <div><span class="lbl">URL kedua</span><input class="inp" bind:value={brand.secondary_url} /></div>
          <div><span class="lbl">Studio</span><input class="inp" bind:value={brand.studio} /></div>
          <div><span class="lbl">Path logo (svg/png)</span><input class="inp" bind:value={brand.logo_path} /></div>
          <div class="flex gap-2">
            <div class="flex-1"><span class="lbl">Warna utama</span><input class="inp h-8" type="color" bind:value={brand.color_primary} /></div>
            <div class="flex-1"><span class="lbl">Tinta</span><input class="inp h-8" type="color" bind:value={brand.color_ink} /></div>
            <div class="flex-1"><span class="lbl">Kartu</span><input class="inp h-8" type="color" bind:value={brand.color_card} /></div>
          </div>
          <div><span class="lbl">Font caption</span><input class="inp" bind:value={brand.caption_font} /></div>
          <div class="col-span-2"><span class="lbl">Istilah dibaca gaya Inggris (pisahkan koma) — ElevenLabs</span><input class="inp" bind:value={terms} placeholder="CACalm, cacalm dot fathforce dot com" /></div>
          <div class="col-span-2"><span class="lbl">Folder suara latar (bed)</span><input class="inp" bind:value={brand.sound_dir} placeholder="/home/…/audio" /></div>
        </div>
        <div class="text-white font-semibold pt-2">Suara default episode baru</div>
        <div class="grid grid-cols-3 gap-3">
          <div><span class="lbl">Provider</span>
            <select class="inp" bind:value={brand.voice.provider}><option value="elevenlabs">ElevenLabs</option><option value="edge">Edge</option><option value="kokoro">Kokoro</option><option value="file">Rekaman sendiri</option></select></div>
          <div><span class="lbl">Voice</span><input class="inp" bind:value={brand.voice.voice} /></div>
          <div><span class="lbl">Model</span><input class="inp" bind:value={brand.voice.model} /></div>
        </div>
        <button class="btn-primary" onclick={saveBrand}>Simpan brand kit</button>

      {:else if tab === "voice" && st}
        <div class="grid grid-cols-2 gap-3">
          <div class="col-span-2"><span class="lbl">ElevenLabs API key (disimpan lokal; kosongkan = tidak diubah)</span><input class="inp" type="password" bind:value={st.elevenlabs_api_key} /></div>
          <div><span class="lbl">Batas karakter per sekali buat suara</span><input class="inp" type="number" bind:value={st.elevenlabs_max_chars} /></div>
          <div><span class="lbl">Folder Shorts (kosong = default)</span><input class="inp" bind:value={st.shorts_dir} placeholder={info?.shorts_dir} /></div>
          <div><span class="lbl">Engine stick-figure (kosong = otomatis)</span><input class="inp" bind:value={st.sf_engine} /></div>
          <div><span class="lbl">ffmpeg (kosong = otomatis)</span><input class="inp" bind:value={st.ffmpeg} /></div>
        </div>
        <button class="btn-primary" onclick={() => run(() => settingsSave($state.snapshot(st!) as ShortsSettings), "Disimpan.")}>Simpan</button>

      {:else if tab === "agent"}
        <p class="text-[#9CA3AF]">Model untuk panel chat. Kosong = pakai provider AI utama CAStudio. Harus kompatibel OpenAI dan mendukung tool calling.</p>
        <div class="flex gap-2">
          <button class="btn" onclick={() => { ag.base_url = OPENCODE_GO_URL; }}>Preset OpenCode Go</button>
          <button class="btn" onclick={() => { ag.base_url = ""; ag.api_key = ""; ag.model = ""; }}>Pakai provider utama</button>
        </div>
        <div class="grid grid-cols-2 gap-3">
          <div class="col-span-2"><span class="lbl">Base URL</span><input class="inp" bind:value={ag.base_url} placeholder={OPENCODE_GO_URL} /></div>
          <div><span class="lbl">API key</span><input class="inp" type="password" bind:value={ag.api_key} /></div>
          <div><span class="lbl">Model</span>
            <div class="flex gap-1">
              <input class="inp" list="agent-models" bind:value={ag.model} placeholder="mis. model Hy di OpenCode Go" />
              <datalist id="agent-models">{#each models as m}<option value={m}></option>{/each}</datalist>
            </div></div>
        </div>
        <div class="flex gap-2">
          <button class="btn-primary" onclick={() => run(() => agentSave($state.snapshot(ag)), "Disimpan.")}>Simpan</button>
          <button class="btn" onclick={() => run(async () => { await agentSave($state.snapshot(ag)); models = await agentModels(); }, "Daftar model dimuat — pilih dari kolom Model.")}>Ambil daftar model</button>
        </div>
        {#if models.length}<div class="text-[#6B7280]">{models.length} model: {models.join(", ")}</div>{/if}
        <p class="text-[10px] text-[#6B7280]">OpenCode Go sedang memindahkan endpoint (sebagian dokumentasi menyebut <code>https://opencode.ai/inference/go/openai/v1</code>). Bila "Ambil daftar model" gagal, coba URL itu.</p>

      {:else if tab === "connect" && info}
        <p class="text-[#9CA3AF]">Claude Code, Hermes, dan OpenClaw mengendalikan <b>semua studio</b> CAStudio ({info.tools} tool: Shorts, E-Book, Presentation, Audio, Convert, aset, antrean, dashboard) lewat <b>MCP</b>. n8n memakai <b>MCP HTTP</b> atau <b>REST</b> selama aplikasi terbuka (atau jalankan <code>castudio-mcp http</code> tanpa aplikasi).</p>
        <div><span class="lbl">n8n MCP Client (HTTP Streamable)</span><pre class="code select-text">Endpoint: {info.mcp_http_url}
Header:   Authorization: Bearer {info.http_token}</pre></div>
        <div><span class="lbl">Claude Code</span><pre class="code select-text">{claudeCmd}</pre></div>
        <div><span class="lbl">Hermes (config.yaml)</span><pre class="code select-text">{hermesYaml}</pre></div>
        <div><span class="lbl">Klien MCP lain (JSON)</span><pre class="code select-text">{mcpJson}</pre></div>
        <div><span class="lbl">HTTP API (Bearer token)</span><pre class="code select-text">{curl}</pre>
          <div class="text-[#6B7280] mt-1">Juga: <code>GET {info.api_base}/tools</code>, <code>POST {info.http_base}/chat</code> {"{message, session_id?, episode_id?}"}. Mendengar di <code>{info.bind}</code> (setting <code>agent_http_bind</code> / <code>agent_http_port</code>). Panduan: docs/AGENTS.md.</div></div>
        <div class="text-[#6B7280]">Folder episode: <code>{info.shorts_dir}</code></div>

      {:else if tab === "doctor"}
        {#each doctor as d}
          <div class="flex gap-2 {d.ok ? 'text-[#D1D5DB]' : 'text-amber-300'}"><span>{d.ok ? "✓" : "✗"}</span><span class="w-64">{d.name}</span><span class="text-[#6B7280] truncate">{d.detail}</span></div>
        {/each}
        <button class="btn" onclick={async () => (doctor = await shorts.doctor())}>Cek ulang</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .code { background: #0a0a0c; border: 1px solid #272732; border-radius: 0.5rem; padding: 0.5rem; white-space: pre-wrap; word-break: break-all; color: #c4b5fd; font-size: 11px; }
</style>
