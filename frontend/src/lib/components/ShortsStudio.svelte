<script lang="ts">
  import { call } from "$lib/api";
  import { onDestroy } from "svelte";
  import { save as saveDialog } from "@tauri-apps/plugin-dialog";
  import {
    shorts, fileUrl, exportFile, reveal, readText, postText, PLATFORMS,
    type EpisodeSummary, type EpisodeView, type Beat, type JobView, type PublishPack, type Style, type StyleInfo,
  } from "$lib/shorts";
  import { ebookChapters, type Document as Doc } from "$lib/api";
  import ShortsChat from "./ShortsChat.svelte";
  import ShortsSettings from "./ShortsSettings.svelte";
  import { projectStore } from "$lib/stores/projectStore.svelte";

  let { projectId }: { projectId?: string } = $props();

  type StyleOption = { key: Style; label: string; note: string; mode: "engine" | "agent"; preview: string | null };
  // Used until the list arrives (and when the backend cannot scan CALakon): the four built-in looks.
  const BUILTIN_STYLES: StyleOption[] = [
    { key: "papercraft", label: "Papercraft", note: "Diorama kertas 3D — adegan dibangun agent (Claude Code / Hermes)", mode: "agent", preview: null },
    { key: "pixelcore", label: "Pixelcore", note: "Pixel art berlapis & bercahaya — adegan dibangun agent", mode: "agent", preview: null },
    { key: "stickman", label: "Stickman", note: "Kartun stickman — otomatis penuh di CAStudio", mode: "engine", preview: null },
    { key: "isometric", label: "Isometric", note: "Diorama isometrik + stickman — otomatis penuh", mode: "engine", preview: null },
  ];
  // The looks come from the backend: the built-in ones plus every installed CALakon style (scanned from calakon.json).
  let STYLES = $state<StyleOption[]>(BUILTIN_STYLES);
  const fromInfo = (i: StyleInfo): StyleOption => ({ key: i.key, label: (i.name.id || i.id).replace(/\s*\([^)]*\)/, ""), note: (i.description.id || i.description.en) + (i.source === "calakon" ? " (CALakon)" : ""), mode: i.mode, preview: i.preview });
  async function loadStyles() {
    try { const v = await shorts.styles(); if (v.length) STYLES = v.map(fromInfo); } catch { /* keep the built-in list */ }
  }
  const STAGES: Record<string, string> = {
    brief: "Brief", "script-review": "Review naskah", building: "Produksi", "picture-ready": "Gambar siap",
    review: "Review akhir", approved: "Disetujui",
  };
  const TABS = [
    { key: "script", label: "Naskah" },
    { key: "picture", label: "Gambar" },
    { key: "voice", label: "Suara" },
    { key: "finish", label: "Hasil" },
    { key: "publish", label: "Publikasi" },
  ] as const;
  type Tab = (typeof TABS)[number]["key"];
  type Next = { tab: Tab; text: string; label?: string; run?: () => unknown };

  let list = $state<EpisodeSummary[]>([]);
  let sel = $state<EpisodeView | null>(null);
  let tab = $state<Tab>("script");
  let job = $state<JobView | null>(null);
  let busy = $state("");
  let err = $state("");
  let note = $state("");
  let showNew = $state(false);
  let showSettings = $state(false);
  // On a narrow window the chat starts folded so the episode itself keeps room; it opens from the side tab.
  let showChat = $state(typeof window === "undefined" || window.innerWidth >= 1280);
  let bust = $state(Date.now());
  let draft = $state({ title: "", topic: "", style: "papercraft" as Style, lang: "id", duration: 39 });
  let beats = $state<Beat[]>([]);
  let dirty = $state(false);
  let brief = $state<{ prompt: string; brief_path: string } | null>(null);
  let stills = $state<string[]>([]);
  let qa = $state<any>(null);
  let pack = $state<PublishPack | null>(null);
  let platforms = $state<Record<string, boolean>>({ youtube: true, tiktok: true, instagram: true, facebook: false, threads: false, x: false });
  let pushAt = $state("");
  let copied = $state("");
  let timer: ReturnType<typeof setInterval> | null = null;

  // All episodes, filtered here: an episode the chat made outside a project must not vanish from view.
  let scope = $state<"all" | "project" | "none">("all");
  const projectName = (pid: string | null) => (pid ? projectStore.projects.find((p) => p.id === pid)?.title ?? "proyek lain" : "");
  const shown = $derived(list.filter((e) => scope === "all" || (scope === "project" ? e.project_id === projectId : !e.project_id)));

  async function refreshList() {
    try { list = await shorts.list(); } catch (e) { err = String(e); }
  }

  let suggesting = $state(false);
  async function suggestDraft() {
    suggesting = true; err = "";
    try {
      const s = await shorts.suggest(draft.topic.trim() || draft.title.trim(), projectId);
      draft = { title: s.title, topic: s.topic, style: s.style, lang: s.lang, duration: Math.round(s.duration) };
    } catch (e) { err = String(e); } finally { suggesting = false; }
  }

  // E-book chapters of the open project: an episode can be made from them, and the script is then written from their text.
  let chapters = $state<Doc[]>([]);
  let picked = $state<string[]>([]);
  let showChapters = $state(false);
  async function toggleChapters() {
    showChapters = !showChapters;
    if (showChapters && projectId) {
      try { chapters = await ebookChapters(projectId); } catch (e) { err = String(e); }
    }
    if (!showChapters) picked = [];
  }
  const togglePick = (id: string) => (picked = picked.includes(id) ? picked.filter((x) => x !== id) : [...picked, id]);

  async function open(id: string) {
    if (dirty && sel && sel.episode.id !== id && !confirm("Naskah episode ini belum disimpan. Buang perubahan?")) return;
    err = ""; note = ""; brief = null; stills = []; qa = null; pack = null; job = null;
    if (timer) { clearInterval(timer); timer = null; }
    try {
      sel = await shorts.get(id);
      beats = structuredClone($state.snapshot(sel.episode.beats));
      dirty = false;
      bust = Date.now();
      await loadSide();
      job = await shorts.job(id);
      if (job.job.state === "running") poll();
      tab = next?.tab ?? "script";
    } catch (e) { err = String(e); }
  }

  /** Go to the step that needs doing now, with a short note on what just happened. */
  function advance(done?: string) {
    if (done) note = done; // the banner says what comes next
    if (next) tab = next.tab;
  }

  async function goTab(t: Tab) {
    if (t === tab) return;
    if (tab === "script" && dirty) await saveBeats();
    tab = t;
  }

  async function loadSide() {
    if (!sel) return;
    if (sel.paths.qa_report) { try { qa = JSON.parse(await readText(sel.paths.qa_report)); } catch { qa = null; } }
    try { pack = fillPack(await shorts.packGet(sel.episode.id)); } catch { pack = null; }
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
        await reload();
        if (job.job.state === "failed") { err = job.job.message || `${JOB_LABEL[job.job.kind] ?? job.job.kind} gagal — lihat log.`; return; }
        const label = JOB_LABEL[job.job.kind] ?? job.job.kind;
        // A voice line that does not fit its beat needs the user's eye on the Suara tab before moving on.
        if (job.job.kind === "voice" && job.result?.all_fit === false) {
          tab = "voice";
          err = "Ada baris suara yang terlalu panjang untuk beat-nya. Perpendek baris atau lebarkan beat, lalu klik ulang.";
          return;
        }
        advance(`✓ ${label} selesai.`);
      }
    }, 1500);
  }
  onDestroy(() => timer && clearInterval(timer));
  const JOB_LABEL: Record<string, string> = { scene: "Adegan", voice: "Suara", build: "Build video", finish: "Finishing", "publish-pack": "Paket publikasi" };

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

  async function createFromChapters() {
    const ids = chapters.filter((c) => picked.includes(c.id)).map((c) => c.id);
    const v = await act("Membuat episode dari bab", () => shorts.fromDocuments(ids, { style: draft.style, lang: draft.lang, duration: draft.duration }));
    if (v) { showNew = false; showChapters = false; picked = []; await refreshList(); await open(v.episode.id); }
  }

  async function saveBeats() {
    if (!sel) return;
    const had = sel.episode.approvals.script;
    const v = await act("Menyimpan naskah", () => shorts.update(sel!.episode.id, { beats: $state.snapshot(beats) as Beat[] }));
    if (v) { sel = v; dirty = false; note = had && !v.episode.approvals.script ? "Naskah disimpan. Karena naskah berubah, setujui lagi sebelum lanjut." : "Naskah disimpan."; }
  }

  async function genScript() {
    if (!sel) return;
    if (beats.length && !confirm("AI akan menulis ulang semua beat dan persetujuan naskah dibatalkan. Lanjut?")) return;
    const v = await act("AI menulis naskah", () => shorts.script(sel!.episode.id));
    if (v) { sel = v; beats = structuredClone($state.snapshot(v.episode.beats)); dirty = false; }
  }

  async function approve(stage: string, value = true) {
    if (!sel) return;
    if (stage === "script" && dirty) await saveBeats();
    if (stage === "script" && dirty) return; // save failed: the error is already shown
    const v = await act("Menyimpan persetujuan", () => shorts.approve(sel!.episode.id, stage, value));
    if (!v) return;
    sel = v;
    await refreshList();
    if (!value) { note = "Persetujuan dibatalkan."; return; }
    advance(stage === "script" ? "✓ Naskah disetujui." : stage === "stills" ? "✓ Still disetujui." : "✓ Final disetujui.");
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
    if (b) { brief = b; await reload(); tab = "picture"; note = "Brief siap. Salin prompt di bawah ke Claude Code atau Hermes."; }
  }

  async function checkFilm() {
    await reload();
    if (sel?.paths.film) advance("✓ render/film.mp4 ditemukan.");
    else note = "render/film.mp4 belum ada. Agent masih bekerja?";
  }

  async function takeStills() {
    if (!sel) return;
    const s = await act("Mengambil still", () => shorts.stills(sel!.episode.id));
    if (s) { stills = s; bust = Date.now(); }
  }

  // packs made before Facebook/Threads and descriptions existed get empty fields, so the form can bind to them
  function fillPack(p: PublishPack | null): PublishPack | null {
    if (!p) return p;
    for (const [k] of PLATFORMS) {
      const x = ((p as any)[k] ??= { title: "", description: "", caption: "", hashtags: [], tags: [] });
      x.title ??= ""; x.description ??= ""; x.caption ??= ""; x.hashtags ??= []; x.tags ??= [];
    }
    return p;
  }

  async function copy(text: string, key: string) {
    await navigator.clipboard.writeText(text);
    copied = key; setTimeout(() => (copied = ""), 1500);
  }

  // Share: the system share sheet when the webview has one (Android), else copy the text and show the files.
  async function share(k: string) {
    if (!sel) return;
    try {
      const r = await call<{ text: string; label: string }>("shorts_share_text", { id: sel.episode.id, platform: k });
      const nav = navigator as Navigator & { share?: (d: ShareData) => Promise<void> };
      if (nav.share) {
        try { await nav.share({ title: r.label, text: r.text }); return; } catch { /* cancelled or unsupported: fall back */ }
      }
      await navigator.clipboard.writeText(r.text);
      copied = `share-${k}`; setTimeout(() => (copied = ""), 2000);
      note = `Teks ${r.label} tersalin. Unggah video dari folder yang terbuka.`;
      reveal(sel.paths.output ?? sel.dir);
    } catch (e) { err = String(e); }
  }

  async function shareZip() {
    if (!sel) return;
    const r = await act("Membuat ZIP share", () => call<{ zip: string }>("shorts_share_zip", { id: sel!.episode.id }));
    if (r) await download(r.zip, `${sel.episode.id}-share.zip`);
  }

  async function reformat(format: string) {
    if (!sel) return;
    const r = await act(`Membuat versi ${format}`, () => call<{ output: string }>("shorts_reformat", { id: sel!.episode.id, format }));
    if (r) { note = `Versi ${format} siap: ${r.output}`; await reload(); }
  }

  async function download(src: string | undefined | null, name: string) {
    if (!src) return;
    let dest: string | null;
    try {
      dest = await saveDialog({ defaultPath: name });
    } catch (e) {
      err = `Dialog simpan gagal: ${e}`;
      return;
    }
    if (!dest) return;
    // act() swallows errors (sets `err`), so success must be checked explicitly,
    // otherwise a failed export would still report "Tersimpan".
    let ok = false;
    await act("Menyimpan file", async () => { await exportFile(src, dest!); ok = true; });
    if (ok) note = `Tersimpan: ${dest}`;
  }

  async function savePack() {
    if (!sel || !pack) return;
    const p = await act("Menyimpan paket publikasi", () => shorts.packSave(sel!.episode.id, $state.snapshot(pack) as PublishPack));
    if (p) { pack = fillPack(p); bust = Date.now(); note = "Paket publikasi disimpan."; }
  }

  async function push() {
    if (!sel) return;
    const ps = Object.entries(platforms).filter(([, v]) => v).map(([k]) => k);
    const when = pushAt ? Math.floor(new Date(pushAt).getTime() / 1000) : undefined;
    const r = await act("Mengantrikan publikasi", () => shorts.push(sel!.episode.id, ps, when));
    if (r) note = `Diantrikan: ${r.map((q) => q.platform).join(", ")} — pantau di Automation & Drip.`;
  }

  $effect(() => { refreshList(); loadStyles(); });

  const ep = $derived(sel?.episode);
  const running = $derived(job?.job.state === "running");
  const isEngine = $derived(ep ? (STYLES.find((s) => s.key === ep.style)?.mode ?? (ep.style === "stickman" || ep.style === "isometric" ? "engine" : "agent")) === "engine" : false);
  const voiceDone = $derived(!!sel && (isEngine ? !!sel.paths.film : sel.voice.done));
  const pictureDone = $derived(!!sel?.paths.film);
  function stepDone(t: Tab): boolean {
    if (!sel || !ep) return false;
    return t === "script" ? ep.approvals.script : t === "picture" ? pictureDone : t === "voice" ? voiceDone : t === "finish" ? ep.approvals.final : !!pack;
  }
  function stepLock(t: Tab): string {
    if (!sel || !ep) return "";
    if ((t === "picture" || t === "voice") && !ep.approvals.script) return "Setujui naskah dulu";
    if (t === "finish" && !sel.paths.film) return "Butuh gambar (render/film.mp4) dulu";
    if (t === "publish" && !sel.paths.output) return "Selesaikan video dulu";
    return "";
  }

  // The one thing to do now. Drives the banner, auto-advance after approvals and finished jobs, and the tab an episode opens on.
  const next: Next | null = $derived.by(() => {
    if (!sel || !ep) return null;
    const id = ep.id;
    if (!ep.beats.length) return { tab: "script", text: "Tulis naskah: biarkan AI menulis, atau tambah beat sendiri.", label: "✨ Tulis naskah dengan AI", run: genScript };
    if (!ep.approvals.script) return { tab: "script", text: "Periksa naskah, ubah bila perlu, lalu setujui.", label: "✓ Setujui naskah", run: () => approve("script") };
    if (isEngine) {
      if (!sel.paths.scene) return { tab: "picture", text: "Biarkan AI menyusun adegan stickman dari naskah.", label: "✨ Buat adegan", run: () => startJob("Membuat adegan", () => shorts.scene(id)) };
      if (!sel.paths.film) return { tab: "picture", text: "Adegan siap. Build membuat suara + video sekaligus.", label: "▶ Build video", run: () => startJob("Build", () => shorts.build(id)) };
    } else {
      if (!sel.paths.film && !sel.paths.agent_brief) return { tab: "picture", text: "Buat brief, lalu tempel prompt-nya ke Claude Code atau Hermes untuk membangun adegan.", label: "Buat brief agent", run: makeBrief };
      if (!sel.voice.done) return { tab: "voice", text: sel.paths.film ? "Gambar siap. Sekarang buat suara." : "Sambil agent membangun gambar, buat suaranya.", label: "🎙 Buat suara", run: () => startJob("Membuat suara", () => shorts.voice(id)) };
      if (!sel.paths.film) return { tab: "picture", text: "Suara siap. Menunggu agent menaruh render/film.mp4.", label: "Cek lagi", run: checkFilm };
    }
    if (!sel.paths.output) return { tab: "finish", text: "Gabungkan gambar, suara, caption & end card lalu cek kualitas.", label: "▶ Finish", run: () => startJob("Finishing", () => shorts.finish(id)) };
    if (!ep.approvals.final) return { tab: "finish", text: "Tonton hasilnya. Kalau sudah pas, setujui final.", label: "✓ Setujui final", run: () => approve("final") };
    if (!pack) return { tab: "publish", text: "Buat judul, caption, tag & cover untuk tiap platform.", label: "✨ Buat paket publikasi", run: () => startJob("Menulis paket publikasi", () => shorts.packMake(id)) };
    return { tab: "publish", text: "Siap terbit: salin caption & unduh file, atau antrikan push ke sosmed." };
  });

  const totalWords = $derived(beats.reduce((n, b) => n + (b.vo.trim() ? b.vo.trim().split(/\s+/).length : 0), 0));
</script>

<div class="h-full flex min-h-0 text-xs">
  <!-- Episodes -->
  <aside class="w-52 xl:w-60 shrink-0 border-r border-[#272732] flex flex-col min-h-0">
    <div class="p-3 border-b border-[#272732] flex items-center gap-2">
      <div class="font-bold text-white text-sm flex-1">Shorts Studio</div>
      <button class="p-1.5 rounded hover:bg-[#1E1E28] text-[#9CA3AF] hover:text-white" title="Brand kit, suara & koneksi agent" onclick={() => (showSettings = true)}>⚙</button>
      <button class="px-2.5 py-1 rounded-lg bg-[#8B5CF6] hover:bg-[#7C3AED] text-white font-semibold" onclick={() => (showNew = !showNew)}>+ Baru</button>
    </div>
    {#if showNew}
      <div class="p-3 space-y-2 border-b border-[#272732] bg-[#121217]">
        <textarea class="inp h-20" placeholder="Ide singkat, mis. 'kenapa suara hujan bikin fokus'" bind:value={draft.topic}></textarea>
        <button class="btn w-full" disabled={suggesting} onclick={suggestDraft} title="AI mengisi judul, topik, gaya, bahasa & durasi dari ide di atas, memakai Project Bible proyek aktif">
          {suggesting ? "⏳ AI mengisi…" : "✨ Isi semua dengan AI"}
        </button>
        <button class="btn w-full" disabled={!projectId} onclick={toggleChapters} title={projectId ? "Buat short dari isi bab E-Book proyek ini; naskah ditulis dari teks bab" : "Buka sebuah proyek dulu"}>
          📖 {showChapters ? "Tutup daftar bab" : "Dari bab E-Book"}
        </button>
        {#if showChapters}
          <div class="max-h-36 overflow-y-auto rounded-lg border border-[#272732] divide-y divide-[#272732]">
            {#each chapters as c}
              <label class="flex items-start gap-2 px-2 py-1.5 cursor-pointer hover:bg-[#18181F]">
                <input type="checkbox" class="mt-0.5" checked={picked.includes(c.id)} onchange={() => togglePick(c.id)} />
                <span class="flex-1 min-w-0"><span class="block truncate text-[#D1D5DB]">{c.title}</span><span class="text-[10px] text-[#6B7280]">{c.word_count} kata</span></span>
              </label>
            {:else}
              <div class="p-2 text-[#6B7280]">Proyek ini belum punya bab E-Book.</div>
            {/each}
          </div>
        {/if}
        {#if !picked.length}<input class="inp" placeholder="Judul episode" bind:value={draft.title} />{/if}
        <div class="grid grid-cols-2 gap-1.5">
          {#each STYLES as s}
            <button title={s.note} class="px-2 py-1.5 rounded-lg border text-left {draft.style === s.key ? 'border-[#8B5CF6] bg-[#8B5CF6]/15 text-white' : 'border-[#272732] text-[#9CA3AF] hover:text-white'}" onclick={() => (draft.style = s.key)}>{#if s.preview}<img class="w-5 h-8 object-cover rounded inline-block mr-1.5 align-middle" src={fileUrl(s.preview)} alt="" />{/if}{s.label}</button>
          {/each}
        </div>
        <div class="text-[10px] text-[#6B7280]">{STYLES.find((s) => s.key === draft.style)?.note}</div>
        <div class="flex gap-1.5">
          <select class="inp" bind:value={draft.lang}><option value="id">Indonesia</option><option value="en">English</option></select>
          <input class="inp w-20" type="number" min="10" max="90" bind:value={draft.duration} title="Durasi (detik)" />
        </div>
        {#if picked.length}
          <button class="btn-primary w-full" disabled={!!busy} onclick={createFromChapters}>Buat dari {picked.length} bab</button>
        {:else}
          <button class="btn-primary w-full" disabled={!draft.title || !!busy} onclick={create}>Buat episode</button>
        {/if}
      </div>
    {/if}
    <div class="px-2 pt-2 flex gap-1 text-[10px]">
      {#each [["all", "Semua"], ["project", "Proyek ini"], ["none", "Tanpa proyek"]] as [k, l]}
        <button class="px-2 py-0.5 rounded-full {scope === k ? 'bg-[#8B5CF6]/20 text-white' : 'text-[#6B7280] hover:text-white'}" disabled={k === "project" && !projectId} onclick={() => (scope = k as typeof scope)}>{l}</button>
      {/each}
    </div>
    <div class="flex-1 overflow-y-auto p-2 space-y-1">
      {#each shown as e}
        <button class="w-full text-left px-2.5 py-2 rounded-xl {sel?.episode.id === e.id ? 'bg-[#8B5CF6]/15 text-white' : 'hover:bg-[#18181F] text-[#D1D5DB]'}" onclick={() => open(e.id)}>
          <div class="font-medium truncate">{e.title}</div>
          <div class="flex items-center gap-1.5 mt-0.5 text-[10px] text-[#6B7280]">
            <span class="capitalize">{e.style}</span>·<span>{STAGES[e.stage] ?? e.stage}</span>
            {#if scope === "all" && e.project_id && e.project_id !== projectId}<span class="truncate">· {projectName(e.project_id)}</span>{/if}
            {#if e.job_state === "running"}<span class="text-amber-300">· berjalan</span>{/if}
          </div>
        </button>
      {:else}
        <div class="text-[#6B7280] p-3">{list.length ? "Tidak ada episode di filter ini." : ""} {list.length ? "" : "Belum ada episode."} Klik <b>+ Baru</b>, atau minta AI di panel chat.</div>
      {/each}
    </div>
  </aside>

  <!-- Episode -->
  <section class="flex-1 min-w-[380px] flex flex-col min-h-0">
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
          {#each TABS as t, i}
            {@const done = stepDone(t.key)}
            {@const lock = stepLock(t.key)}
            {#if i}<span class="self-center text-[#374151]">›</span>{/if}
            <button
              title={lock || (done ? "Selesai" : "")}
              class="px-2.5 py-1.5 rounded-lg flex items-center gap-1.5 {tab === t.key ? 'bg-[#18181F] text-white font-semibold ring-1 ring-[#8B5CF6]/60' : lock ? 'text-[#4B5563] hover:text-[#9CA3AF]' : 'text-[#9CA3AF] hover:text-white'}"
              onclick={() => goTab(t.key)}
            >
              <span class="w-4 h-4 rounded-full grid place-items-center text-[9px] {done ? 'bg-emerald-500/20 text-emerald-300' : next?.tab === t.key ? 'bg-[#8B5CF6] text-white' : 'border border-[#374151]'}">{done ? "✓" : lock ? "🔒" : i + 1}</span>
              {t.label}
            </button>
          {/each}
        </div>
      </div>

      {#if next && !running && !busy}
        <div class="mx-4 mt-3 px-3 py-2 rounded-xl border border-[#8B5CF6]/40 bg-[#8B5CF6]/10 flex items-center gap-3">
          <span class="text-[10px] uppercase tracking-wide text-[#A78BFA] font-semibold shrink-0">Langkah berikutnya</span>
          <span class="flex-1 text-[#E5E7EB]">{next.text}</span>
          {#if next.tab !== tab}<button class="btn-ghost shrink-0" onclick={() => goTab(next!.tab)}>Buka tab {TABS.find((t) => t.key === next!.tab)?.label} →</button>{/if}
          {#if next.run}<button class="btn-primary shrink-0" onclick={async () => { await goTab(next!.tab); next!.run!(); }}>{next.label}</button>{/if}
        </div>
      {/if}

      {#if busy || running || err || note}
        <div class="px-4 py-2 border-b border-[#272732] space-y-1">
          {#if busy}<div class="text-[#C4B5FD]">⏳ {busy}…</div>{/if}
          {#if running}
            <div class="text-amber-300">⏳ Job <b>{job?.job.kind}</b> berjalan…</div>
            <pre class="log">{job?.log_tail}</pre>
          {/if}
          {#if err}<div class="text-[#F87171] whitespace-pre-wrap">{err}</div>{/if}
          {#if note}<div class="text-[#34D399] flex gap-2"><span class="flex-1">{note}</span><button class="text-[#6B7280] hover:text-white" onclick={() => (note = "")}>✕</button></div>{/if}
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
          {#if ep.sources?.length}
            <div class="text-[10px] text-[#6B7280]">📖 Sumber: {ep.sources.map((s) => s.title).join(" · ")} — "Tulis naskah dengan AI" memakai teks bab saat ini.</div>
          {/if}
          <div class="space-y-2">
            {#each beats as b, i}
              <div class="card grid grid-cols-[88px_1fr_1fr] gap-2">
                <div class="space-y-1">
                  <input class="inp" bind:value={b.id} oninput={() => (dirty = true)} />
                  <label class="num" title="mulai (detik)"><span>mulai</span><input class="inp" type="number" step="0.1" min="0" bind:value={b.start} oninput={() => (dirty = true)} /></label>
                  <label class="num" title="selesai (detik)"><span>selesai</span><input class="inp" type="number" step="0.1" min="0" bind:value={b.end} oninput={() => (dirty = true)} /></label>
                  <button class="text-[10px] text-[#6B7280] hover:text-[#F87171]" onclick={() => { if (confirm(`Hapus beat ${b.id}?`)) { beats.splice(i, 1); dirty = true; } }}>hapus</button>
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
            {#if ep.approvals.script && !dirty}
              <div class="flex-1 text-emerald-300">✓ Naskah disetujui. Mengubah beat akan membatalkan persetujuan.</div>
              <button class="btn-ghost" onclick={() => approve("script", false)}>Batalkan persetujuan</button>
              <button class="btn-primary" onclick={() => goTab("picture")}>Lanjut ke Gambar →</button>
            {:else}
              <div class="flex-1 text-[#D1D5DB]">{dirty ? "Ada perubahan belum disimpan. Setujui akan menyimpan sekaligus." : "Setelah naskah pas, setujui supaya gambar & suara bisa dibuat."}</div>
              <button class="btn-primary" disabled={!beats.length || !!busy} onclick={() => approve("script")}>✓ Setujui &amp; lanjut</button>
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
                <button class="btn" onclick={checkFilm}>Cek render/film.mp4</button>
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
              <div class="flex items-center gap-2">
                <span class="flex-1 text-[#6B7280]">Opsional: cek tiap beat sebelum lanjut.</span>
                {#if ep.approvals.stills}<span class="text-emerald-300">✓ Still disetujui</span>{:else}<button class="btn-primary" onclick={() => approve("stills")}>✓ Setujui still &amp; lanjut</button>{/if}
              </div>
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
              <button class="btn-primary" disabled={running || !ep.approvals.script} onclick={() => startJob("Membuat suara", () => shorts.voice(ep.id))}>🎙 {sel.voice.ready ? "Buat ulang suara" : "Buat suara"}</button>
              <span class="self-center {sel.voice.done ? 'text-emerald-300' : 'text-[#6B7280]'}">{sel.voice.lines ? `${sel.voice.ready}/${sel.voice.lines} baris siap. ` : ""}Baris yang tidak berubah dipakai ulang (kredit tidak terpakai dua kali).</span>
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
                  {#if ep.approvals.final}<span class="text-emerald-300 self-center">✓ Final disetujui</span><button class="btn-primary" onclick={() => goTab("publish")}>Lanjut ke Publikasi →</button>
                  {:else}<button class="btn-primary" onclick={() => approve("final")}>✓ Setujui final &amp; lanjut</button>{/if}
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
                  <div class="flex gap-1 flex-wrap">
                    <button class="btn" onclick={() => download(pack!.cover, `${ep.id}-cover.jpg`)}>⬇ Cover</button>
                    <button class="btn" onclick={() => download(sel!.paths.output, `${ep.id}.mp4`)}>⬇ Video</button>
                    <button class="btn-primary" onclick={shareZip} title="Video, cover, publish.md dan teks per platform dalam satu ZIP">⬇ ZIP share</button>
                  </div>
                  <div class="text-[#9CA3AF]">Bentuk lain untuk YouTube/Facebook/feed:</div>
                  <div class="flex gap-1">
                    {#each ["16:9", "1:1", "4:5"] as f}<button class="btn" disabled={running} onclick={() => reformat(f)}>{f}</button>{/each}
                  </div>
                </div>
                <div class="flex-1 space-y-3 min-w-0">
                  {#each PLATFORMS as [k, label]}
                    {@const p = pack[k as "youtube"]}
                    <div class="card space-y-1.5">
                      <div class="flex items-center gap-2"><div class="text-white font-semibold flex-1">{label}</div>
                        <button class="btn-ghost" onclick={() => copy(postText(p), k)}>{copied === k ? "✓ Tersalin" : "Salin teks"}</button>
                        <button class="btn-ghost" onclick={() => share(k)} title="Bagikan (atau salin + buka folder)">{copied === `share-${k}` ? "✓ Siap ditempel" : "Bagikan"}</button></div>
                      {#if k === "youtube" || k === "facebook"}
                        <div class="flex gap-1"><input class="inp" bind:value={p.title} placeholder="Judul" /><button class="btn-ghost" onclick={() => copy(p.title, `${k}-title`)}>{copied === `${k}-title` ? "✓" : "Salin judul"}</button></div>
                        <div class="flex gap-1 items-start"><textarea class="inp h-24" bind:value={p.description} placeholder="Deskripsi (di bawah video)"></textarea><button class="btn-ghost" onclick={() => copy(p.description, `${k}-desc`)}>{copied === `${k}-desc` ? "✓" : "Salin deskripsi"}</button></div>
                      {/if}
                      <textarea class="inp {k === 'youtube' || k === 'facebook' ? 'h-14' : 'h-24'}" bind:value={p.caption} placeholder={k === "youtube" || k === "facebook" ? "Caption singkat" : "Caption"}></textarea>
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
    <ShortsChat episodeId={sel?.episode.id} {projectId} onChanged={(id) => { refreshList(); if (id && id !== sel?.episode.id) open(id); else if (sel) reload(); }} onClose={() => (showChat = false)} />
  {:else}
    <button class="w-8 shrink-0 border-l border-[#272732] text-[#9CA3AF] hover:text-white [writing-mode:vertical-rl] py-3" onclick={() => (showChat = true)}>💬 Chat AI</button>
  {/if}
</div>

{#if showSettings}
  <ShortsSettings {projectId} onClose={() => (showSettings = false)} />
{/if}

<style>
  .num { display: flex; flex-direction: column; }
  .num span { font-size: 9px; color: #6b7280; }
  .num input { padding-right: 0.3rem; font-variant-numeric: tabular-nums; }
  .num input::-webkit-inner-spin-button { opacity: 0.4; }
  .log { max-height: 7rem; overflow-y: auto; font-size: 10px; color: #9ca3af; white-space: pre-wrap; background: #0a0a0c; border-radius: 0.4rem; padding: 0.4rem; }
</style>
