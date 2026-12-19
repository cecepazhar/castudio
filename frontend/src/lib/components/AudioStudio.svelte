<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { page } from "$app/state";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { call, ebookChapters, type Document } from "$lib/api";
  import { fileUrl } from "$lib/shorts";
  import { projectStore } from "$lib/stores/projectStore.svelte";

  // Audio Studio: audio books from e-book chapters, sound effects and music, each saved as MP3 + WAV.
  type Tab = "book" | "sfx" | "music" | "library";
  type Item = { id: string; kind: string; title: string; source: string; prompt: string; duration: number; mp3: string; wav: string; chapters: any[]; licence: string; created_at: number; forge_id: string };
  const TABS: { key: Tab; label: string }[] = [
    { key: "book", label: "🎧 Audio Book" }, { key: "sfx", label: "💥 Sound FX" }, { key: "music", label: "🎵 Music" }, { key: "library", label: "📚 Pustaka" },
  ];
  const PROVIDERS = [
    { v: "edge", l: "Edge (online, gratis)", voice: "id-ID-ArdiNeural" },
    { v: "clone", l: "Klon suara saya (offline)", voice: "saya" },
    { v: "elevenlabs", l: "ElevenLabs (berbayar)", voice: "" },
    { v: "kokoro", l: "Kokoro (offline, Inggris)", voice: "am_michael" },
  ];

  let tab = $state<Tab>("book");
  let err = $state("");
  let job = $state<any>(null);
  let items = $state<Item[]>([]);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const projectId = $derived(projectStore.activeProject?.id);

  // book
  let chapters = $state<Document[]>([]);
  let picked = $state<Record<string, boolean>>({});
  let provider = $state("edge");
  let voice = $state("id-ID-ArdiNeural");
  let speed = $state(1.0);
  let allowPh = $state(false);
  // sfx
  let sfxEngine = $state<"procedural" | "elevenlabs">("procedural");
  let recipes = $state<{ key: string; label: string; seconds: number }[]>([]);
  let recipe = $state("ding");
  let sfxPrompt = $state("");
  let sfxSeconds = $state<number | null>(null);
  // music
  let musicEngine = $state<"loop" | "elevenlabs">("loop");
  let musicPrompt = $state("");
  let musicSeconds = $state(60);
  let loopAsset = $state("");
  let loopPath = $state("");
  // send to CAForge
  let forgeFor = $state<string | null>(null);
  let forgeId = $state("");

  const running = $derived(job && (job.state === "queued" || job.state === "running"));

  async function loadChapters() {
    if (!projectId) { chapters = []; return; }
    chapters = await ebookChapters(projectId).catch(() => []);
    const only = page.url.searchParams.get("doc");
    picked = Object.fromEntries(chapters.map((c) => [c.id, only ? c.id === only : true]));
  }
  async function loadItems() { items = await call<Item[]>("audio_list").catch(() => []); }

  async function start(tool: string, args: Record<string, unknown>) {
    err = "";
    try { job = await call(tool, args); poll(); } catch (e) { err = String(e); }
  }
  async function poll() {
    if (!job) return;
    try { job = await call("queue_get", { id: job.id }); } catch (e) { err = String(e); return; }
    if (job.state === "queued" || job.state === "running") timer = setTimeout(poll, 1000);
    else { if (job.state !== "done") err = job.message; loadItems(); }
  }
  async function cancel() { if (job) await call("queue_cancel", { id: job.id }).catch((e) => (err = String(e))); }

  function makeBook() {
    const ids = chapters.filter((c) => picked[c.id]).map((c) => c.id);
    start("audio_book", { project_id: projectId, doc_ids: ids, voice: { provider, voice, speed }, allow_placeholders: allowPh });
  }
  function makeSfx() {
    start("audio_sfx", sfxEngine === "procedural" ? { engine: "procedural", recipe, duration: sfxSeconds ?? undefined } : { engine: "elevenlabs", prompt: sfxPrompt, duration: sfxSeconds ?? undefined });
  }
  function makeMusic() {
    start("audio_music", musicEngine === "loop" ? { engine: "loop", seconds: musicSeconds, asset: loopAsset || undefined, path: loopPath || undefined } : { engine: "elevenlabs", prompt: musicPrompt, seconds: musicSeconds });
  }
  async function pickLoopFile() {
    const f = await openDialog({ multiple: false, filters: [{ name: "Audio", extensions: ["mp3", "wav", "ogg", "flac", "m4a"] }] });
    if (typeof f === "string") { loopPath = f; loopAsset = ""; }
  }
  async function sendToForge(it: Item) {
    try { await call("audio_to_forge", { id: it.id, forge_id: forgeId.trim() }); forgeFor = null; forgeId = ""; loadItems(); }
    catch (e) { err = String(e); }
  }

  const fmt = (s: number) => `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, "0")}`;
  $effect(() => { void projectId; loadChapters(); });
  onMount(async () => {
    if (page.url.searchParams.get("doc")) tab = "book";
    recipes = await call("audio_recipes").catch(() => []);
    loadItems();
  });
  onDestroy(() => clearTimeout(timer));
</script>

<div class="h-full overflow-auto p-4 text-xs text-[#D1D5DB] space-y-3">
  <div class="flex items-center gap-3">
    <div class="font-bold text-white text-sm">Audio Studio</div>
    <div class="text-[#6B7280]">Audio book, sound effect, dan musik · selalu MP3 + WAV</div>
  </div>
  <div class="flex gap-1">
    {#each TABS as t}<button class="tab {tab === t.key ? 'tab-on' : ''}" onclick={() => (tab = t.key)}>{t.label}</button>{/each}
  </div>
  {#if err}<div class="p-2 rounded border border-red-700/50 bg-red-950/30 text-red-200 flex gap-2"><span class="flex-1 break-words">{err}</span><button onclick={() => (err = "")}>✕</button></div>{/if}

  {#if tab === "book"}
    {#if !projectId}
      <div class="text-amber-300">Pilih proyek dulu (menu Proyek & Dokumen); bab E-Book proyek itu yang dinarasikan.</div>
    {:else}
      <div class="grid grid-cols-2 gap-4">
        <div class="card p-3">
          <div class="flex mb-2"><div class="text-white font-semibold flex-1">Bab ({chapters.filter((c) => picked[c.id]).length}/{chapters.length})</div>
            <button class="text-violet-300" onclick={() => (picked = Object.fromEntries(chapters.map((c) => [c.id, true])))}>semua</button></div>
          {#each chapters as c, i}<label class="flex gap-2 py-0.5"><input type="checkbox" bind:checked={picked[c.id]} /> <span class="text-[#6B7280]">{i + 1}.</span> {c.title}</label>{/each}
          {#if !chapters.length}<div class="text-[#6B7280]">Proyek ini belum punya bab E-Book.</div>{/if}
        </div>
        <div class="card p-3 space-y-2">
          <div><div class="lbl">Suara</div>
            <select class="inp" bind:value={provider} onchange={() => (voice = PROVIDERS.find((p) => p.v === provider)?.voice ?? "")}>{#each PROVIDERS as p}<option value={p.v}>{p.l}</option>{/each}</select></div>
          <div class="grid grid-cols-2 gap-2">
            <div><div class="lbl">Nama suara / voice id</div><input class="inp" bind:value={voice} placeholder="id-ID-ArdiNeural" /></div>
            <div><div class="lbl">Kecepatan</div><input class="inp" type="number" min="0.7" max="1.3" step="0.05" bind:value={speed} /></div>
          </div>
          <label class="flex gap-2"><input type="checkbox" bind:checked={allowPh} /> Tetap narasikan walau masih ada [ISI: ...]</label>
          <div class="text-[#6B7280]">Hasil: WAV + MP3 per bab (±-20 LUFS, puncak di bawah -3 dBTP, jeda di awal/akhir) dan satu buku utuh dengan penanda bab. Baris yang tidak berubah dipakai ulang.</div>
          <button class="btn-primary" disabled={running || !chapters.some((c) => picked[c.id])} onclick={makeBook}>▶ Buat audio book</button>
        </div>
      </div>
    {/if}
  {:else if tab === "sfx"}
    <div class="card p-3 space-y-2 max-w-2xl">
      <div class="flex gap-2">
        <button class="tab flex-1 {sfxEngine === 'procedural' ? 'tab-on' : ''}" onclick={() => (sfxEngine = "procedural")}>Offline (gratis)</button>
        <button class="tab flex-1 {sfxEngine === 'elevenlabs' ? 'tab-on' : ''}" onclick={() => (sfxEngine = "elevenlabs")}>ElevenLabs (±200 kredit)</button>
      </div>
      {#if sfxEngine === "procedural"}
        <div class="grid grid-cols-5 gap-1">{#each recipes as r}<button class="tab {recipe === r.key ? 'tab-on' : ''}" onclick={() => { recipe = r.key; sfxSeconds = null; }}>{r.label}<div class="text-[10px] text-[#6B7280]">{r.seconds} dtk</div></button>{/each}</div>
      {:else}
        <div><div class="lbl">Gambarkan suaranya (bahasa Inggris paling akurat)</div><input class="inp" bind:value={sfxPrompt} placeholder="soft rain on a window, close" /></div>
      {/if}
      <div class="flex gap-2 items-end">
        <div><div class="lbl">Durasi (detik, opsional)</div><input class="inp" style="width: 7rem" type="number" min="0.05" max="30" step="0.1" bind:value={sfxSeconds} /></div>
        <button class="btn-primary" disabled={running || (sfxEngine === "elevenlabs" && !sfxPrompt.trim())} onclick={makeSfx}>▶ Buat</button>
      </div>
    </div>
  {:else if tab === "music"}
    <div class="card p-3 space-y-2 max-w-2xl">
      <div class="flex gap-2">
        <button class="tab flex-1 {musicEngine === 'loop' ? 'tab-on' : ''}" onclick={() => (musicEngine = "loop")}>Loop dari pustaka / file</button>
        <button class="tab flex-1 {musicEngine === 'elevenlabs' ? 'tab-on' : ''}" onclick={() => (musicEngine = "elevenlabs")}>ElevenLabs Music</button>
      </div>
      {#if musicEngine === "loop"}
        <div class="flex gap-2 items-end">
          <div class="flex-1"><div class="lbl">Aset musik CAForge (id, mis. mus_ct_vlog_lofi_01)</div><input class="inp" bind:value={loopAsset} oninput={() => (loopPath = "")} placeholder="mus_..." /></div>
          <button class="btn" onclick={pickLoopFile}>atau file…</button>
        </div>
        {#if loopPath}<div class="text-[#9CA3AF] truncate">File: {loopPath}</div>{/if}
      {:else}
        <div><div class="lbl">Gambarkan musiknya</div><input class="inp" bind:value={musicPrompt} placeholder="warm lo-fi for a daily vlog, mellow guitar, 85 BPM" /></div>
        <div class="text-amber-300 text-[11px]">Syarat ElevenLabs Music (dicatat di CAAssets/licenses): penggunaan individu, streaming boleh di paket Creator, tidak boleh dijadikan pustaka musik/dijual ulang.</div>
      {/if}
      <div class="flex gap-2 items-end">
        <div><div class="lbl">Panjang (detik)</div><input class="inp" style="width: 7rem" type="number" min="5" max="900" step="5" bind:value={musicSeconds} /></div>
        <button class="btn-primary" disabled={running || (musicEngine === "loop" ? !loopAsset && !loopPath : !musicPrompt.trim())} onclick={makeMusic}>▶ Buat</button>
      </div>
    </div>
  {/if}

  {#if job}
    <div class="card p-3 flex items-center gap-3">
      <div class="flex-1">
        <div class="h-2 rounded-full overflow-hidden bg-[#2e2346]"><div class="h-full bg-[#8b5cf6]" style="width:{Math.round((job.progress ?? 0) * 100)}%"></div></div>
        <div class="mt-1 text-[#9CA3AF]">{job.title} · {job.state === "done" ? "selesai" : job.state === "queued" ? "menunggu antrean" : job.state === "running" ? `${Math.round(job.progress * 100)}% ${job.message}` : job.state}</div>
      </div>
      {#if running}<button class="btn" onclick={cancel}>Batalkan</button>{/if}
    </div>
  {/if}

  {#if tab === "library" || items.length}
    <div class="space-y-2">
      <div class="text-white font-semibold">{tab === "library" ? "Pustaka" : "Terbaru"}</div>
      {#each (tab === "library" ? items : items.slice(0, 4)) as it (it.id)}
        <div class="card p-3 space-y-1">
          <div class="flex gap-2 items-center">
            <span>{it.kind === "audiobook" ? "🎧" : it.kind === "sfx" ? "💥" : "🎵"}</span>
            <div class="flex-1 min-w-0"><div class="text-white truncate">{it.title}</div><div class="text-[10px] text-[#6B7280]">{fmt(it.duration)} · {it.source}{it.forge_id ? ` · di CAForge: ${it.forge_id}` : ""}</div></div>
            {#if it.kind !== "audiobook"}<button class="btn" onclick={() => { forgeFor = it.id; forgeId = it.kind === "music" ? "mus_castudio_" : "sfx_castudio_"; }}>Kirim ke CAForge</button>{/if}
          </div>
          <audio controls src={fileUrl(it.mp3)} class="w-full h-8"></audio>
          <div class="text-[10px] text-[#6B7280] break-all select-text">MP3: {it.mp3}<br />WAV: {it.wav}</div>
          {#if it.chapters?.length}<div class="text-[10px] text-[#9CA3AF]">{it.chapters.map((c, i) => `${i + 1}. ${c.title} (${fmt(c.duration)})`).join(" · ")}</div>{/if}
          <div class="text-[10px] text-[#9CA3AF]">Lisensi: {it.licence}</div>
          {#if forgeFor === it.id}
            <div class="flex gap-2"><input class="inp flex-1" bind:value={forgeId} placeholder="sfx_castudio_..." /><button class="btn-primary" onclick={() => sendToForge(it)}>Kirim</button><button class="btn" onclick={() => (forgeFor = null)}>Batal</button></div>
          {/if}
        </div>
      {/each}
      {#if tab === "library" && !items.length}<div class="text-[#6B7280]">Belum ada audio.</div>{/if}
    </div>
  {/if}
</div>

<style>
  .card { background: #111116; border: 1px solid #272732; border-radius: 8px; }
  .tab { padding: 6px 10px; border-radius: 8px; border: 1px solid #272732; background: #18181f; color: #d1d5db; text-align: center; }
  .tab:hover { color: #fff; }
  .tab-on { border-color: #8b5cf6; background: #2a1f4d; color: #fff; }
  .lbl { color: #9ca3af; margin-bottom: 4px; }
</style>
