<script lang="ts">
  import {
    ebookChapters,
    ebookMoveChapter,
    createDocument,
    generateEbookOutline,
    exportEpub,
    exportHtml,
    exportMarkdown,
    type Document,
    call,
  } from "$lib/api";
  import { goto } from "$app/navigation";
  import { onDestroy } from "svelte";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import ContentBuilder from "./ContentBuilder.svelte";
  import EbookPublish from "./EbookPublish.svelte";

  interface Props {
    projectId: string;
  }

  let { projectId }: Props = $props();

  let chapters = $state<Document[]>([]);
  let activeChapter = $state<Document | null>(null);
  let bookTopic = $state("7 AI Agent Otomatis untuk Software Engineer");
  let chaptersCount = $state(7);
  let generatingOutline = $state(false);
  let generatedOutlineText = $state<string | null>(null);
  let exportStatus = $state<string | null>(null);
  let showPublish = $state(false);
  let showOutline = $state(false);
  let reloadKey = $state(0);
  let writeWords = $state(1500);
  let writeBrief = $state("");
  let writeJob = $state<any>(null);
  let lastDraft = $state<{ doc: string; draft: string } | null>(null);
  let info = $state("");
  let coverAsset = $state("");
  const isAndroid = typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent);
  let pollTimer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(pollTimer));
  const writing = $derived(!!writeJob && (writeJob.state === "queued" || writeJob.state === "running"));

  // Outline -> chapters -> AI writes each chapter (queue jobs), then the whole book is exported or published.
  async function planFromOutline() {
    if (!generatedOutlineText) return;
    try {
      const made = await call<Document[]>("ebook_plan", { project_id: projectId, outline: generatedOutlineText });
      info = `${made.length} bab dibuat dari outline.`;
      showOutline = false;
      await loadChapters();
      if (made[0]) activeChapter = made[0];
    } catch (e) { info = `Gagal: ${e}`; }
  }

  async function writeAll() {
    try {
      const r = await call<{ queued: number }>("ebook_write_all", { project_id: projectId, words: writeWords });
      info = r.queued ? `${r.queued} bab masuk antrean untuk ditulis AI. Pantau di Dashboard.` : "Semua bab sudah berisi tulisan.";
    } catch (e) { info = `Gagal: ${e}`; }
  }

  async function writeChapter() {
    if (!activeChapter) return;
    lastDraft = null;
    try {
      writeJob = await call("ebook_write_chapter", { doc_id: activeChapter.id, words: writeWords, brief: writeBrief });
      pollWrite();
    } catch (e) { info = `Gagal: ${e}`; }
  }

  async function pollWrite() {
    if (!writeJob) return;
    try { writeJob = await call("queue_get", { id: writeJob.id }); } catch (e) { info = String(e); return; }
    if (writeJob.state === "queued" || writeJob.state === "running") { pollTimer = setTimeout(pollWrite, 1200); return; }
    if (writeJob.state === "done") {
      const r = writeJob.result;
      if (r.applied) { info = `Bab ditulis AI (${r.words} kata). Teks sebelumnya disimpan: ${r.backup ?? "-"}`; reloadKey++; }
      else { info = `Draf ${r.words} kata disimpan (bab ini sudah berisi tulisan Anda).`; lastDraft = { doc: r.doc_id, draft: r.draft }; }
    } else info = `Gagal menulis bab: ${writeJob.message}`;
  }

  async function applyDraft() {
    if (!lastDraft) return;
    try { const r = await call<any>("ebook_apply_draft", { doc_id: lastDraft.doc, draft: lastDraft.draft }); info = `Draf dipakai. Teks lama disimpan: ${r.backup}`; lastDraft = null; reloadKey++; }
    catch (e) { info = `Gagal: ${e}`; }
  }

  async function toShorts() {
    if (!activeChapter) return;
    try { await call("shorts_from_document", { document_id: activeChapter.id }); goto("/shorts"); }
    catch (e) { info = `Gagal membuat episode: ${e}`; }
  }

  async function exportWhole(format: "epub" | "html" | "md") {
    exportStatus = "Mengekspor buku utuh...";
    try { const r = await call<{ path: string }>("ebook_export", { project_id: projectId, format }); exportStatus = `Buku diekspor: ${r.path}`; }
    catch (e) { exportStatus = `Gagal ekspor: ${e}`; }
  }

  async function setCover(fromFile: boolean) {
    try {
      const args: Record<string, string> = { project_id: projectId };
      if (fromFile) {
        const f = await openDialog({ multiple: false, filters: [{ name: "Gambar", extensions: ["jpg", "jpeg", "png", "webp"] }] });
        if (typeof f !== "string") return;
        args.path = f;
      } else {
        if (!coverAsset.trim()) return;
        args.asset = coverAsset.trim();
      }
      const r = await call<{ cover_image: string }>("ebook_cover", args);
      info = `Cover EPUB/HTML: ${r.cover_image}`;
    } catch (e) { info = `Gagal: ${e}`; }
  }

  $effect(() => {
    if (projectId) {
      loadChapters();
    }
  });

  // Chapters come back in book order (not by last edit), so the numbers match the published book.
  async function loadChapters() {
    try {
      chapters = await ebookChapters(projectId);
      if (chapters.length > 0 && !activeChapter) {
        activeChapter = chapters[0];
      }
    } catch (e) {
      console.error(e);
    }
  }

  async function moveChapter(ch: Document, delta: number) {
    try {
      chapters = await ebookMoveChapter(projectId, ch.id, delta);
    } catch (e: any) {
      alert(`Gagal memindah bab: ${e}`);
    }
  }

  async function handleGenerateOutline() {
    generatingOutline = true;
    try {
      const res = await generateEbookOutline(projectId, bookTopic, chaptersCount);
      generatedOutlineText = res;
    } catch (e: any) {
      alert(`Gagal membuat outline: ${e}`);
    } finally {
      generatingOutline = false;
    }
  }

  async function handleCreateChapter(title: string, content?: string) {
    try {
      const doc = await createDocument({
        project_id: projectId,
        title,
        doc_type: "ebook",
        initial_content: content || "Mulai menulis isi bab di sini...",
      });
      await loadChapters();
      activeChapter = doc;
    } catch (e: any) {
      alert(`Gagal membuat bab: ${e}`);
    }
  }

  async function handleExportBook(format: "epub" | "html" | "md") {
    if (!activeChapter) return;
    exportStatus = "Mengekspor e-book...";
    try {
      let path = "";
      if (format === "epub") path = await exportEpub(activeChapter.id);
      if (format === "html") path = await exportHtml(activeChapter.id);
      if (format === "md") path = await exportMarkdown(activeChapter.id);
      exportStatus = `Berhasil diekspor: ${path}`;
      setTimeout(() => (exportStatus = null), 6000);
    } catch (e: any) {
      exportStatus = `Gagal ekspor: ${e}`;
    }
  }
</script>

<div class="flex-1 flex h-full bg-[#0A0A0C] overflow-hidden">
  <!-- Left Chapters Sidebar -->
  <div class="w-72 border-r border-[#272732] bg-[#121217] flex flex-col shrink-0">
    <!-- Header -->
    <div class="p-4 border-b border-[#272732] flex items-center justify-between">
      <div>
        <h3 class="font-bold text-white text-xs">E-Book Studio</h3>
        <span class="text-[10px] text-[#9CA3AF]">{chapters.length} Bab Terdaftar</span>
        <button class="block mt-1 text-[10px] px-2 py-0.5 rounded border border-[#8B5CF6]/40 text-[#A78BFA] hover:bg-[#8B5CF6]/20" onclick={() => { showOutline = true; showPublish = false; activeChapter = null; }} title="Outline AI dan tulis semua bab">✨ Outline AI</button>
      </div>
      <button
        onclick={() => handleCreateChapter(`Bab ${chapters.length + 1}`)}
        class="p-1.5 bg-[#8B5CF6] hover:bg-[#7C3AED] text-white rounded-lg text-xs"
        title="Tambah Bab Baru"
      >
        + Bab
      </button>
    </div>

    <!-- Chapter List -->
    <div class="flex-1 overflow-y-auto p-2 space-y-1">
      {#each chapters as ch, i}
        <div class="flex items-stretch gap-1">
          <button
            onclick={() => { activeChapter = ch; showPublish = false; }}
            class="flex-1 min-w-0 text-left p-2.5 rounded-lg text-xs transition-all flex items-center justify-between {activeChapter?.id === ch.id && !showPublish ? 'bg-[#8B5CF6]/20 border border-[#8B5CF6]/50 text-white font-semibold' : 'text-[#9CA3AF] hover:bg-[#18181F] hover:text-white'}"
          >
            <span class="truncate">#{i + 1} {ch.title}</span>
            <span class="text-[10px] text-[#6B7280] ml-2 shrink-0">{ch.word_count} kata</span>
          </button>
          <div class="flex flex-col justify-center text-[9px] leading-none text-[#6B7280]">
            <button onclick={() => moveChapter(ch, -1)} disabled={i === 0} class="px-1 py-0.5 hover:text-white disabled:opacity-20" title="Naik">▲</button>
            <button onclick={() => moveChapter(ch, 1)} disabled={i === chapters.length - 1} class="px-1 py-0.5 hover:text-white disabled:opacity-20" title="Turun">▼</button>
          </div>
        </div>
      {/each}

      {#if chapters.length === 0}
        <div class="p-4 text-center text-xs text-[#6B7280]">
          Belum ada bab. Buat bab manual atau gunakan AI Outline Generator di sebelah kanan.
        </div>
      {/if}
    </div>

    <!-- Publish via fathbook -->
    <div class="p-3 border-t border-[#272732] bg-[#0A0A0C]">
      {#if isAndroid}
        <div class="text-[10px] text-amber-300">Terbitkan buku (PDF/DOCX lewat fathbook) hanya ada di aplikasi desktop. Di sini: ekspor EPUB/HTML/MD.</div>
      {:else}
      <button
        onclick={() => (showPublish = !showPublish)}
        class="w-full p-2 rounded-lg text-xs font-bold border transition-all {showPublish ? 'bg-[#8B5CF6] text-white border-[#8B5CF6]' : 'bg-[#8B5CF6]/20 text-[#A78BFA] border-[#8B5CF6]/40 hover:bg-[#8B5CF6]/30'}"
        title="Terbitkan seluruh bab sebagai buku A5 lewat mesin fathbook"
      >
        📖 Terbitkan Buku (fathbook)
      </button>
      {/if}
    </div>

    <!-- Whole-book export + cover -->
    <div class="p-3 border-t border-[#272732] bg-[#0A0A0C] space-y-2">
      <span class="text-[10px] font-bold text-[#6B7280] uppercase block">Ekspor buku utuh:</span>
      <div class="grid grid-cols-3 gap-1.5 text-[11px]">
        <button onclick={() => exportWhole("epub")} class="p-1.5 rounded bg-[#8B5CF6]/20 text-[#A78BFA] border border-[#8B5CF6]/40 hover:bg-[#8B5CF6]/30 font-bold">EPUB</button>
        <button onclick={() => exportWhole("html")} class="p-1.5 rounded bg-[#18181F] text-[#D1D5DB] border border-[#272732] hover:bg-[#272732]">HTML</button>
        <button onclick={() => exportWhole("md")} class="p-1.5 rounded bg-[#18181F] text-[#D1D5DB] border border-[#272732] hover:bg-[#272732]">MD</button>
      </div>
      <div class="flex gap-1 text-[10px]">
        <input class="flex-1 min-w-0 bg-[#18181F] border border-[#272732] rounded px-1.5 py-1 text-white" bind:value={coverAsset} placeholder="cover: forge:illus_..." title="ID aset gambar dari Asset Library" />
        <button class="px-1.5 rounded border border-[#272732] text-[#D1D5DB]" onclick={() => setCover(false)}>Aset</button>
        <button class="px-1.5 rounded border border-[#272732] text-[#D1D5DB]" onclick={() => setCover(true)}>File</button>
      </div>
    </div>

    <!-- Single-chapter export -->
    {#if activeChapter}
      <div class="p-3 border-t border-[#272732] bg-[#0A0A0C] space-y-2">
        <span class="text-[10px] font-bold text-[#6B7280] uppercase block">Ekspor bab ini saja:</span>
        <div class="grid grid-cols-3 gap-1.5 text-[11px]">
          <button onclick={() => handleExportBook("epub")} class="p-1.5 rounded bg-[#8B5CF6]/20 text-[#A78BFA] border border-[#8B5CF6]/40 hover:bg-[#8B5CF6]/30 font-bold">EPUB</button>
          <button onclick={() => handleExportBook("html")} class="p-1.5 rounded bg-[#18181F] text-[#D1D5DB] border border-[#272732] hover:bg-[#272732]">HTML</button>
          <button onclick={() => handleExportBook("md")} class="p-1.5 rounded bg-[#18181F] text-[#D1D5DB] border border-[#272732] hover:bg-[#272732]">MD</button>
        </div>
      </div>
    {/if}
  </div>

  <!-- Right Editor or Outline Generator Area -->
  <div class="flex-1 flex flex-col h-full overflow-hidden">
    {#if exportStatus}
      <div class="bg-[#18181F] border-b border-[#8B5CF6]/40 px-6 py-2 text-xs text-[#A78BFA]">
        {exportStatus}
      </div>
    {/if}

    {#if info}
      <div class="bg-[#18181F] border-b border-[#272732] px-6 py-2 text-xs text-[#D1D5DB] flex gap-2">
        <span class="flex-1 break-words">{info}</span>
        {#if lastDraft}<button class="text-violet-300 underline" onclick={applyDraft}>Pakai draf</button>{/if}
        <button onclick={() => (info = "")}>✕</button>
      </div>
    {/if}
    {#if showPublish}
      <EbookPublish {projectId} onChanged={loadChapters} />
    {:else if activeChapter && !showOutline}
      <div class="border-b border-[#272732] px-4 py-2 flex flex-wrap items-center gap-2 text-xs bg-[#0E0E13]">
        <button class="px-3 py-1 rounded bg-[#8B5CF6] text-white disabled:opacity-50" disabled={writing} onclick={writeChapter}>
          {writing ? `AI menulis… ${Math.round((writeJob?.progress ?? 0) * 100)}%` : "✨ Tulis bab ini dengan AI"}
        </button>
        <select class="bg-[#18181F] border border-[#272732] rounded px-1 py-1 text-white" bind:value={writeWords} title="Perkiraan panjang">
          <option value={800}>±800 kata</option><option value={1500}>±1.500 kata</option><option value={2500}>±2.500 kata</option><option value={4000}>±4.000 kata</option>
        </select>
        <input class="flex-1 min-w-[160px] bg-[#18181F] border border-[#272732] rounded px-2 py-1 text-white" bind:value={writeBrief} placeholder="Arahan tambahan (opsional), mis. lebih banyak contoh" />
        <button class="px-2 py-1 rounded border border-[#272732] text-[#D1D5DB]" onclick={toShorts} title="Buat episode Shorts dari bab ini">🎬 Jadikan Shorts</button>
        <button class="px-2 py-1 rounded border border-[#272732] text-[#D1D5DB]" onclick={() => goto(`/audio?project=${projectId}&doc=${activeChapter?.id}`)} title="Narasi bab ini sebagai audio book">🎧 Jadikan Audio Book</button>
      </div>
      {#key `${activeChapter.id}-${reloadKey}`}
        <ContentBuilder activeDoc={activeChapter} {projectId} />
      {/key}
    {:else}
      <!-- AI Outline Generation View -->
      <div class="flex-1 overflow-y-auto p-8 max-w-3xl mx-auto space-y-6">
        <div class="bg-[#121217] border border-[#272732] rounded-xl p-6 space-y-4">
          <div class="flex items-center gap-2">
            <span class="text-xl">📚</span>
            <h3 class="font-bold text-white text-base">AI E-Book Outline Architect</h3>
          </div>
          <p class="text-xs text-[#9CA3AF]">
            Susun cetak biru e-book teknis end-to-end lengkap dengan judul bab dan sub-topik mendalam berdasarkan Project Bible.
          </p>

          <div>
            <label for="ebook-topic-input" class="block text-xs text-[#9CA3AF] mb-1">Topik & Judul Buku</label>
            <input
              id="ebook-topic-input"
              type="text"
              bind:value={bookTopic}
              class="w-full bg-[#18181F] border border-[#272732] rounded-lg px-3 py-2 text-xs text-white focus:border-[#8B5CF6] focus:outline-none"
            />
          </div>

          <div class="flex items-center justify-between">
            <div class="flex items-center gap-2">
              <label for="chapters-count-select" class="text-xs text-[#9CA3AF]">Target Bab:</label>
              <select
                id="chapters-count-select"
                bind:value={chaptersCount}
                class="bg-[#18181F] border border-[#272732] rounded px-2 py-1 text-xs text-white focus:outline-none"
              >
                <option value={5}>5 Bab</option>
                <option value={7}>7 Bab</option>
                <option value={10}>10 Bab</option>
                <option value={12}>12 Bab</option>
              </select>
            </div>

            <button
              onclick={handleGenerateOutline}
              disabled={generatingOutline}
              class="px-4 py-2 bg-[#8B5CF6] hover:bg-[#7C3AED] text-white rounded-lg text-xs font-semibold shadow-lg shadow-[#8B5CF6]/30 transition-all disabled:opacity-50"
            >
              {generatingOutline ? "Menyusun Outline..." : "Generate Cetak Biru"}
            </button>
          </div>
        </div>

        {#if generatedOutlineText}
          <div class="bg-[#121217] border border-[#272732] rounded-xl p-6 space-y-4">
            <div class="flex items-center justify-between">
              <h4 class="font-bold text-white text-xs">Hasil Outline AI:</h4>
              <div class="flex gap-2">
                <button onclick={planFromOutline} class="px-3 py-1 bg-[#10B981] hover:bg-[#059669] text-white rounded text-xs font-semibold">Jadikan bab-bab ➔</button>
                <button onclick={writeAll} class="px-3 py-1 bg-[#8B5CF6] hover:bg-[#7C3AED] text-white rounded text-xs font-semibold" title="Tulis semua bab yang masih berisi catatan">✨ Tulis semua bab</button>
              </div>
            </div>
            <div class="font-mono text-xs text-[#D1D5DB] whitespace-pre-wrap leading-relaxed bg-[#0A0A0C] p-4 rounded-lg border border-[#272732]">
              {generatedOutlineText}
            </div>
          </div>
        {/if}
      </div>
    {/if}
  </div>
</div>
