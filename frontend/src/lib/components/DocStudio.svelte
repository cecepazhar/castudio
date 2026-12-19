<script lang="ts">
  import { untrack } from "svelte";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import {
    pitchList, pitchStarter, pitchSetTemplate, pitchInventory, pitchClone, pitchRender, pitchExport, pitchOpen,
    docBrandGet, docBrandSave, deleteDocument, getDocument, updateDocument,
    type DocInfo, type DocBrand, type Document, type PitchKind, type PitchInventory,
  } from "$lib/api";
  import ContentBuilder from "./ContentBuilder.svelte";

  // One studio for a family of branded documents: the pitch deck, or the proposal and its SPK.
  let { projectId, kinds, heading, focus }: { projectId?: string; kinds: { key: PitchKind; label: string; noun: string }[]; heading: string; focus?: { kind: PitchKind; id?: string; n: number } } = $props();

  let picked = $state<PitchKind | null>(null);
  const kind = $derived<PitchKind>(picked && kinds.some((k) => k.key === picked) ? picked : kinds[0].key);
  const noun = $derived(kinds.find((k) => k.key === kind)?.noun ?? "dokumen");

  let docs = $state<DocInfo[]>([]);
  let selId = $state<string | null>(null);
  let selDoc = $state<Document | null>(null);
  let tab = $state<"edit" | "preview">("edit");
  let html = $state("");
  let busy = $state("");
  let err = $state("");
  let note = $state<{ text: string; path?: string } | null>(null);

  const masters = $derived(docs.filter((d) => d.template));
  const others = $derived(docs.filter((d) => !d.template));
  const sel = $derived(docs.find((d) => d.id === selId) ?? null);

  async function refresh(keepSel = true) {
    if (!projectId) { docs = []; return; }
    try {
      docs = await pitchList(projectId, kind);
      if (!keepSel || !docs.some((d) => d.id === selId)) await select(docs[0]?.id ?? null);
    } catch (e) { err = String(e); }
  }

  async function select(id: string | null) {
    selId = id; tab = "edit"; html = ""; note = null;
    selDoc = id ? await getDocument(id).catch(() => null) : null;
  }

  $effect(() => { void projectId; void kind; untrack(() => refresh(false)); });
  // the gallery asks for a kind (and a document) to be shown
  $effect(() => {
    const f = focus;
    if (!f) return;
    untrack(async () => {
      picked = f.kind;
      await refresh(false);
      if (f.id) await select(f.id);
    });
  });

  async function act<T>(label: string, f: () => Promise<T>): Promise<T | undefined> {
    busy = label; err = "";
    try { return await f(); } catch (e) { err = String(e); } finally { busy = ""; }
  }

  async function newMaster() {
    if (!projectId) return;
    const title = prompt(`Judul master ${noun} baru:`, `Master ${noun}`);
    if (!title) return;
    const d = await act("Membuat master", () => pitchStarter(projectId!, kind, title));
    if (d) { await refresh(); await select(d.id); }
  }

  async function toggleTemplate() {
    if (!sel) return;
    const d = await act("Mengubah", () => pitchSetTemplate(sel.id, !sel.template));
    if (d) await refresh();
  }

  async function rename() {
    if (!sel) return;
    const title = prompt("Judul baru:", sel.title);
    if (!title || title === sel.title) return;
    if (await act("Mengganti judul", () => updateDocument(sel.id, { title }))) { await refresh(); await select(sel.id); }
  }

  async function remove() {
    if (!sel || !confirm(`Hapus "${sel.title}"? Ini tidak bisa dibatalkan.`)) return;
    if ((await act("Menghapus", () => deleteDocument(sel!.id))) !== undefined) { selId = null; await refresh(false); }
  }

  // ---- preview and export ----
  async function showPreview() {
    if (!sel) return;
    tab = "preview";
    const h = await act("Menyusun pratinjau", () => pitchRender(sel!.id));
    if (h) html = h;
  }

  async function exportAs(format: "html" | "pdf" | "pptx") {
    if (!sel) return;
    const p = await act(format === "pdf" ? "Mencetak PDF" : format === "pptx" ? "Membuat PPTX" : "Mengekspor HTML", () => pitchExport(sel!.id, format));
    if (p) note = { text: `Tersimpan: ${p}`, path: p };
  }

  // preview scale: the page is laid out at its natural width and shrunk to fit the pane
  let paneW = $state(900);
  let paneH = $state(600);
  const natural = $derived(kind === "pitchdeck" ? 1330 : 860);
  const scale = $derived(Math.min(1, Math.max(0.3, (paneW - 24) / natural)));

  // ---- clone ----
  let showClone = $state(false);
  let inv = $state<PitchInventory | null>(null);
  let cloneTitle = $state("");
  let cloneVars = $state<Record<string, string>>({});
  let brief = $state("");
  let asTemplate = $state(false);

  async function openClone() {
    if (!sel) return;
    const i = await act("Membaca variabel", () => pitchInventory(sel!.id));
    if (!i) return;
    inv = i;
    cloneVars = Object.fromEntries(i.vars.map((v) => [v.name, ""]));
    cloneTitle = `${sel.title} – `;
    brief = ""; asTemplate = false; showClone = true;
  }

  async function doClone() {
    if (!sel) return;
    const r = await act(brief.trim() ? "Menyalin dan menyesuaikan dengan AI" : "Menyalin", () => pitchClone(sel!.id, cloneTitle, $state.snapshot(cloneVars), brief, asTemplate));
    if (!r) return;
    showClone = false;
    await refresh();
    await select(r.doc.id);
    if (r.ai_error) note = { text: `Salinan dibuat, tetapi AI tidak mengubahnya: ${r.ai_error}` };
  }

  // ---- brand ----
  let showBrand = $state(false);
  let brand = $state<DocBrand | null>(null);
  let brandScope = $state<"global" | "project">("global");

  async function openBrand() {
    brand = await act("Membaca brand", () => docBrandGet(brandScope === "project" ? projectId : undefined)) ?? null;
    showBrand = !!brand;
  }
  async function switchScope(s: "global" | "project") {
    brandScope = s;
    brand = await act("Membaca brand", () => docBrandGet(s === "project" ? projectId : undefined)) ?? brand;
  }
  async function saveBrand() {
    if (!brand) return;
    const ok = await act("Menyimpan brand", () => docBrandSave($state.snapshot(brand!) as DocBrand, brandScope === "project" ? projectId : undefined).then(() => true));
    if (ok) { showBrand = false; if (tab === "preview") await showPreview(); }
  }
  async function pickLogo() {
    const f = await openDialog({ multiple: false, filters: [{ name: "Gambar", extensions: ["png", "jpg", "jpeg", "svg", "webp"] }] });
    if (typeof f === "string" && brand) brand.logo_path = f;
  }

  const ago = (t: number) => new Date(t).toLocaleDateString("id-ID", { day: "numeric", month: "short" });
</script>

<div class="h-full flex min-h-0 text-xs bg-[#0A0A0C]">
  <!-- List -->
  <aside class="w-64 shrink-0 border-r border-[#272732] flex flex-col min-h-0">
    <div class="p-3 border-b border-[#272732] flex items-center gap-2">
      <div class="font-bold text-white text-sm flex-1">{heading}</div>
      <button class="p-1.5 rounded hover:bg-[#1E1E28] text-[#9CA3AF] hover:text-white" title="Brand: warna, font, logo, kontak, penandatangan" onclick={openBrand}>🎨</button>
    </div>
    {#if kinds.length > 1}
      <div class="p-2 flex gap-1">
        {#each kinds as k}
          <button class="flex-1 px-2 py-1 rounded-lg border {kind === k.key ? 'border-[#8B5CF6] bg-[#8B5CF6]/15 text-white' : 'border-[#272732] text-[#9CA3AF] hover:text-white'}" onclick={() => (picked = k.key)}>{k.label}</button>
        {/each}
      </div>
    {/if}
    <div class="px-3 pb-2">
      <button class="w-full px-2.5 py-1.5 rounded-lg bg-[#8B5CF6] hover:bg-[#7C3AED] text-white font-semibold disabled:opacity-50" disabled={!projectId || !!busy} onclick={newMaster}>+ Master {noun} baru</button>
    </div>
    <div class="flex-1 overflow-y-auto px-2 pb-3 space-y-3">
      {#each [["Master (untuk di-clone)", masters], ["Dokumen", others]] as [label, list]}
        {#if (list as DocInfo[]).length}
          <div>
            <div class="px-1 pb-1 text-[10px] uppercase tracking-wider text-[#6B7280]">{label}</div>
            {#each list as DocInfo[] as d}
              <button class="w-full text-left px-2.5 py-2 rounded-xl {selId === d.id ? 'bg-[#8B5CF6]/15 text-white' : 'hover:bg-[#18181F] text-[#D1D5DB]'}" onclick={() => select(d.id)}>
                <div class="font-medium truncate">{d.template ? "⭐ " : ""}{d.title}</div>
                <div class="mt-0.5 text-[10px] text-[#6B7280] truncate">
                  {d.units} {d.doc_type === "pitchdeck" ? "slide" : "bagian"} · {ago(d.updated_at)}{d.cloned_from_title ? ` · dari ${d.cloned_from_title}` : ""}
                </div>
              </button>
            {/each}
          </div>
        {/if}
      {/each}
      {#if !docs.length}
        <div class="p-3 text-[#6B7280] leading-relaxed">
          {projectId ? `Belum ada ${noun}. Buat master dulu: susun satu kali dengan brand Anda, lalu clone untuk tiap klien atau kesempatan.` : "Pilih proyek dulu."}
        </div>
      {/if}
    </div>
  </aside>

  <!-- Work area -->
  <section class="flex-1 min-w-0 flex flex-col min-h-0">
    {#if sel && selDoc}
      <div class="shrink-0 border-b border-[#272732] bg-[#121217] px-4 py-2 flex items-center gap-2 flex-wrap">
        <div class="flex items-center bg-[#18181F] border border-[#272732] rounded-lg p-0.5">
          <button class="px-3 py-1 rounded-md font-medium {tab === 'edit' ? 'bg-[#8B5CF6] text-white' : 'text-[#9CA3AF] hover:text-white'}" onclick={() => (tab = "edit")}>Edit</button>
          <button class="px-3 py-1 rounded-md font-medium {tab === 'preview' ? 'bg-[#8B5CF6] text-white' : 'text-[#9CA3AF] hover:text-white'}" onclick={showPreview}>Pratinjau</button>
        </div>
        <button class="btn" disabled={!!busy} onclick={openClone} title="Salin dokumen ini untuk klien atau kesempatan baru">⧉ Clone &amp; ubah</button>
        <button class="btn" disabled={!!busy} onclick={toggleTemplate}>{sel.template ? "Lepas status master" : "Jadikan master"}</button>
        <button class="btn" disabled={!!busy} onclick={rename}>✎ Judul</button>
        <button class="btn text-[#F87171]" disabled={!!busy} onclick={remove}>Hapus</button>
        <div class="flex-1"></div>
        <button class="btn" disabled={!!busy} onclick={() => exportAs("html")}>HTML</button>
        <button class="btn" disabled={!!busy} onclick={() => exportAs("pptx")} title="PowerPoint yang teksnya bisa diedit">PPTX</button>
        <button class="btn-primary" disabled={!!busy} onclick={() => exportAs("pdf")}>Ekspor PDF</button>
      </div>
      {#if busy || err || note}
        <div class="shrink-0 px-4 py-2 border-b border-[#272732] space-y-1">
          {#if busy}<div class="text-amber-300">⏳ {busy}…</div>{/if}
          {#if err}<div class="text-[#F87171] whitespace-pre-wrap">{err}</div>{/if}
          {#if note}
            <div class="text-[#34D399] flex gap-2 items-center">
              <span class="flex-1 break-all">{note.text}</span>
              {#if note.path}<button class="btn" onclick={() => pitchOpen(note!.path!).catch((e) => (err = String(e)))}>Buka</button>{/if}
              <button class="text-[#6B7280] hover:text-white" onclick={() => (note = null)}>✕</button>
            </div>
          {/if}
        </div>
      {/if}

      <div class="flex-1 min-h-0 flex flex-col" bind:clientWidth={paneW} bind:clientHeight={paneH}>
        {#if tab === "edit"}
          {#key selDoc.id}
            <ContentBuilder activeDoc={selDoc} {projectId} />
          {/key}
        {:else}
          <div class="flex-1 min-h-0 overflow-auto bg-[#1b1b22]">
            {#if html}
              <div style="width:{natural * scale}px;height:{(paneH / scale) * scale}px;margin:0 auto">
                <iframe title="Pratinjau" sandbox="" srcdoc={html} class="border-0 bg-transparent" style="width:{natural}px;height:{paneH / scale}px;transform:scale({scale});transform-origin:top left"></iframe>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {:else}
      <div class="flex-1 flex items-center justify-center p-10 text-center text-[#6B7280]">
        <div class="max-w-sm space-y-2">
          <div class="text-3xl">{kind === "pitchdeck" ? "📊" : "📄"}</div>
          <div class="text-[#D1D5DB] font-semibold">Susun sekali, clone berkali-kali</div>
          <div class="leading-relaxed">Buat master {noun} dengan brand Anda (🎨), edit isinya, lalu pakai <b>Clone &amp; ubah</b> untuk tiap klien: variabel <code>{"{{klien}}"}</code> terisi, dan AI boleh menyesuaikan kalimatnya.</div>
        </div>
      </div>
    {/if}
  </section>
</div>

<!-- Clone dialog -->
{#if showClone && sel}
  <div class="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-4" role="presentation" onclick={(e) => { if (e.target === e.currentTarget) showClone = false; }}>
    <div class="w-full max-w-lg max-h-[90vh] overflow-y-auto rounded-2xl bg-[#121217] border border-[#272732] p-5 space-y-3 text-xs" role="dialog" aria-modal="true" aria-label="Clone dokumen">
      <div class="font-bold text-white text-sm">Clone dari “{sel.title}”</div>
      <label class="block"><span class="lbl">Judul salinan</span><input class="inp" bind:value={cloneTitle} /></label>
      {#if inv?.vars.length}
        <div class="space-y-2">
          <div class="lbl">Variabel di dokumen ini</div>
          {#each inv.vars as v}
            <label class="block"><span class="text-[#D1D5DB]">{v.name}</span> <span class="text-[#6B7280]">· {v.count}×</span><input class="inp" placeholder={`isi {{${v.name}}}`} bind:value={cloneVars[v.name]} /></label>
          {/each}
        </div>
      {:else}
        <div class="text-[#6B7280]">Tidak ada variabel <code>{"{{...}}"}</code>; salinan akan sama dengan aslinya.</div>
      {/if}
      {#if inv?.placeholders.length}
        <div class="text-[#6B7280]">{inv.placeholders.length} petunjuk <code>[ISI: …]</code> tersisa; bisa diisi di editor atau lewat AI.</div>
      {/if}
      <label class="block">
        <span class="lbl">Minta AI menyesuaikan (opsional)</span>
        <textarea class="inp h-24" placeholder="Mis. klien: klinik gigi 3 cabang, butuh sistem antrean; fokus hemat waktu staf; anggaran Rp 40 juta." bind:value={brief}></textarea>
        <span class="text-[10px] text-[#6B7280]">AI hanya mengubah kalimat, tidak menambah angka atau klaim di luar yang Anda tulis. Struktur slide/pasal tetap.</span>
      </label>
      <label class="flex items-center gap-2 text-[#D1D5DB]"><input type="checkbox" bind:checked={asTemplate} /> Jadikan master baru (varian brand/segmen)</label>
      <div class="flex gap-2 justify-end pt-1">
        <button class="btn" onclick={() => (showClone = false)}>Batal</button>
        <button class="btn-primary" disabled={!cloneTitle.trim() || !!busy} onclick={doClone}>{busy || "Buat salinan"}</button>
      </div>
    </div>
  </div>
{/if}

<!-- Brand dialog -->
{#if showBrand && brand}
  <div class="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-4" role="presentation" onclick={(e) => { if (e.target === e.currentTarget) showBrand = false; }}>
    <div class="w-full max-w-2xl max-h-[90vh] overflow-y-auto rounded-2xl bg-[#121217] border border-[#272732] p-5 space-y-3 text-xs" role="dialog" aria-modal="true" aria-label="Brand dokumen">
      <div class="flex items-center gap-2">
        <div class="font-bold text-white text-sm flex-1">Brand dokumen</div>
        <div class="flex gap-1">
          {#each [["global", "Semua proyek"], ["project", "Proyek ini"]] as [k, l]}
            <button class="px-2.5 py-1 rounded-lg border {brandScope === k ? 'border-[#8B5CF6] bg-[#8B5CF6]/15 text-white' : 'border-[#272732] text-[#9CA3AF]'}" disabled={k === "project" && !projectId} onclick={() => switchScope(k as "global" | "project")}>{l}</button>
          {/each}
        </div>
      </div>
      <div class="grid grid-cols-2 gap-3">
        <label><span class="lbl">Nama brand</span><input class="inp" bind:value={brand.name} /></label>
        <label><span class="lbl">Tagline</span><input class="inp" bind:value={brand.tagline} /></label>
        <label class="col-span-2"><span class="lbl">Logo (png, jpg, svg)</span>
          <div class="flex gap-2"><input class="inp" bind:value={brand.logo_path} placeholder="C:\\brand\\logo.png" /><button class="btn shrink-0" onclick={pickLogo}>Pilih…</button></div>
        </label>
        <label><span class="lbl">Warna utama</span><input class="inp h-8" type="color" bind:value={brand.color_primary} /></label>
        <label><span class="lbl">Warna aksen</span><input class="inp h-8" type="color" bind:value={brand.color_accent} /></label>
        <label><span class="lbl">Warna teks</span><input class="inp h-8" type="color" bind:value={brand.color_ink} /></label>
        <label><span class="lbl">Latar</span><input class="inp h-8" type="color" bind:value={brand.color_bg} /></label>
        <label><span class="lbl">Font judul</span><input class="inp" bind:value={brand.font_heading} placeholder="Segoe UI" /></label>
        <label><span class="lbl">Font isi</span><input class="inp" bind:value={brand.font_body} placeholder="Segoe UI" /></label>
        <div class="col-span-2 text-[10px] text-[#6B7280] -mt-1">Font harus terpasang di komputer ini agar tampil di PDF; yang tidak ditemukan diganti font sistem.</div>
        <label><span class="lbl">Email</span><input class="inp" bind:value={brand.email} /></label>
        <label><span class="lbl">Telepon / WhatsApp</span><input class="inp" bind:value={brand.phone} /></label>
        <label><span class="lbl">Website</span><input class="inp" bind:value={brand.website} /></label>
        <label><span class="lbl">Alamat</span><input class="inp" bind:value={brand.address} /></label>
        <label><span class="lbl">Penandatangan / penyedia</span><input class="inp" bind:value={brand.signer} /></label>
        <label><span class="lbl">Jabatan</span><input class="inp" bind:value={brand.signer_title} /></label>
        <label class="col-span-2"><span class="lbl">Teks footer (kosong = nama brand)</span><input class="inp" bind:value={brand.footer} /></label>
      </div>
      <div class="text-[10px] text-[#6B7280] leading-relaxed">
        Variabel otomatis dari brand, bisa dipakai di teks mana pun: <code>{"{{brand}} {{tagline}} {{email}} {{phone}} {{website}} {{address}} {{signer}} {{signer_title}} {{kontak}} {{tanggal}}"}</code>. Ganti brand di sini, semua dokumen ikut berubah saat dirender.
      </div>
      <div class="flex gap-2 justify-end">
        <button class="btn" onclick={() => (showBrand = false)}>Batal</button>
        <button class="btn-primary" disabled={!!busy} onclick={saveBrand}>Simpan brand</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .lbl { display: block; margin-bottom: 4px; color: #9ca3af; }
  .inp { width: 100%; background: #18181f; border: 1px solid #272732; border-radius: 8px; padding: 6px 10px; color: #fff; outline: none; }
  .inp:focus { border-color: #8b5cf6; }
  .btn { padding: 5px 10px; border-radius: 8px; border: 1px solid #272732; background: #18181f; color: #d1d5db; }
  .btn:hover:not(:disabled) { color: #fff; background: #1e1e28; }
  .btn:disabled, .btn-primary:disabled { opacity: 0.5; }
  .btn-primary { padding: 5px 12px; border-radius: 8px; background: #8b5cf6; color: #fff; font-weight: 600; }
  .btn-primary:hover:not(:disabled) { background: #7c3aed; }
  code { background: #18181f; padding: 0 4px; border-radius: 4px; }
</style>
