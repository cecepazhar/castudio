<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import {
    convertDoctor, convertProbe, convertStart, convertStatus, convertCancel, convertOpen,
    type ConvertDoctor, type ConvertJob, type ConvertOptions, type MediaInfo, type ConvertKind,
  } from "$lib/api";

  // Audio, video and image conversion and compression (ffmpeg does the work in the Rust core).
  type Cat = ConvertKind | "same";
  const CATS: { key: Cat; label: string; icon: string }[] = [
    { key: "audio", label: "Audio", icon: "🎵" },
    { key: "video", label: "Video", icon: "🎬" },
    { key: "image", label: "Gambar", icon: "🖼️" },
    { key: "same", label: "Kompres", icon: "🗜️" },
  ];
  const DEFAULT_TARGET: Record<ConvertKind, string> = { audio: "mp3", video: "mp4", image: "jpg" };
  const KIND_ICON: Record<ConvertKind, string> = { audio: "🎵", video: "🎬", image: "🖼️" };

  let doctor = $state<ConvertDoctor | null>(null);
  let files = $state<MediaInfo[]>([]);
  let cat = $state<Cat>("audio");
  let target = $state("mp3");
  let quality = $state<ConvertOptions["quality"]>("balanced");
  let maxSize = $state(0);
  let fps = $state(0);
  let abr = $state(0);
  let sr = $state(0);
  let mono = $state(false);
  let noAudio = $state(false);
  let strip = $state(false);
  let from = $state("");
  let to = $state("");
  let outDir = $state("");
  let job = $state<ConvertJob | null>(null);
  let jobFiles = $state<string[]>([]);
  let err = $state("");
  let warns = $state<string[]>([]);
  let busy = $state(false);
  let dragging = $state(false);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let unlisten: (() => void) | null = null;

  const running = $derived(job?.state === "running");
  const formats = $derived((doctor?.formats ?? []).filter((f) => f.kind === cat));
  const accepts = (f: MediaInfo) =>
    cat === "same" || (cat === "audio" ? f.kind !== "image" : cat === "video" ? f.kind === "video" : f.kind !== "audio");
  const usable = $derived(files.filter(accepts));
  const skipped = $derived(files.length - usable.length);
  const kinds = $derived(new Set(usable.map((f) => f.kind)));
  const noFiles = $derived(cat === "same" && usable.length === 0);
  const showAudio = $derived(cat === "audio" || cat === "video" || (cat === "same" && (noFiles || kinds.has("audio") || kinds.has("video"))));
  const showVideo = $derived(cat === "video" || (cat === "same" && (noFiles || kinds.has("video"))));
  const showImage = $derived(cat === "image" || (cat === "same" && (noFiles || kinds.has("image"))));
  const showTrim = $derived(cat !== "image" && showAudio);
  const gif = $derived(target === "gif");
  const canStart = $derived(!!doctor?.ok && usable.length > 0 && !busy && !running);

  function setCat(c: Cat) {
    cat = c;
    target = c === "same" ? "same" : DEFAULT_TARGET[c];
  }

  async function check() {
    err = "";
    try {
      doctor = await convertDoctor();
      if (!outDir) outDir = doctor.out_dir;
    } catch (e) { err = String(e); }
  }

  async function add(paths: string[]) {
    const fresh = paths.filter((p) => !files.some((f) => f.path === p));
    if (!fresh.length) return;
    busy = true; warns = [];
    try {
      const r = await convertProbe(fresh);
      const first = files.length === 0 && r.files.length > 0;
      files = [...files, ...r.files];
      if (first) setCat(r.files[0].kind);
      warns = r.errors;
    } catch (e) { err = String(e); }
    busy = false;
  }

  async function pick() {
    if (!doctor) return;
    const all = [...doctor.audio_exts, ...doctor.video_exts, ...doctor.image_exts];
    const sel = await openDialog({
      multiple: true,
      filters: [
        { name: "Semua media", extensions: all },
        { name: "Audio", extensions: doctor.audio_exts },
        { name: "Video", extensions: doctor.video_exts },
        { name: "Gambar", extensions: doctor.image_exts },
      ],
    });
    if (Array.isArray(sel)) await add(sel);
    else if (typeof sel === "string") await add([sel]);
  }

  async function pickDir() {
    const d = await openDialog({ directory: true, multiple: false });
    if (typeof d === "string") outDir = d;
  }

  const num = (s: string) => { const n = parseFloat(s.replace(",", ".")); return Number.isFinite(n) && n >= 0 ? n : null; };

  async function begin() {
    err = "";
    const start = num(from), end = num(to);
    if (start !== null && end !== null && end > 0 && end <= start) { err = "Waktu selesai harus lebih besar dari waktu mulai."; return; }
    const o: ConvertOptions = {
      quality, max_size: maxSize || null, fps: fps || null, audio_bitrate: abr || null, sample_rate: sr || null,
      mono, no_audio: noAudio, strip_metadata: strip, start: start || null, end: end || null,
    };
    busy = true;
    try {
      jobFiles = usable.map((f) => f.path);
      const id = await convertStart(jobFiles, target, o, outDir);
      job = await convertStatus(id);
      poll();
    } catch (e) { err = String(e); }
    busy = false;
  }

  async function poll() {
    if (timer) clearTimeout(timer);
    if (!job) return;
    try { job = await convertStatus(job.id); } catch (e) { err = String(e); return; }
    if (job.state === "running") timer = setTimeout(poll, 400);
  }

  async function stop() {
    if (job) try { await convertCancel(job.id); } catch (e) { err = String(e); }
  }

  async function openPath(path: string | null) {
    if (!path) return;
    try { await convertOpen(path); } catch (e) { err = String(e); }
  }

  function remove(path: string) { files = files.filter((f) => f.path !== path); }
  function clearAll() { files = []; job = null; jobFiles = []; warns = []; }

  const itemOf = (path: string) => { const i = jobFiles.indexOf(path); return i >= 0 ? job?.items[i] : undefined; };
  const bytes = (n: number) => n >= 1073741824 ? (n / 1073741824).toFixed(2) + " GB" : n >= 1048576 ? (n / 1048576).toFixed(1) + " MB" : Math.max(1, Math.round(n / 1024)) + " KB";
  const clock = (s: number) => { const t = Math.round(s); const m = Math.floor(t / 60); return m + ":" + String(t % 60).padStart(2, "0"); };
  const meta = (f: MediaInfo) => [bytes(f.size), f.duration > 0 ? clock(f.duration) : "", f.width ? `${f.width}×${f.height}` : ""].filter(Boolean).join(" · ");

  const summary = $derived.by(() => {
    if (!job) return null;
    const done = job.items.filter((i) => i.state === "done");
    const failed = job.items.filter((i) => i.state === "failed").length;
    const inB = done.reduce((a, i) => a + i.in_bytes, 0);
    const outB = done.reduce((a, i) => a + i.out_bytes, 0);
    return { done: done.length, failed, total: job.items.length, inB, outB, pct: inB ? Math.round((1 - outB / inB) * 100) : 0 };
  });

  onMount(async () => {
    await check();
    try {
      unlisten = await getCurrentWebview().onDragDropEvent((e) => {
        const p = e.payload;
        if (p.type === "over" || p.type === "enter") dragging = !running;
        else if (p.type === "leave") dragging = false;
        else if (p.type === "drop") { dragging = false; if (!running) add(p.paths); }
      });
    } catch { /* not inside the desktop app: adding files by the button only */ }
  });
  onDestroy(() => { if (timer) clearTimeout(timer); unlisten?.(); });
</script>

<div class="h-full flex flex-col min-h-0 text-xs bg-[#0A0A0C]">
  <header class="px-4 py-3 border-b border-[#272732] flex items-center gap-3">
    <div class="flex-1 min-w-0">
      <div class="font-bold text-white text-sm">Convert Studio</div>
      <div class="text-[#6B7280]">Ubah dan kecilkan audio, video, dan gambar. Berjalan di komputer ini lewat ffmpeg, tanpa unggah ke internet.</div>
    </div>
    {#if doctor}
      <span class="px-2 py-1 rounded-full border {doctor.ok ? 'border-emerald-700/50 text-emerald-300' : 'border-red-700/50 text-red-300'}" title={doctor.ffmpeg}>
        {doctor.ok ? doctor.version.split(" ").slice(0, 3).join(" ") : "ffmpeg tidak ditemukan"}
      </span>
    {/if}
    <button class="btn" onclick={check} title="Periksa ulang ffmpeg">↻</button>
  </header>

  {#if doctor && !doctor.ok}
    <div class="m-4 p-3 rounded-lg border border-red-700/50 bg-red-950/30 text-red-200">{doctor.hint}</div>
  {/if}
  {#if err}
    <div class="mx-4 mt-3 p-2 rounded-lg border border-red-700/50 bg-red-950/30 text-red-200 flex gap-2">
      <span class="flex-1 break-words">{err}</span><button onclick={() => (err = "")} aria-label="Tutup">✕</button>
    </div>
  {/if}

  <div class="flex-1 min-h-0 flex">
    <!-- Files -->
    <section class="flex-1 min-w-0 flex flex-col p-4 gap-3">
      <div class="flex items-center gap-2">
        <button class="btn-primary" onclick={pick} disabled={!doctor?.ok || running || busy}>＋ Tambah file</button>
        {#if files.length}
          <button class="btn" onclick={clearAll} disabled={running}>Kosongkan</button>
          <span class="text-[#6B7280]">{files.length} file</span>
        {/if}
        <div class="ml-auto">
          {#if running}
            <button class="px-4 py-1.5 rounded-lg border border-red-700/60 text-red-300 hover:bg-red-950/30" onclick={stop}>Batalkan</button>
          {:else}
            <button class="btn-primary" disabled={!canStart} onclick={begin}>
              {busy ? "Memproses…" : usable.length ? `▶ Mulai (${usable.length} file)` : "▶ Mulai"}
            </button>
          {/if}
        </div>
      </div>
      {#each warns as w}<div class="text-amber-300 break-words">⚠ {w}</div>{/each}

      <div class="flex-1 min-h-0 overflow-y-auto rounded-xl border border-dashed {dragging ? 'border-violet-400 bg-violet-950/20' : 'border-[#272732]'}">
        {#if !files.length}
          <div class="h-full flex flex-col items-center justify-center gap-2 text-[#6B7280] p-6 text-center">
            <div class="text-3xl">📥</div>
            <div class="text-sm text-[#9CA3AF]">Seret file ke sini, atau klik “Tambah file”</div>
            <div>MP3 · WAV · FLAC · M4A · OGG · MP4 · MKV · WEBM · MOV · AVI · GIF · JPG · PNG · WEBP · AVIF · dan lainnya</div>
          </div>
        {:else}
          <ul class="divide-y divide-[#1E1E28]">
            {#each files as f (f.path)}
              {@const it = itemOf(f.path)}
              <li class="px-3 py-2 flex items-center gap-3 {accepts(f) ? '' : 'opacity-40'}">
                <span class="text-base">{KIND_ICON[f.kind]}</span>
                <div class="flex-1 min-w-0">
                  <div class="text-white truncate" title={f.path}>{f.name}</div>
                  {#if it?.state === "running"}
                    <div class="mt-1 h-1.5 rounded bg-[#1E1E28] overflow-hidden"><div class="h-full bg-violet-500 transition-all" style="width:{Math.round(it.progress * 100)}%"></div></div>
                  {:else if it?.state === "done"}
                    <div class="text-emerald-300 truncate">
                      ✓ {bytes(it.in_bytes)} → {bytes(it.out_bytes)}
                      {#if it.in_bytes}<span class={it.out_bytes <= it.in_bytes ? "text-emerald-300" : "text-amber-300"}>({it.out_bytes <= it.in_bytes ? "−" : "+"}{Math.abs(Math.round((1 - it.out_bytes / it.in_bytes) * 100))}%)</span>{/if}
                      · {it.secs.toFixed(1)} dtk
                    </div>
                  {:else if it?.state === "failed"}
                    <div class="text-red-300 break-words">✕ {it.error}</div>
                  {:else if it?.state === "cancelled"}
                    <div class="text-[#9CA3AF]">Dibatalkan</div>
                  {:else if it?.state === "queued"}
                    <div class="text-[#6B7280]">Menunggu…</div>
                  {:else}
                    <div class="text-[#6B7280]">{meta(f)}{accepts(f) ? "" : " · tidak cocok dengan tab ini, dilewati"}</div>
                  {/if}
                </div>
                {#if it?.state === "done" && it.output}
                  <button class="btn" onclick={() => openPath(it.output)}>Buka</button>
                {/if}
                {#if !running}
                  <button class="text-[#6B7280] hover:text-white" onclick={() => remove(f.path)} aria-label="Hapus dari daftar">✕</button>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </div>

      {#if summary}
        <div class="p-2 rounded-lg border border-[#272732] bg-[#12121A] flex items-center gap-3">
          <div class="flex-1">
            {#if job?.state === "running"}Mengonversi {summary.done + summary.failed + 1} dari {summary.total}…
            {:else if job?.state === "cancelled"}Dibatalkan. {summary.done} selesai.
            {:else}Selesai: {summary.done} berhasil{summary.failed ? `, ${summary.failed} gagal` : ""}.{/if}
            {#if summary.done}
              <span class="text-[#9CA3AF]"> {bytes(summary.inB)} → {bytes(summary.outB)} ({summary.pct >= 0 ? "hemat " + summary.pct : "bertambah " + -summary.pct}%)</span>
            {/if}
          </div>
          {#if job}<button class="btn" onclick={() => openPath(job!.out_dir)}>Buka folder hasil</button>{/if}
        </div>
      {/if}
    </section>

    <!-- Settings -->
    <aside class="w-80 shrink-0 border-l border-[#272732] p-4 overflow-y-auto flex flex-col gap-4">
      <div>
        <div class="lbl">Ubah ke</div>
        <div class="grid grid-cols-4 gap-1">
          {#each CATS as c}
            <button class="tab {cat === c.key ? 'tab-on' : ''}" onclick={() => setCat(c.key)} disabled={running}><span class="block text-base">{c.icon}</span>{c.label}</button>
          {/each}
        </div>
      </div>

      {#if cat === "same"}
        <div class="text-[#9CA3AF] leading-relaxed">Mengecilkan ukuran tanpa mengganti jenis: MP3, JPG, WEBP, AVIF, PNG dan FLAC tetap sama; WAV menjadi MP3; video menjadi MP4; BMP dan TIFF menjadi PNG. Atur kekuatan kompresi lewat Kualitas.</div>
      {:else}
        <div class="flex flex-wrap gap-1.5">
          {#each formats as f}
            <button class="chip {target === f.key ? 'chip-on' : ''} {f.available ? '' : 'chip-na'}" disabled={!f.available || running} title={f.available ? "." + f.ext : f.reason} onclick={() => (target = f.key)}>{f.label}</button>
          {/each}
        </div>
      {/if}
      {#if skipped}<div class="text-amber-300">{skipped} file tidak cocok dengan tab ini dan akan dilewati.</div>{/if}

      <div>
        <div class="lbl">Kualitas</div>
        <div class="grid grid-cols-3 gap-1">
          {#each [["high", "Tinggi"], ["balanced", "Seimbang"], ["small", "Kecil"]] as [k, l]}
            <button class="tab {quality === k ? 'tab-on' : ''}" disabled={running} onclick={() => (quality = k as ConvertOptions["quality"])}>{l}</button>
          {/each}
        </div>
        <div class="mt-1 text-[10px] text-[#6B7280]">Tinggi = file lebih besar, Kecil = file terkecil dengan sedikit penurunan mutu.</div>
      </div>

      {#if showVideo || showImage}
        <div class="grid grid-cols-2 gap-2">
          <label><span class="lbl">Batas ukuran (px)</span>
            <select class="inp" bind:value={maxSize} disabled={running}>
              <option value={0}>Asli</option>
              {#each [3840, 1920, 1080, 720, 480, 360] as v}<option value={v}>{v}</option>{/each}
            </select>
          </label>
          {#if showVideo}
            <label><span class="lbl">FPS</span>
              <select class="inp" bind:value={fps} disabled={running}>
                <option value={0}>{gif ? "12 (GIF)" : "Asli"}</option>
                {#each [60, 30, 24, 15, 10] as v}<option value={v}>{v}</option>{/each}
              </select>
            </label>
          {/if}
        </div>
        <div class="text-[10px] text-[#6B7280] -mt-2">Video: tinggi maksimum. Gambar: sisi terpanjang. Tidak pernah memperbesar.{gif ? " GIF memakai 360 jika dikosongkan." : ""}</div>
      {/if}

      {#if showAudio && !gif}
        <div class="grid grid-cols-2 gap-2">
          <label><span class="lbl">Bitrate audio</span>
            <select class="inp" bind:value={abr} disabled={running}>
              <option value={0}>Otomatis</option>
              {#each [64, 96, 128, 192, 256, 320] as v}<option value={v}>{v} kbps</option>{/each}
            </select>
          </label>
          <label><span class="lbl">Sample rate</span>
            <select class="inp" bind:value={sr} disabled={running}>
              <option value={0}>Asli</option>
              {#each [22050, 44100, 48000] as v}<option value={v}>{v} Hz</option>{/each}
            </select>
          </label>
        </div>
        <label class="flex items-center gap-2 text-[#D1D5DB]"><input type="checkbox" bind:checked={mono} disabled={running} /> Mono (file lebih kecil)</label>
      {/if}
      {#if showVideo && !gif}
        <label class="flex items-center gap-2 text-[#D1D5DB]"><input type="checkbox" bind:checked={noAudio} disabled={running} /> Buang suara dari video</label>
      {/if}
      {#if showImage}
        <label class="flex items-center gap-2 text-[#D1D5DB]"><input type="checkbox" bind:checked={strip} disabled={running} /> Hapus metadata (EXIF, lokasi GPS)</label>
      {/if}

      {#if showTrim}
        <div>
          <div class="lbl">Potong (detik, kosongkan = utuh)</div>
          <div class="grid grid-cols-2 gap-2">
            <input class="inp" placeholder="Mulai" bind:value={from} disabled={running} inputmode="decimal" />
            <input class="inp" placeholder="Selesai" bind:value={to} disabled={running} inputmode="decimal" />
          </div>
          {#if cat === "image"}<div class="mt-1 text-[10px] text-[#6B7280]">Dari video ke gambar: diambil satu gambar pada detik “Mulai”.</div>{/if}
        </div>
      {/if}

      <div>
        <div class="lbl">Simpan hasil di</div>
        <div class="flex gap-2"><input class="inp" bind:value={outDir} disabled={running} /><button class="btn shrink-0" onclick={pickDir} disabled={running}>Pilih…</button></div>
        <div class="mt-1 text-[10px] text-[#6B7280]">File asli tidak diubah, dan hasil tidak pernah menimpa file yang sudah ada.</div>
      </div>

    </aside>
  </div>
</div>

<style>
  .lbl { display: block; margin-bottom: 4px; color: #9ca3af; }
  .inp { width: 100%; background: #18181f; border: 1px solid #272732; border-radius: 8px; padding: 6px 10px; color: #fff; outline: none; }
  .inp:focus { border-color: #8b5cf6; }
  .btn { padding: 5px 10px; border-radius: 8px; border: 1px solid #272732; background: #18181f; color: #d1d5db; }
  .btn:hover:not(:disabled) { color: #fff; background: #1e1e28; }
  .btn:disabled, .btn-primary:disabled { opacity: 0.5; cursor: not-allowed; }
  .btn-primary { padding: 5px 12px; border-radius: 8px; background: #8b5cf6; color: #fff; font-weight: 600; }
  .btn-primary:hover:not(:disabled) { background: #7c3aed; }
  .tab { padding: 6px 4px; border-radius: 8px; border: 1px solid #272732; background: #18181f; color: #9ca3af; text-align: center; }
  .tab:hover:not(:disabled) { color: #fff; }
  .tab-on { border-color: #8b5cf6; background: #2a1f4d; color: #fff; }
  .chip { padding: 4px 10px; border-radius: 999px; border: 1px solid #272732; background: #18181f; color: #d1d5db; }
  .chip:hover:not(:disabled) { color: #fff; border-color: #4b4b60; }
  .chip:disabled { opacity: 0.5; cursor: not-allowed; }
  .chip-na { opacity: 0.35 !important; text-decoration: line-through; }
  .chip-on { border-color: #8b5cf6; background: #2a1f4d; color: #fff; }
</style>
