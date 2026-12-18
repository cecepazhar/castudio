<script lang="ts">
  import { onMount } from "svelte";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import {
    ebookSettingsGet, ebookSettingsSave, ebookDoctor, ebookMetaGet, ebookPublish, ebookBuild,
    ebookStatus, ebookBooks, ebookImport, ebookOpen,
    type EbookSettings, type ToolCheck, type BookMeta, type EbookPublishResult, type EbookBuildResult,
    type EbookOutput, type BookInfo,
  } from "$lib/api";

  let { projectId, onChanged }: { projectId: string; onChanged?: () => void } = $props();

  let settings = $state<EbookSettings>({ repo: "", python: "", chrome: "" });
  let checks = $state<ToolCheck[]>([]);
  let meta = $state<BookMeta | null>(null);
  let tagsText = $state("");
  let slug = $state<string | null>(null);
  let outputs = $state<EbookOutput[]>([]);
  let published = $state<EbookPublishResult | null>(null);
  let built = $state<EbookBuildResult | null>(null);
  let books = $state<BookInfo[]>([]);
  let importSlug = $state("");
  let busy = $state("");
  let err = $state("");
  let note = $state("");
  let showLog = $state(false);

  const toolsOk = $derived(checks.length > 0 && checks.every((c) => c.ok));

  async function loadAll() {
    err = "";
    try {
      settings = await ebookSettingsGet();
      if (projectId) {
        meta = await ebookMetaGet(projectId);
        tagsText = meta.tags.join(", ");
        const st = await ebookStatus(projectId);
        slug = st.slug;
        outputs = st.outputs;
      }
      await refreshChecks();
      if (settings.repo) books = await ebookBooks().catch(() => []);
    } catch (e) { err = String(e); }
  }
  onMount(loadAll);

  async function refreshChecks() {
    checks = await ebookDoctor().catch((e) => [{ name: "doctor", ok: false, detail: String(e) }]);
  }

  async function pickRepo() {
    const dir = await openDialog({ directory: true, title: "Pilih folder repositori cecepazhar-ebooks" });
    if (typeof dir === "string") settings.repo = dir;
  }

  async function saveSettings() {
    err = ""; note = "";
    try {
      await ebookSettingsSave($state.snapshot(settings));
      note = "Pengaturan tersimpan.";
      await loadAll();
    } catch (e) { err = String(e); }
  }

  function currentMeta(): BookMeta {
    return { ...$state.snapshot(meta!), tags: tagsText.split(",").map((t) => t.trim()).filter(Boolean) };
  }

  async function publish(force = false) {
    if (!meta) return;
    busy = "publish"; err = ""; note = ""; built = null;
    try {
      published = await ebookPublish(projectId, currentMeta(), force);
      slug = published.slug;
      note = `${published.chapters} bagian ditulis ke books/${published.slug}.`;
      onChanged?.();
    } catch (e) {
      const msg = String(e);
      if (!force && msg.includes("diedit manual") && confirm(`${msg}\n\nTimpa file itu dengan versi dari CAStudio?`)) {
        busy = "";
        return publish(true);
      }
      err = msg;
    } finally { busy = ""; }
  }

  async function build() {
    busy = "build"; err = ""; note = "";
    try {
      built = await ebookBuild(projectId);
      outputs = built.outputs;
      showLog = !built.passed;
    } catch (e) { err = String(e); } finally { busy = ""; }
  }

  async function doImport() {
    if (!importSlug) return;
    if (!confirm(`Impor buku "${importSlug}" sebagai bab baru di proyek ini? Bab yang sudah ada tidak diubah.`)) return;
    busy = "import"; err = ""; note = "";
    try {
      const docs = await ebookImport(projectId, importSlug);
      note = `${docs.length} bab diimpor dari ${importSlug}.`;
      onChanged?.();
    } catch (e) { err = String(e); } finally { busy = ""; }
  }

  async function open(path: string) {
    try { await ebookOpen(path); } catch (e) { err = String(e); }
  }

  const field = "w-full bg-[#18181F] border border-[#272732] rounded-lg px-3 py-1.5 text-xs text-white focus:border-[#8B5CF6] focus:outline-none";
  const label = "block text-[11px] text-[#9CA3AF] mb-1";
</script>

<div class="flex-1 overflow-y-auto p-8">
  <div class="max-w-3xl mx-auto space-y-5">
    <div>
      <h3 class="font-bold text-white text-base">Terbitkan lewat fathbook</h3>
      <p class="text-xs text-[#9CA3AF] mt-1">
        Bab di CAStudio ditulis ke repositori ebook sebagai buku A5 (daftar isi bernomor, cover, cek kualitas), lalu dibangun
        oleh mesin fathbook. Tulis dan edit tetap di CAStudio.
      </p>
    </div>

    {#if err}<div class="bg-[#7F1D1D]/30 border border-[#DC2626]/50 text-[#FCA5A5] text-xs rounded-lg px-3 py-2 whitespace-pre-wrap">{err}</div>{/if}
    {#if note}<div class="bg-[#064E3B]/30 border border-[#10B981]/40 text-[#6EE7B7] text-xs rounded-lg px-3 py-2">{note}</div>{/if}

    <!-- 1. engine & tools -->
    <section class="bg-[#121217] border border-[#272732] rounded-xl p-5 space-y-3">
      <div class="flex items-center justify-between">
        <h4 class="font-bold text-white text-xs">1. Mesin & alat</h4>
        <button onclick={refreshChecks} class="text-[11px] text-[#A78BFA] hover:text-white">Cek ulang</button>
      </div>
      <div class="grid grid-cols-1 gap-2">
        <div>
          <label class={label} for="eb-repo">Folder repositori ebook (berisi books/ dan build-tools/)</label>
          <div class="flex gap-2">
            <input id="eb-repo" class={field} bind:value={settings.repo} placeholder="C:\Product\cecepazhar-ebooks" />
            <button onclick={pickRepo} class="px-3 rounded-lg bg-[#18181F] border border-[#272732] text-xs text-[#D1D5DB] hover:bg-[#272732]">Pilih…</button>
          </div>
        </div>
        <div class="grid grid-cols-2 gap-2">
          <div>
            <label class={label} for="eb-py">Python 3 (kosong = cari otomatis)</label>
            <input id="eb-py" class={field} bind:value={settings.python} />
          </div>
          <div>
            <label class={label} for="eb-chrome">Chrome / Edge (kosong = cari otomatis)</label>
            <input id="eb-chrome" class={field} bind:value={settings.chrome} />
          </div>
        </div>
        <div><button onclick={saveSettings} class="px-3 py-1.5 rounded-lg bg-[#8B5CF6] hover:bg-[#7C3AED] text-white text-xs font-semibold">Simpan</button></div>
      </div>
      <ul class="text-[11px] space-y-1">
        {#each checks as c}
          <li class="flex gap-2"><span class={c.ok ? "text-[#10B981]" : "text-[#F87171]"}>{c.ok ? "✓" : "✗"}</span>
            <span class="text-white w-28 shrink-0">{c.name}</span><span class="text-[#9CA3AF] break-all">{c.detail}</span></li>
        {/each}
      </ul>
      {#if checks.length && !toolsOk}
        <p class="text-[11px] text-[#FBBF24]">Pasang alat yang belum ada, lalu tutup dan buka lagi CAStudio agar PATH baru terbaca.</p>
      {/if}
    </section>

    <!-- 2. book data + publish -->
    {#if meta}
      <section class="bg-[#121217] border border-[#272732] rounded-xl p-5 space-y-3">
        <h4 class="font-bold text-white text-xs">2. Data buku</h4>
        <div class="grid grid-cols-2 gap-3">
          <div class="col-span-2"><label class={label} for="m-title">Judul</label><input id="m-title" class={field} bind:value={meta.title} /></div>
          <div><label class={label} for="m-hl">Frasa disorot di cover (bagian dari judul)</label><input id="m-hl" class={field} bind:value={meta.title_highlight} /></div>
          <div><label class={label} for="m-lang">Bahasa</label>
            <select id="m-lang" class={field} bind:value={meta.lang}><option value="id">Indonesia (Bab / Bagian)</option><option value="en">English (Chapter / Part)</option></select></div>
          <div class="col-span-2"><label class={label} for="m-sub">Subjudul</label><input id="m-sub" class={field} bind:value={meta.subtitle} /></div>
          <div class="col-span-2"><label class={label} for="m-kick">Kicker (satu baris di atas judul)</label><input id="m-kick" class={field} bind:value={meta.kicker} /></div>
          <div><label class={label} for="m-author">Penulis</label><input id="m-author" class={field} bind:value={meta.author} /></div>
          <div><label class={label} for="m-role">Peran penulis</label><input id="m-role" class={field} bind:value={meta.author_role} /></div>
          <div><label class={label} for="m-series">Seri</label><input id="m-series" class={field} bind:value={meta.series} /></div>
          <div><label class={label} for="m-ed">Edisi</label><input id="m-ed" class={field} bind:value={meta.edition} /></div>
          <div><label class={label} for="m-city">Kota</label><input id="m-city" class={field} bind:value={meta.city} /></div>
          <div><label class={label} for="m-contact">Kontak</label><input id="m-contact" class={field} bind:value={meta.contact} /></div>
          <div class="col-span-2"><label class={label} for="m-tags">Tag topik di cover (pisahkan koma)</label><input id="m-tags" class={field} bind:value={tagsText} /></div>
        </div>

        <div class="flex flex-wrap items-center gap-2 pt-1">
          <button onclick={() => publish(false)} disabled={!!busy || !settings.repo}
            class="px-4 py-2 rounded-lg bg-[#8B5CF6] hover:bg-[#7C3AED] text-white text-xs font-semibold disabled:opacity-50">
            {busy === "publish" ? "Menulis…" : slug ? "Terbitkan ulang ke repositori" : "Terbitkan ke repositori"}
          </button>
          <button onclick={build} disabled={!!busy || !slug || !toolsOk}
            class="px-4 py-2 rounded-lg bg-[#10B981] hover:bg-[#059669] text-white text-xs font-semibold disabled:opacity-50"
            title={!slug ? "Terbitkan dulu" : !toolsOk ? "Alat belum lengkap" : ""}>
            {busy === "build" ? "Membangun… (bisa beberapa menit)" : "Bangun buku (PDF, DOCX, cover, cek)"}
          </button>
          {#if slug}<span class="text-[11px] text-[#9CA3AF]">folder: books/{slug}</span>{/if}
        </div>

        {#if published}
          <div class="text-[11px] text-[#D1D5DB] space-y-1">
            <div>{published.files.length} file bab{published.created ? " (folder buku baru)" : ""}{published.removed.length ? `, ${published.removed.length} file lama dihapus` : ""}.</div>
            {#each published.warnings as w}<div class="text-[#FBBF24]">⚠ {w}</div>{/each}
            {#if published.verifikasi.length}
              <div class="text-[#FBBF24]">{published.verifikasi.length} penanda [VERIFIKASI]/TODO masih ada: buku belum lolos cek sampai diselesaikan.</div>
              {#each published.verifikasi.slice(0, 8) as v}<div class="text-[#9CA3AF] font-mono break-all">{v}</div>{/each}
            {/if}
          </div>
        {/if}
      </section>
    {/if}

    <!-- 3. result -->
    {#if built || outputs.length}
      <section class="bg-[#121217] border border-[#272732] rounded-xl p-5 space-y-3">
        <div class="flex items-center gap-2">
          <h4 class="font-bold text-white text-xs">3. Hasil</h4>
          {#if built}
            <span class="text-[11px] font-bold px-2 py-0.5 rounded {built.passed ? 'bg-[#10B981]/20 text-[#34D399]' : 'bg-[#DC2626]/20 text-[#F87171]'}">
              {built.timed_out ? "BATAS WAKTU" : built.passed ? "LULUS" : "GAGAL"}
            </span>
          {/if}
        </div>
        <ul class="space-y-1">
          {#each outputs as o}
            <li class="flex items-center justify-between text-[11px]">
              <span class="text-white">{o.label}</span>
              <button onclick={() => open(o.path)} class="px-2 py-0.5 rounded bg-[#18181F] border border-[#272732] text-[#A78BFA] hover:bg-[#272732]">Buka</button>
            </li>
          {/each}
        </ul>
        {#if built}
          <button onclick={() => (showLog = !showLog)} class="text-[11px] text-[#A78BFA] hover:text-white">{showLog ? "Sembunyikan" : "Tampilkan"} log build</button>
          {#if showLog}
            <pre class="text-[10px] font-mono text-[#D1D5DB] bg-[#0A0A0C] border border-[#272732] rounded-lg p-3 max-h-72 overflow-auto whitespace-pre-wrap">{built.log || "(log kosong)"}</pre>
            <button onclick={() => open(built!.log_path)} class="text-[11px] text-[#9CA3AF] hover:text-white">Buka file log lengkap</button>
          {/if}
        {/if}
      </section>
    {/if}

    <!-- 4. import -->
    {#if books.length}
      <section class="bg-[#121217] border border-[#272732] rounded-xl p-5 space-y-3">
        <h4 class="font-bold text-white text-xs">Impor buku dari repositori</h4>
        <p class="text-[11px] text-[#9CA3AF]">Memecah naskah buku menjadi bab baru di proyek ini (bab yang ada tidak diubah).</p>
        <div class="flex gap-2">
          <select class={field} bind:value={importSlug}>
            <option value="">Pilih buku…</option>
            {#each books as b}<option value={b.slug}>{b.slug} — {b.title}{b.managed ? " (dari CAStudio)" : ""}</option>{/each}
          </select>
          <button onclick={doImport} disabled={!importSlug || !!busy}
            class="px-4 rounded-lg bg-[#18181F] border border-[#8B5CF6]/40 text-[#A78BFA] hover:bg-[#8B5CF6]/20 text-xs font-semibold disabled:opacity-50 whitespace-nowrap">
            {busy === "import" ? "Mengimpor…" : "Impor"}
          </button>
        </div>
      </section>
    {/if}
  </div>
</div>
