<script lang="ts">
  import { onDestroy } from "svelte";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { call, convertOpen } from "$lib/api";

  // Media that changes family: pictures → video, picture + sound → video, sound → waveform video, video → pictures.
  type Mode = "slideshow" | "still" | "waveform" | "frames";
  const MODES: { key: Mode; icon: string; label: string; note: string }[] = [
    { key: "slideshow", icon: "🖼️→🎬", label: "Slideshow", note: "Beberapa gambar jadi video, bisa dengan musik" },
    { key: "still", icon: "🖼️+🎵", label: "Gambar + audio", note: "Satu gambar dengan audio (podcast, unggah musik)" },
    { key: "waveform", icon: "🎵→〰️", label: "Waveform", note: "Audio jadi video dengan gelombang suara" },
    { key: "frames", icon: "🎬→🖼️", label: "Video → gambar", note: "Ambil gambar dari video setiap N detik" },
  ];
  const SIZES = [
    { v: "1920x1080", l: "16:9 (1920×1080)" },
    { v: "1080x1920", l: "9:16 vertikal (1080×1920)" },
    { v: "1080x1080", l: "1:1 persegi (1080×1080)" },
    { v: "1280x720", l: "720p (1280×720)" },
  ];
  const IMG = ["jpg", "jpeg", "png", "webp", "avif", "bmp", "tif", "tiff"];
  const AUD = ["mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma", "aiff"];
  const VID = ["mp4", "mkv", "webm", "mov", "avi", "wmv", "m4v", "gif", "ts"];

  let mode = $state<Mode>("slideshow");
  let images = $state<string[]>([]);
  let audio = $state("");
  let video = $state("");
  let size = $state("1920x1080");
  let seconds = $state(3);
  let fitToAudio = $state(false);
  let transition = $state(0.5);
  let fit = $state<"contain" | "cover">("contain");
  let color = $state("#8b5cf6");
  let background = $state("#000000");
  let format = $state<"png" | "jpg">("png");
  let outDir = $state("");
  let job = $state<any>(null);
  let err = $state("");
  let timer: ReturnType<typeof setTimeout> | undefined;

  const name = (p: string) => p.split(/[\\/]/).pop() ?? p;
  const running = $derived(job && (job.state === "queued" || job.state === "running"));

  async function pickImages(multiple: boolean) {
    const sel = await openDialog({ multiple, filters: [{ name: "Gambar", extensions: IMG }] });
    if (!sel) return;
    const list: string[] = Array.isArray(sel) ? sel.map(String) : [String(sel)];
    images = multiple ? [...images, ...list] : list.slice(0, 1);
  }
  async function pickAudio() { const s = await openDialog({ multiple: false, filters: [{ name: "Audio", extensions: AUD }] }); if (typeof s === "string") audio = s; }
  async function pickVideo() { const s = await openDialog({ multiple: false, filters: [{ name: "Video", extensions: VID }] }); if (typeof s === "string") video = s; }
  async function pickDir() { const d = await openDialog({ directory: true, multiple: false }); if (typeof d === "string") outDir = d; }
  function move(i: number, d: number) { const j = i + d; if (j < 0 || j >= images.length) return; const a = [...images]; [a[i], a[j]] = [a[j], a[i]]; images = a; }

  const ready = $derived(
    mode === "slideshow" ? images.length > 0 :
    mode === "still" ? images.length > 0 && !!audio :
    mode === "waveform" ? !!audio : !!video,
  );

  async function start() {
    err = "";
    try {
      const args: Record<string, unknown> = { mode, size, fit, out_dir: outDir || undefined };
      if (mode === "slideshow") Object.assign(args, { images, audio: audio || undefined, seconds, fit_to_audio: fitToAudio && !!audio, transition });
      if (mode === "still") Object.assign(args, { images: images.slice(0, 1), audio, background });
      if (mode === "waveform") Object.assign(args, { audio, images: images.slice(0, 1), color, background });
      if (mode === "frames") Object.assign(args, { video, seconds, format });
      job = await call("convert_compose", args);
      poll();
    } catch (e) { err = String(e); }
  }
  async function poll() {
    if (!job) return;
    try { job = await call("queue_get", { id: job.id }); } catch (e) { err = String(e); return; }
    if (job.state === "queued" || job.state === "running") timer = setTimeout(poll, 500);
  }
  async function cancel() { if (job) try { await call("queue_cancel", { id: job.id }); poll(); } catch (e) { err = String(e); } }
  onDestroy(() => clearTimeout(timer));
</script>

<div class="h-full overflow-auto p-4 text-xs text-[#D1D5DB] space-y-4">
  <div class="grid grid-cols-4 gap-2">
    {#each MODES as m}
      <button class="tab {mode === m.key ? 'tab-on' : ''}" disabled={running} onclick={() => { mode = m.key; if (m.key === "waveform") size = "1080x1080"; }}>
        <div class="text-base">{m.icon}</div><div class="font-semibold">{m.label}</div><div class="text-[10px] text-[#9CA3AF]">{m.note}</div>
      </button>
    {/each}
  </div>

  {#if err}<div class="p-2 rounded-lg border border-red-700/50 bg-red-950/30 text-red-200 break-words">{err}</div>{/if}

  <div class="grid grid-cols-2 gap-4">
    <div class="space-y-3">
      {#if mode !== "frames"}
        <div>
          <div class="lbl">{mode === "slideshow" ? "Gambar (urutan = urutan di video)" : mode === "waveform" ? "Gambar latar (opsional)" : "Gambar"}</div>
          <div class="flex gap-2 mb-1">
            <button class="btn" disabled={running} onclick={() => pickImages(mode === "slideshow")}>＋ {mode === "slideshow" ? "Tambah gambar" : "Pilih gambar"}</button>
            {#if images.length}<button class="btn" disabled={running} onclick={() => (images = [])}>Kosongkan</button>{/if}
          </div>
          {#each images as p, i}
            <div class="flex items-center gap-2 py-0.5">
              <span class="text-[#6B7280] w-5">{i + 1}.</span><span class="flex-1 truncate" title={p}>{name(p)}</span>
              {#if mode === "slideshow"}
                <button onclick={() => move(i, -1)} disabled={i === 0 || running}>▲</button><button onclick={() => move(i, 1)} disabled={i === images.length - 1 || running}>▼</button>
              {/if}
              <button onclick={() => (images = images.filter((_, k) => k !== i))} disabled={running}>✕</button>
            </div>
          {/each}
        </div>
      {/if}
      {#if mode !== "frames"}
        <div>
          <div class="lbl">{mode === "slideshow" ? "Musik / audio (opsional)" : "Audio"}</div>
          <div class="flex gap-2"><button class="btn" disabled={running} onclick={pickAudio}>Pilih audio</button>{#if audio}<span class="truncate self-center" title={audio}>{name(audio)}</span><button onclick={() => (audio = "")} disabled={running}>✕</button>{/if}</div>
        </div>
      {:else}
        <div>
          <div class="lbl">Video</div>
          <div class="flex gap-2"><button class="btn" disabled={running} onclick={pickVideo}>Pilih video</button>{#if video}<span class="truncate self-center" title={video}>{name(video)}</span>{/if}</div>
        </div>
      {/if}
    </div>

    <div class="space-y-3">
      {#if mode !== "frames"}
        <div><div class="lbl">Ukuran</div><select class="inp" bind:value={size} disabled={running}>{#each SIZES as s}<option value={s.v}>{s.l}</option>{/each}</select></div>
        {#if mode !== "waveform"}
          <div><div class="lbl">Penyesuaian gambar</div>
            <div class="flex gap-2"><button class="tab flex-1 {fit === 'contain' ? 'tab-on' : ''}" onclick={() => (fit = "contain")} disabled={running}>Utuh (ada bingkai)</button><button class="tab flex-1 {fit === 'cover' ? 'tab-on' : ''}" onclick={() => (fit = "cover")} disabled={running}>Penuh (tepi terpotong)</button></div>
          </div>
        {/if}
      {/if}
      {#if mode === "slideshow"}
        <div class="grid grid-cols-2 gap-2">
          <div><div class="lbl">Detik per gambar</div><input class="inp" type="number" min="0.3" step="0.5" bind:value={seconds} disabled={running || (fitToAudio && !!audio)} /></div>
          <div><div class="lbl">Transisi (detik, 0 = potong)</div><input class="inp" type="number" min="0" max="3" step="0.25" bind:value={transition} disabled={running} /></div>
        </div>
        <label class="flex items-center gap-2"><input type="checkbox" bind:checked={fitToAudio} disabled={running || !audio} /> Sesuaikan panjang dengan audio</label>
      {/if}
      {#if mode === "waveform"}
        <div class="grid grid-cols-2 gap-2">
          <div><div class="lbl">Warna gelombang</div><input class="inp" type="color" bind:value={color} disabled={running} /></div>
          <div><div class="lbl">Warna latar</div><input class="inp" type="color" bind:value={background} disabled={running} /></div>
        </div>
      {/if}
      {#if mode === "frames"}
        <div class="grid grid-cols-2 gap-2">
          <div><div class="lbl">Setiap (detik)</div><input class="inp" type="number" min="0.04" step="0.5" bind:value={seconds} disabled={running} /></div>
          <div><div class="lbl">Format</div><select class="inp" bind:value={format} disabled={running}><option value="png">PNG</option><option value="jpg">JPG</option></select></div>
        </div>
      {/if}
      <div><div class="lbl">Folder hasil (kosong = folder Convert)</div><div class="flex gap-2"><input class="inp" bind:value={outDir} disabled={running} /><button class="btn shrink-0" onclick={pickDir} disabled={running}>Pilih…</button></div></div>
    </div>
  </div>

  <div class="flex items-center gap-3">
    {#if running}
      <button class="px-4 py-1.5 rounded-lg border border-red-700/60 text-red-300" onclick={cancel}>Batalkan</button>
    {:else}
      <button class="btn-primary" disabled={!ready} onclick={start}>▶ Buat</button>
    {/if}
    {#if job}
      <div class="flex-1">
        <div class="h-2 rounded-full overflow-hidden bg-[#2e2346]"><div class="h-full bg-[#8b5cf6]" style="width:{Math.round(job.progress * 100)}%"></div></div>
        <div class="mt-1 text-[#9CA3AF]">
          {#if job.state === "done"}Selesai: <button class="text-violet-300 underline break-all" onclick={() => convertOpen(job.result.output)}>{job.result.output}</button>{job.result.frames ? ` (${job.result.frames} gambar)` : ""}
          {:else if job.state === "failed" || job.state === "interrupted"}<span class="text-red-300">Gagal: {job.message}</span>
          {:else if job.state === "cancelled"}Dibatalkan, tidak ada file setengah jadi.
          {:else}{job.state === "queued" ? "Menunggu antrean…" : `Memproses ${Math.round(job.progress * 100)}%`}{/if}
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  .tab { padding: 8px 6px; border-radius: 8px; border: 1px solid #272732; background: #18181f; color: #d1d5db; text-align: center; }
  .tab:hover:not(:disabled) { color: #fff; }
  .tab-on { border-color: #8b5cf6; background: #2a1f4d; color: #fff; }
  .lbl { color: #9ca3af; margin-bottom: 4px; }
</style>
