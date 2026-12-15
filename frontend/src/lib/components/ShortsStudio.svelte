<script lang="ts">
  import { onDestroy } from "svelte";
  import { save as saveDialog } from "@tauri-apps/plugin-dialog";
  import {
    shorts, fileUrl, exportFile, reveal, readText, postText,
    type EpisodeSummary, type EpisodeView, type Beat, type JobView, type PublishPack, type Style,
  } from "$lib/shorts";
  import ShortsChat from "./ShortsChat.svelte";
  import ShortsSettings from "./ShortsSettings.svelte";

  let { projectId }: { projectId?: string } = $props();

  const STYLES: { key: Style; label: string; note: string }[] = [
    { key: "papercraft", label: "Papercraft", note: "Diorama kertas 3D — adegan dibangun agent (Claude Code / Hermes)" },
    { key: "pixelcore", label: "Pixelcore", note: "Pixel art berlapis & bercahaya — adegan dibangun agent" },
    { key: "stickman", label: "Stickman", note: "Kartun stickman — otomatis penuh di CAStudio" },
    { key: "isometric", label: "Isometric", note: "Diorama isometrik + stickman — otomatis penuh" },
  ];
  const STAGES: Record<string, string> = {
    brief: "Brief", "script-review": "Review naskah", building: "Produksi", "picture-ready": "Gambar siap",
    review: "Review akhir", approved: "Disetujui",
  };
  const TABS = [
    { key: "script", label: "1 · Naskah" },
    { key: "picture", label: "2 · Gambar" },
    { key: "voice", label: "3 · Suara" },
    { key: "finish", label: "4 · Hasil" },
    { key: "publish", label: "5 · Publikasi" },
  ] as const;

  let list = $state<EpisodeSummary[]>([]);
  let sel = $state<EpisodeView | null>(null);
  let tab = $state<(typeof TABS)[number]["key"]>("script");
  let job = $state<JobView | null>(null);
  let busy = $state("");
  let err = $state("");
  let note = $state("");
  let showNew = $state(false);
  let showSettings = $state(false);
  let showChat = $state(true);
  let bust = $state(Date.now());
  let draft = $state({ title: "", topic: "", style: "papercraft" as Style, lang: "id", duration: 39 });
  let beats = $state<Beat[]>([]);
  let dirty = $state(false);
  let brief = $state<{ prompt: string; brief_path: string } | null>(null);
  let stills = $state<string[]>([]);
  let qa = $state<any>(null);
  let pack = $state<PublishPack | null>(null);
  let platforms = $state<Record<string, boolean>>({ youtube: true, tiktok: true, instagram: true, x: false });
  let pushAt = $state("");
  let copied = $state("");
  let timer: ReturnType<typeof setInterval> | null = null;

  async function refreshList() {
    try { list = await shorts.list(projectId); } catch (e) { err = String(e); }
  }

  async function open(id: string) {
    err = ""; note = ""; brief = null; stills = []; qa = null; pack = null;
    sel = await shorts.get(id);
    beats = structuredClone($state.snapshot(sel.episode.beats));
    dirty = false;
    bust = Date.now();
    await loadSide();
    job = await shorts.job(id);
    if (job.job.state === "running") poll();
  }

  async function loadSide() {
    if (!sel) return;
    if (sel.paths.qa_report) { try { qa = JSON.parse(await readText(sel.paths.qa_report)); } catch { qa = null; } }
    try { pack = await shorts.packGet(sel.episode.id); } catch { pack = null; }
  }

  async function reload() {
    if (!sel) return;
    const id = sel.episode.id;
    sel = await shorts.get(id);
    if (!dirty) beats = structuredClone($state.snapshot(sel.episode.beats));
    bust = Date.now();
    await loadSide();
    await refreshList();
  }

  function poll() {
    if (timer) clearInterval(timer);
    timer = setInterval(async () => {
      if (!sel) return;
      job = await shorts.job(sel.episode.id);
      if (job.job.state !== "running") {
        clearInterval(timer!); timer = null;
        if (job.job.state === "failed") err = job.job.message;
        else note = `${job.job.kind} selesai`;
        await reload();
      }
    }, 1500);
  }
  onDestroy(() => timer && clearInterval(timer));

  async function act<T>(label: string, f: () => Promise<T>): Promise<T | undefined> {
    busy = label; err = ""; note = "";
    try { return await f(); } catch (e) { err = String(e); } finally { busy = ""; }
  }

  async function startJob(label: string, f: () => Promise<JobView>) {
    const j = await act(label, f);
    if (j) { job = j; poll(); }
  }

  async function create() {
    const v = await act("Membuat episode", () => shorts.create({ ...draft, project_id: projectId }));
    if (v) { showNew = false; draft.title = ""; draft.topic = ""; await refreshList(); await open(v.episode.id); }
  }

  async function saveBeats() {
    if (!sel) return;
    const v = await act("Menyimpan naskah", () => shorts.update(sel!.episode.id, { beats: $state.snapshot(beats) as Beat[] }));
    if (v) { sel = v; dirty = false; note = "Naskah disimpan. Persetujuan naskah perlu diberikan lagi."; }
  }

  async function genScript() {
    if (!sel) return;
    const v = await act("AI menulis naskah", () => shorts.script(sel!.episode.id));
    if (v) { sel = v; beats = structuredClone($state.snapshot(v.episode.beats)); dirty = false; }
  }

  async function approve(stage: string, value = true) {
    if (!sel) return;
    if (stage === "script" && dirty) await saveBeats();
    const v = await act("Menyimpan persetujuan", () => shorts.approve(sel!.episode.id, stage, value));
    if (v) { sel = v; await refreshList(); }
  }

  async function saveEpisode(patch: Record<string, unknown>) {
    if (!sel) return;
    const v = await act("Menyimpan", () => shorts.update(sel!.episode.id, patch as any));
    if (v) sel = v;
  }

  function addBeat() {
    const last = beats[beats.length - 1];
    const start = last ? +(last.end + 0.4).toFixed(1) : 0.5;
    beats.push({ id: `b${beats.length + 1}`, start, end: Math.min(start + 5, sel?.episode.duration ?? 39), caption: "", vo: "", visual: "" });
    dirty = true;
  }

  async function makeBrief() {
    if (!sel) return;
    const b = await act("Menulis brief agent", () => shorts.brief(sel!.episode.id));
    if (b) { brief = b; await reload(); }
  }

  async function takeStills() {
    if (!sel) return;
    const s = await act("Mengambil still", () => shorts.stills(sel!.episode.id));
    if (s) { stills = s; bust = Date.now(); }
  }

  async function copy(text: string, key: string) {
    await navigator.clipboard.writeText(text);
    copied = key; setTimeout(() => (copied = ""), 1500);
  }

  async function download(src: string | undefined | null, name: string) {
    if (!src) return;
    const dest = await saveDialog({ defaultPath: name });
    if (dest) await act("Menyimpan file", () => exportFile(src, dest)).then(() => (note = `Tersimpan: ${dest}`));
  }

  async function savePack() {
    if (!sel || !pack) return;
    const p = await act("Menyimpan paket publikasi", () => shorts.packSave(sel!.episode.id, $state.snapshot(pack) as PublishPack));
    if (p) { pack = p; bust = Date.now(); note = "Paket publikasi disimpan."; }
  }

  async function push() {
    if (!sel) return;
    const ps = Object.entries(platforms).filter(([, v]) => v).map(([k]) => k);
    const when = pushAt ? Math.floor(new Date(pushAt).getTime() / 1000) : undefined;
    const r = await act("Mengantrikan publikasi", () => shorts.push(sel!.episode.id, ps, when));
    if (r) note = `Diantrikan: ${r.map((q) => q.platform).join(", ")} — pantau di Automation & Drip.`;
  }

  $effect(() => { projectId; refreshList(); });

  const ep = $derived(sel?.episode);
  const running = $derived(job?.job.state === "running");
  const isEngine = $derived(ep ? ep.style === "stickman" || ep.style === "isometric" : false);
  const totalWords = $derived(beats.reduce((n, b) => n + (b.vo.trim() ? b.vo.trim().split(/\s+/).length : 0), 0));
</script>

<div class="h-full flex min-h-0 text-xs">
  <!-- Episodes -->
  <aside class="w-60 shrink-0 border-r border-[#272732] flex flex-col min-h-0">
    <div class="p-3 border-b border-[#272732] flex items-center gap-2">
      <div class="font-bold text-white text-sm flex-1">Shorts Studio</div>
      <button class="p-1.5 rounded hover:bg-[#1E1E28] text-[#9CA3AF] hover:text-white" title="Brand kit, suara & koneksi agent" onclick={() => (showSettings = true)}>⚙</button>
      <button class="px-2.5 py-1 rounded-lg bg-[#8B5CF6] hover:bg-[#7C3AED] text-white font-semibold" onclick={() => (showNew = !showNew)}>+ Baru</button>
    </div>
    {#if showNew}
      <div class="p-3 space-y-2 border-b border-[#272732] bg-[#121217]">
        <input class="inp" placeholder="Judul episode" bind:value={draft.title} />
        <textarea class="inp h-20" placeholder="Cerita / pesan utama (topik)" bind:value={draft.topic}></textarea>
        <div class="grid grid-cols-2 gap-1.5">
          {#each STYLES as s}
            <button title={s.note} class="px-2 py-1.5 rounded-lg border text-left {draft.style === s.key ? 'border-[#8B5CF6] bg-[#8B5CF6]/15 text-white' : 'border-[#272732] text-[#9CA3AF] hover:text-white'}" onclick={() => (draft.style = s.key)}>{s.label}</button>
          {/each}
        </div>
        <div class="text-[10px] text-[#6B7280]">{STYLES.find((s) => s.key === draft.style)?.note}</div>
        <div class="flex gap-1.5">
          <select class="inp" bind:value={draft.lang}><option value="id">Indonesia</option><option value="en">English</option></select>
          <input class="inp w-20" type="number" min="10" max="90" bind:value={draft.duration} title="Durasi (detik)" />
        </div>
        <button class="btn-primary w-full" disabled={!draft.title || !!busy} onclick={create}>Buat episode</button>
      </div>
    {/if}
    <div class="flex-1 overflow-y-auto p-2 space-y-1">
      {#each list as e}
        <button class="w-full text-left px-2.5 py-2 rounded-xl {sel?.episode.id === e.id ? 'bg-[#8B5CF6]/15 text-white' : 'hover:bg-[#18181F] text-[#D1D5DB]'}" onclick={() => open(e.id)}>
          <div class="font-medium truncate">{e.title}</div>
          <div class="flex items-center gap-1.5 mt-0.5 text-[10px] text-[#6B7280]">
            <span class="capitalize">{e.style}</span>·<span>{STAGES[e.stage] ?? e.stage}</span>
            {#if e.job_state === "running"}<span class="text-amber-300">· berjalan</span>{/if}
          </div>
        </button>
      {:else}
        <div class="text-[#6B7280] p-3">Belum ada episode. Klik <b>+ Baru</b>, atau minta AI di panel chat.</div>
      {/each}
    </div>
  </aside>

  <!-- Episode -->
  <section class="flex-1 min-w-0 flex flex-col min-h-0">
    {#if !sel || !ep}
      <div class="m-auto text-center text-[#6B7280] max-w-sm space-y-2">
        <div class="text-white text-sm font-semibold">Pilih atau buat episode</div>
        <p>Alur: naskah → gambar (agent / engine stickman) → suara → hasil (caption, end card, mix, QA) → paket publikasi & push.</p>
      </div>
    {:else}
      <div class="px-4 pt-3 pb-2 border-b border-[#272732] space-y-2">
        <div class="flex items-center gap-2">
          <input class="bg-transparent text-white text-sm font-bold flex-1 min-w-0 focus:outline-none" value={ep.title} onchange={(e) => saveEpisode({ title: (e.target as HTMLInputElement).value })} />
          <span class="chip capitalize">{ep.style}</span>
          <span class="chip">{ep.duration}s · {ep.lang}</span>
          <span class="chip">{STAGES[sel.stage] ?? sel.stage}</span>
          <button class="btn-ghost" title="Buka folder episode" onclick={() => reveal(sel!.dir)}>📂</button>
          <button class="btn-ghost" title="Pindahkan ke trash" onclick={async () => { if (confirm(`Pindahkan "${ep.title}" ke trash?`)) { await act("Menghapus", () => shorts.del(ep.id)); sel = null; refreshList(); } }}>🗑</button>
        </div>
        <div class="flex gap-1">
          {#each TABS as t}
            <button class="px-3 py-1.5 rounded-lg {tab === t.key ? 'bg-[#18181F] text-white font-semibold' : 'text-[#9CA3AF] hover:text-white'}" onclick={() => (tab = t.key)}>{t.label}</button>
          {/each}
          <div class="flex-1"></div>
          {#each [["script", "Naskah"], ["stills", "Still"], ["final", "Final"]] as [k, l]}
            <span class="chip {ep.approvals[k as 'script'] ? 'text-emerald-300 border-emerald-700' : ''}">{ep.approvals[k as 'script'] ? "✓" : "○"} {l}</span>
          {/each}
        </div>
      </div>

      {#if busy || running || err || note}
        <div class="px-4 py-2 border-b border-[#272732] space-y-1">
          {#if busy}<div class="text-[#C4B5FD]">⏳ {busy}…</div>{/if}
          {#if running}
            <div class="text-amber-300">⏳ Job <b>{job?.job.kind}</b> berjalan…</div>
            <pre class="log">{job?.log_tail}</pre>
          {/if}
          {#if err}<div class="text-[#F87171] whitespace-pre-wrap">{err}</div>{/if}
          {#if note}<div class="text-[#34D399]">{note}</div>{/if}
        </div>
      {/if}

      <div class="flex-1 overflow-y-auto p-4 space-y-4">
        {#if tab === "script"}
          <div class="flex items-center gap-2">
            <button class="btn" disabled={!!busy} onclick={genScript}>✨ Tulis naskah dengan AI</button>
            <button class="btn" onclick={addBeat}>+ Beat</button>
            {#if dirty}<button class="btn-primary" onclick={saveBeats}>Simpan naskah</button>{/if}
            <div class="flex-1 text-right text-[#6B7280]">{beats.length} beat · {totalWords} kata · ±{(totalWords / 2).toFixed(0)} dtk bicara</div>
          </div>
          <textarea class="inp h-14" placeholder="Topik / cerita" value={ep.topic} onchange={(e) => saveEpisode({ topic: (e.target as HTMLTextAreaElement).value })}></textarea>
          <div class="space-y-2">
            {#each beats as b, i}
              <div class="card grid grid-cols-[70px_1fr_1fr] gap-2">
                <div class="space-y-1">
                  <input class="inp" bind:value={b.id} oninput={() => (dirty = true)} />
                  <input class="inp" type="number" step="0.1" bind:value={b.start} oninput={() => (dirty = true)} title="mulai (detik)" />
                  <input class="inp" type="number" step="0.1" bind:value={b.end} oninput={() => (dirty = true)} title="selesai (detik)" />
                  <button class="text-[10px] text-[#6B7280] hover:text-[#F87171]" onclick={() => { beats.splice(i, 1); dirty = true; }}>hapus</button>
                </div>
                <div class="space-y-1">
                  <span class="lbl">Voice-over</span>
                  <textarea class="inp h-16" bind:value={b.vo} oninput={() => (dirty = true)}></textarea>
                  <span class="lbl">Caption</span>
                  <input class="inp" bind:value={b.caption} oninput={() => (dirty = true)} />
                </div>
                <div class="space-y-1">
                  <span class="lbl">Gambar (brief visual)</span>
                  <textarea class="inp h-[104px]" bind:value={b.visual} oninput={() => (dirty = true)}></textarea>
                </div>
              </div>
            {/each}
          </div>
          <div class="card flex items-center gap-3">
            <div class="flex-1 text-[#D1D5DB]">Setelah naskah pas, setujui supaya gambar & suara bisa dibuat.</div>
            {#if ep.approvals.script}
              <span class="text-emerald-300">✓ Naskah disetujui</span>
              <button class="btn-ghost" onclick={() => approve("script", false)}>Batalkan</button>
            {:else}
              <button class="btn-primary" disabled={!beats.length} onclick={() => approve("script")}>✓ Setujui naskah</button>
            {/if}
          </div>

        {:else if tab === "picture"}
          {#if !ep.approvals.script}
            <div class="card text-amber-300">Setujui naskah dulu.</div>
          {:else if isEngine}
            <div class="card space-y-2">
              <div class="text-white font-semibold">Engine stick-figure ({ep.style})</div>
              <p class="text-[#9CA3AF]">AI CAStudio menulis <code>scene.json</code> dari beat, engine memeriksanya, lalu <b>Build</b> membuat suara + video dan menambahkan end card.</p>
              <div class="flex gap-2">
                <button class="btn" disabled={running} onclick={() => startJob("Membuat adegan", () => shorts.scene(ep.id))}>✨ Buat adegan (scene.json)</button>
                <button class="btn" disabled={running || !sel.paths.scene} onclick={takeStills}>Still</button>
                <button class="btn-primary" disabled={running || !sel.paths.scene} onclick={() => startJob("Build", () => shorts.build(ep.id))}>▶ Build video</button>
              </div>
              {#if sel.paths.scene_contact_sheet}<img class="rounded-lg border border-[#272732] max-h-72" src={fileUrl(sel.paths.scene_contact_sheet, bust)} alt="contact sheet" />{/if}
            </div>
          {:else}
            <div class="card space-y-2">
              <div class="text-white font-semibold">Adegan {ep.style} dibangun oleh agent</div>
              <p class="text-[#9CA3AF]">CAStudio menulis <code>AGENT_BRIEF.md</code> (beat, timing, kontrak file). Tempel prompt di bawah ke Claude Code atau Hermes. Kalau CAStudio sudah terhubung lewat MCP, agent juga bisa langsung memanggil <code>shorts_finish</code> setelah render selesai.</p>
              <div class="flex gap-2">
                <button class="btn-primary" onclick={makeBrief}>Buat brief agent</button>
                <button class="btn" onclick={() => reveal(sel!.dir)}>Buka folder</button>
                <button class="btn" onclick={reload}>Cek render/film.mp4</button>
              </div>
              {#if brief}
                <div class="bg-[#0A0A0C] border border-[#272732] rounded-lg p-2 font-mono text-[11px] text-[#C4B5FD] select-text">{brief.prompt}</div>
                <button class="btn" onclick={() => copy(brief!.prompt, "brief")}>{copied === "brief" ? "✓ Tersalin" : "Salin prompt"}</button>
              {/if}
              <div class="{sel.paths.film ? 'text-emerald-300' : 'text-[#6B7280]'}">{sel.paths.film ? "✓ render/film.mp4 ada" : "Menunggu render/film.mp4 dari agent…"}</div>
            </div>
          {/if}
          {#if sel.paths.film}
            <div class="card space-y-2">
              <div class="flex items-center gap-2"><div class="text-white font-semibold flex-1">Gambar</div><button class="btn" onclick={takeStills}>Ambil still per beat</button></div>
              <!-- svelte-ignore a11y_media_has_caption -->
              <video class="h-80 rounded-lg bg-black" controls src={fileUrl(sel.paths.film, bust)}></video>
            </div>
          {/if}
          {#if stills.length}
            <div class="card space-y-2">
              <div class="flex gap-2 overflow-x-auto">{#each stills as s}<img class="h-48 rounded border border-[#272732]" src={fileUrl(s, bust)} alt="still" />{/each}</div>
              {#if ep.approvals.stills}<span class="text-emerald-300">✓ Still disetujui</span>{:else}<button class="btn-primary" onclick={() => approve("stills")}>✓ Setujui still</button>{/if}
            </div>
          {/if}

        {:else if tab === "voice"}
          <div class="card grid grid-cols-2 gap-3">
            <div>
              <span class="lbl">Provider</span>
              <select class="inp" value={ep.voice.provider} onchange={(e) => saveEpisode({ voice: { ...ep.voice, provider: (e.target as HTMLSelectElement).value } })}>
                <option value="elevenlabs">ElevenLabs (voice ID / clone)</option>
                <option value="edge">Edge (gratis, online)</option>
                <option value="kokoro">Kokoro (offline, English)</option>
                <option value="file">Rekaman sendiri (vo/&lt;beat&gt;.wav atau vo/full.wav)</option>
                <option value="none">Tanpa suara</option>
              </select>
            </div>
            <div>
              <span class="lbl">{ep.voice.provider === "elevenlabs" ? "Voice ID" : ep.voice.provider === "edge" ? "Suara Edge (id-ID-ArdiNeural / id-ID-GadisNeural)" : "Suara"}</span>
              <input class="inp" value={ep.voice.voice} onchange={(e) => saveEpisode({ voice: { ...ep.voice, voice: (e.target as HTMLInputElement).value } })} />
            </div>
            {#if ep.voice.provider === "elevenlabs"}
              <div><span class="lbl">Model</span>
                <select class="inp" value={ep.voice.model} onchange={(e) => saveEpisode({ voice: { ...ep.voice, model: (e.target as HTMLSelectElement).value } })}>
                  <option value="eleven_multilingual_v2">multilingual v2 (natural, ±1 kredit/karakter)</option>
                  <option value="eleven_flash_v2_5">flash v2.5 (hemat, ±0,5 kredit/karakter)</option>
                  <option value="eleven_v3">v3</option>
                </select></div>
              <div><span class="lbl">Model untuk istilah Inggris (nama produk, domain)</span>
                <input class="inp" value={ep.voice.en_model} onchange={(e) => saveEpisode({ voice: { ...ep.voice, en_model: (e.target as HTMLInputElement).value } })} /></div>
            {/if}
            <div><span class="lbl">Kecepatan</span>
              <input class="inp" type="number" step="0.02" min="0.7" max="1.2" value={ep.voice.speed} onchange={(e) => saveEpisode({ voice: { ...ep.voice, speed: +(e.target as HTMLInputElement).value } })} /></div>
          </div>
          {#if isEngine}
            <div class="card text-[#9CA3AF]">Untuk stickman/isometric, suara dibuat saat <b>Build</b> (tab Gambar); timing adegan mengikuti suara.</div>
          {:else}
            <div class="flex gap-2">
              <button class="btn-primary" disabled={running || !ep.approvals.script} onclick={() => startJob("Membuat suara", () => shorts.voice(ep.id))}>🎙 Buat suara</button>
              <span class="text-[#6B7280] self-center">Baris yang tidak berubah dipakai ulang (kredit tidak terpakai dua kali).</span>
            </div>
            {#if job?.result?.lines && job.job.kind === "voice"}
              <div class="card space-y-1">
                {#each job.result.lines as l}
                  <div class="flex gap-2 {l.fits ? 'text-[#D1D5DB]' : 'text-[#F87171]'}">
                    <span class="w-10 font-mono">{l.beat}</span><span>{l.seconds.toFixed(2)} dtk / jendela {l.window.toFixed(2)} dtk</span>
                    {#if l.tempo > 1}<span class="text-amber-300">dipercepat ×{l.tempo.toFixed(2)}</span>{/if}
                    {#if !l.fits}<span>— terlalu panjang, perpendek baris atau lebarkan beat</span>{/if}
                    <button class="ml-auto text-[#9CA3AF] hover:text-white" onclick={() => startJob("Ulang baris", () => shorts.voice(ep.id, [l.beat]))}>ulang</button>
                  </div>
                {/each}
                <div class="text-[#6B7280]">Karakter terkirim: {job.result.characters_sent}</div>
              </div>
            {/if}
          {/if}

        {:else if tab === "finish"}
          <div class="card space-y-2">
            <div class="flex gap-2 items-center">
              <button class="btn-primary" disabled={running || !sel.paths.film} onclick={() => startJob("Finishing", () => shorts.finish(ep.id))}>▶ Finish (caption, end card, mix, QA)</button>
              <label class="flex items-center gap-1 text-[#9CA3AF]"><input type="checkbox" checked={ep.end_card.enabled} onchange={(e) => saveEpisode({ end_card: { ...ep.end_card, enabled: (e.target as HTMLInputElement).checked } })} /> End card</label>
              {#if !isEngine}
                <label class="flex items-center gap-1 text-[#9CA3AF]">muncul di <input class="inp w-16" type="number" step="0.1" value={ep.end_card.at} onchange={(e) => saveEpisode({ end_card: { ...ep.end_card, at: +(e.target as HTMLInputElement).value } })} /> dtk</label>
              {/if}
            </div>
            {#if !sel.paths.film}<div class="text-[#6B7280]">Butuh render/film.mp4 dulu (tab Gambar).</div>{/if}
          </div>
          {#if sel.paths.output}
            <div class="flex gap-4 items-start">
              <!-- svelte-ignore a11y_media_has_caption -->
              <video class="h-[480px] rounded-lg bg-black shrink-0" controls src={fileUrl(sel.paths.output, bust)}></video>
              <div class="space-y-2 flex-1">
                {#if qa}
                  <div class="card space-y-1">
                    <div class="font-semibold {qa.ok ? 'text-emerald-300' : 'text-[#F87171]'}">QA {qa.ok ? "LULUS" : "ADA MASALAH"}</div>
                    {#each qa.checks as c}<div class={c.ok ? "text-[#D1D5DB]" : "text-[#F87171]"}>{c.ok ? "✓" : "✗"} {c.name}: {c.detail}</div>{/each}
                  </div>
                {/if}
                {#if sel.paths.contact_sheet}<img class="rounded-lg border border-[#272732] w-full" src={fileUrl(sel.paths.contact_sheet, bust)} alt="contact sheet" />{/if}
                <div class="flex gap-2">
                  <button class="btn" onclick={() => download(sel!.paths.output, `${ep.id}.mp4`)}>⬇ Download MP4</button>
                  {#if ep.approvals.final}<span class="text-emerald-300 self-center">✓ Final disetujui</span>
                  {:else}<button class="btn-primary" onclick={() => approve("final")}>✓ Setujui final</button>{/if}
                </div>
              </div>
            </div>
          {/if}

        {:else if tab === "publish"}
          {#if !sel.paths.output}
            <div class="card text-amber-300">Selesaikan videonya dulu (tab Hasil).</div>
          {:else}
            <div class="flex gap-2">
              <button class="btn-primary" disabled={running} onclick={() => startJob("Menulis paket publikasi", () => shorts.packMake(ep.id))}>✨ {pack ? "Buat ulang" : "Buat"} judul, caption, tag & cover</button>
              {#if pack}<button class="btn" onclick={savePack}>Simpan perubahan</button>{/if}
            </div>
            {#if pack}
              <div class="flex gap-4 items-start">
                <div class="shrink-0 space-y-2">
                  {#if pack.cover}<img class="h-96 rounded-lg border border-[#272732]" src={fileUrl(pack.cover, bust)} alt="cover" />{/if}
                  <input class="inp" bind:value={pack.cover_text} placeholder="Teks cover" />
                  <label class="flex items-center gap-1 text-[#9CA3AF]">Frame detik <input class="inp w-16" type="number" step="0.5" bind:value={pack.cover_at} /></label>
                  <div class="flex gap-1">
                    <button class="btn" onclick={() => download(pack!.cover, `${ep.id}-cover.jpg`)}>⬇ Cover</button>
                    <button class="btn" onclick={() => download(sel!.paths.output, `${ep.id}.mp4`)}>⬇ Video</button>
                  </div>
                </div>
                <div class="flex-1 space-y-3 min-w-0">
                  {#each [["youtube", "YouTube Shorts"], ["tiktok", "TikTok"], ["instagram", "Instagram Reels"], ["x", "X"]] as [k, label]}
                    {@const p = pack[k as "youtube"]}
                    <div class="card space-y-1.5">
                      <div class="flex items-center gap-2"><div class="text-white font-semibold flex-1">{label}</div>
                        <button class="btn-ghost" onclick={() => copy(postText(p), k)}>{copied === k ? "✓ Tersalin" : "Salin caption"}</button></div>
                      {#if k === "youtube"}
                        <div class="flex gap-1"><input class="inp" bind:value={p.title} /><button class="btn-ghost" onclick={() => copy(p.title, "yt-title")}>{copied === "yt-title" ? "✓" : "Salin judul"}</button></div>
                      {/if}
                      <textarea class="inp h-24" bind:value={p.caption}></textarea>
                      <input class="inp" value={p.hashtags.join(" ")} onchange={(e) => (p.hashtags = (e.target as HTMLInputElement).value.split(/[\s,]+/).filter(Boolean).map((t) => t.replace(/^#/, "")))} placeholder="hashtag" />
                      {#if k === "youtube"}
                        <div class="flex gap-1"><input class="inp" value={p.tags.join(", ")} onchange={(e) => (p.tags = (e.target as HTMLInputElement).value.split(",").map((t) => t.trim()).filter(Boolean))} placeholder="tag" />
                          <button class="btn-ghost" onclick={() => copy(p.tags.join(", "), "yt-tags")}>{copied === "yt-tags" ? "✓" : "Salin tag"}</button></div>
                      {/if}
                    </div>
                  {/each}
                  <div class="card space-y-2">
                    <div class="text-white font-semibold">Push ke sosmed</div>
                    <p class="text-[#9CA3AF]">Lewat antrean publikasi CAStudio dan kanal <b>n8n_webhook</b> (Automation &amp; Drip). Flow n8n Anda yang mengunggah ke tiap platform; CAStudio mengirim caption, judul, tag, serta path video &amp; cover.</p>
                    <div class="flex gap-3 flex-wrap">
                      {#each Object.keys(platforms) as k}<label class="flex items-center gap-1 capitalize"><input type="checkbox" bind:checked={platforms[k]} /> {k}</label>{/each}
                    </div>
                    <div class="flex gap-2 items-center">
                      <input class="inp w-56" type="datetime-local" bind:value={pushAt} title="kosong = 1 menit lagi" />
                      <button class="btn-primary" disabled={!ep.approvals.final} onclick={push}>Antrikan publikasi</button>
                      {#if !ep.approvals.final}<span class="text-amber-300">Setujui final dulu.</span>{/if}
                    </div>
                  </div>
                </div>
              </div>
            {/if}
          {/if}
        {/if}
      </div>
    {/if}
  </section>

  {#if showChat}
    <ShortsChat episodeId={sel?.episode.id} onChanged={() => { refreshList(); if (sel) reload(); }} onClose={() => (showChat = false)} />
  {:else}
    <button class="w-8 shrink-0 border-l border-[#272732] text-[#9CA3AF] hover:text-white [writing-mode:vertical-rl] py-3" onclick={() => (showChat = true)}>💬 Chat AI</button>
  {/if}
</div>

{#if showSettings}
  <ShortsSettings {projectId} onClose={() => (showSettings = false)} />
{/if}

<style>
  :global(.inp) { width: 100%; background: #18181f; border: 1px solid #272732; border-radius: 0.5rem; padding: 0.4rem 0.6rem; color: #fff; }
  :global(.inp:focus) { border-color: #8b5cf6; outline: none; }
  :global(.lbl) { display: block; color: #9ca3af; font-size: 10px; margin-bottom: 2px; }
  :global(.btn) { padding: 0.4rem 0.75rem; border-radius: 0.5rem; border: 1px solid #374151; color: #d1d5db; }
  :global(.btn:hover) { background: #1f2937; }
  :global(.btn:disabled), :global(.btn-primary:disabled) { opacity: 0.45; }
  :global(.btn-primary) { padding: 0.4rem 0.9rem; border-radius: 0.5rem; background: #8b5cf6; color: #fff; font-weight: 600; }
  :global(.btn-primary:hover) { background: #7c3aed; }
  :global(.btn-ghost) { padding: 0.25rem 0.5rem; border-radius: 0.4rem; color: #9ca3af; }
  :global(.btn-ghost:hover) { background: #1e1e28; color: #fff; }
  :global(.card) { background: #121217; border: 1px solid #272732; border-radius: 0.75rem; padding: 0.75rem; }
  :global(.chip) { padding: 0.15rem 0.5rem; border: 1px solid #272732; border-radius: 999px; color: #9ca3af; font-size: 10px; }
  .log { max-height: 7rem; overflow-y: auto; font-size: 10px; color: #9ca3af; white-space: pre-wrap; background: #0a0a0c; border-radius: 0.4rem; padding: 0.4rem; }
</style>
