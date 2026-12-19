<script lang="ts">
  import { onMount } from "svelte";
  import { call, allowAssetsDir } from "$lib/api";
  import { fileUrl } from "$lib/shorts";

  type AssetRow = {
    id: string; ref: string; media: "visual" | "audio"; kind: string; group: string; name_en: string; name_id: string;
    status: string; source: string; used_by: string[]; spec: string; ready: boolean; variants: string[]; file: string | null; ext: string | null; origin: string | null;
  };
  type Status = {
    root: string | null; mounted: boolean; from: string; total: number | null; inbox_pending: number; indexed_at: number | null;
    by_media: Record<string, { total: number; ready: number; files: number; ready_by_kind: Record<string, number> }>;
  };

  let st = $state<Status | null>(null);
  let rows = $state<AssetRow[]>([]);
  let total = $state(0);
  let q = $state("");
  let media = $state<"" | "visual" | "audio">("visual");
  let kind = $state("");
  let usedBy = $state("");
  let readyOnly = $state(true);
  let offset = $state(0);
  const LIMIT = 60;
  let sel = $state<any>(null);
  let err = $state("");
  let note = $state("");
  let busy = $state(false);
  let rootInput = $state("");

  const KINDS: Record<string, string[]> = {
    visual: ["object", "sheet", "icon", "tile", "ui", "fx", "illustration", "portrait", "store"],
    audio: ["sfx", "ambience", "music", "stinger", "recorded"],
  };
  const PROJECTS = ["lereng", "satwantara", "nusantara-lib", "cacalm", "izzah"];

  async function loadStatus() {
    st = await call<Status>("asset_status");
    if (st?.root && st.mounted) await allowAssetsDir(st.root).catch(() => {});
  }

  async function search(reset = true) {
    if (reset) offset = 0;
    err = "";
    try {
      const r = await call<{ total: number; assets: AssetRow[] }>("asset_search", {
        q, media, kind, used_by: usedBy, ready: readyOnly ? true : undefined, offset, limit: LIMIT,
      });
      rows = r.assets; total = r.total;
    } catch (e) { err = String(e); rows = []; total = 0; }
  }

  async function open(a: AssetRow) {
    try { sel = await call("asset_get", { id: a.id }); } catch (e) { err = String(e); }
  }

  async function refresh() {
    busy = true; err = ""; note = "";
    try {
      const r = await call<{ assets: number; ready: number; csv_files: number }>("asset_refresh");
      note = `Dibaca ulang: ${r.assets} aset di ${r.csv_files} file katalog, ${r.ready} punya file.`;
      await loadStatus(); await search();
    } catch (e) { err = String(e); } finally { busy = false; }
  }

  async function setRoot() {
    try { await call("asset_set_root", { root: rootInput.trim() }); await loadStatus(); await search(); note = rootInput.trim() ? "Folder aset diatur." : "Kembali ke pengaturan CAForge."; }
    catch (e) { err = String(e); }
  }

  function copy(text: string) { navigator.clipboard?.writeText(text); note = "Disalin."; }

  onMount(async () => {
    try { await loadStatus(); await search(); } catch (e) { err = String(e); }
  });

  const pages = $derived(Math.max(1, Math.ceil(total / LIMIT)));
</script>

<div class="h-full flex flex-col gap-3 p-4 text-[12px] text-[#D1D5DB]">
  <div class="flex items-center gap-3">
    <h1 class="text-[15px] font-bold text-white">Asset Library <span class="text-[#6B7280] font-normal">· CAForge</span></h1>
    {#if st}
      <span class="px-2 py-0.5 rounded border {st.mounted ? 'border-emerald-700 text-emerald-300' : 'border-amber-700 text-amber-300'}">
        {st.mounted ? "Disk terpasang" : "Disk tidak terpasang"}
      </span>
      <span class="text-[#9CA3AF] truncate">{st.root ?? "folder CAAssets belum ditemukan"}</span>
      {#if st.by_media.visual}<span class="text-[#9CA3AF]">🖼 {st.by_media.visual.ready}/{st.by_media.visual.total}</span>{/if}
      {#if st.by_media.audio}<span class="text-[#9CA3AF]">🔊 {st.by_media.audio.ready}/{st.by_media.audio.total}</span>{/if}
      {#if st.inbox_pending}<span class="text-violet-300">{st.inbox_pending} menunggu diimpor CAForge</span>{/if}
    {/if}
    <div class="ml-auto flex gap-2">
      <button class="btn" disabled={busy} onclick={refresh}>{busy ? "Membaca…" : "Baca ulang"}</button>
    </div>
  </div>

  {#if st && !st.root}
    <div class="rounded border border-[#272732] p-3 space-y-2">
      <div>Folder <code>CAAssets</code> belum ditemukan. Pasang disk aset, atau tulis foldernya:</div>
      <div class="flex gap-2"><input class="inp flex-1" bind:value={rootInput} placeholder="E:\CAAssets" /><button class="btn-primary" onclick={setRoot}>Pakai</button></div>
    </div>
  {/if}

  <div class="flex flex-wrap gap-2 items-center">
    <input class="inp" style="width: 16rem" placeholder="Cari: kucing, rain, rumah…" bind:value={q} onkeydown={(e) => e.key === "Enter" && search()} />
    <select class="inp" style="width: 11rem" bind:value={media} onchange={() => { kind = ""; search(); }}>
      <option value="">Semua media</option><option value="visual">Gambar</option><option value="audio">Suara</option>
    </select>
    <select class="inp" style="width: 11rem" bind:value={kind} onchange={() => search()}>
      <option value="">Semua jenis</option>
      {#each media ? KINDS[media] : [...KINDS.visual, ...KINDS.audio] as k}<option value={k}>{k}</option>{/each}
    </select>
    <select class="inp" style="width: 11rem" bind:value={usedBy} onchange={() => search()}>
      <option value="">Semua proyek</option>{#each PROJECTS as p}<option value={p}>{p}</option>{/each}
    </select>
    <label class="flex items-center gap-1"><input type="checkbox" bind:checked={readyOnly} onchange={() => search()} /> hanya yang punya file</label>
    <button class="btn-primary" onclick={() => search()}>Cari</button>
    <span class="text-[#6B7280]">{total} aset</span>
  </div>

  {#if err}<div class="text-red-300">{err}</div>{/if}
  {#if note}<div class="text-emerald-300">{note}</div>{/if}

  <div class="flex-1 min-h-0 flex gap-3">
    <div class="flex-1 overflow-auto">
      <div class="grid gap-2" style="grid-template-columns: repeat(auto-fill, minmax(120px, 1fr));">
        {#each rows as a (a.id)}
          <button class="text-left rounded border p-2 hover:border-violet-500 {sel?.id === a.id ? 'border-violet-500' : 'border-[#272732]'} bg-[#111116]" onclick={() => open(a)}>
            <div class="h-[88px] flex items-center justify-center bg-[#0A0A0C] rounded mb-1 overflow-hidden">
              {#if a.media === "visual" && a.file && st?.mounted}
                <img src={fileUrl(a.file)} alt={a.name_en} class="max-h-full max-w-full object-contain" style="image-rendering: pixelated;" loading="lazy" />
              {:else}
                <span class="text-2xl">{a.media === "audio" ? "🔊" : "🖼"}</span>
              {/if}
            </div>
            <div class="truncate text-white text-[11px]">{a.name_id || a.name_en || a.id}</div>
            <div class="truncate text-[10px] text-[#6B7280]">{a.kind}{a.variants.length ? ` · ${a.variants.length} varian` : ""}{a.origin === "take" ? " · take" : ""}</div>
          </button>
        {/each}
      </div>
      {#if pages > 1}
        <div class="flex gap-2 items-center mt-3">
          <button class="btn" disabled={offset === 0} onclick={() => { offset = Math.max(0, offset - LIMIT); search(false); }}>‹</button>
          <span>{Math.floor(offset / LIMIT) + 1} / {pages}</span>
          <button class="btn" disabled={offset + LIMIT >= total} onclick={() => { offset += LIMIT; search(false); }}>›</button>
        </div>
      {/if}
    </div>

    {#if sel}
      <aside class="w-80 shrink-0 overflow-auto rounded border border-[#272732] p-3 space-y-2 bg-[#111116]">
        <div class="flex items-start gap-2">
          <div class="flex-1">
            <div class="text-white font-bold">{sel.name_id || sel.name_en}</div>
            <div class="text-[#9CA3AF]">{sel.name_en}</div>
          </div>
          <button class="text-[#6B7280] hover:text-white" onclick={() => (sel = null)}>✕</button>
        </div>
        {#each sel.paths as p}
          {#if sel.media === "visual"}
            <img src={fileUrl(p.path)} alt={p.variant} class="w-full bg-[#0A0A0C] rounded" style="image-rendering: pixelated;" />
          {:else}
            <audio controls src={fileUrl(p.path)} class="w-full"></audio>
          {/if}
          <div class="text-[10px] text-[#6B7280] break-all">{p.variant ? `${p.variant} · ` : ""}{p.origin} · {(p.bytes / 1024).toFixed(1)} KB</div>
        {/each}
        <table class="w-full text-[11px]">
          <tbody>
            <tr><td class="text-[#6B7280] pr-2">Rujukan</td><td><code class="select-text">{sel.ref}</code> <button class="text-violet-300" onclick={() => copy(sel.ref)}>salin</button></td></tr>
            <tr><td class="text-[#6B7280] pr-2">Jenis</td><td>{sel.media} · {sel.kind} · {sel.group}</td></tr>
            <tr><td class="text-[#6B7280] pr-2">Status</td><td>{sel.status}</td></tr>
            <tr><td class="text-[#6B7280] pr-2">Proyek</td><td>{sel.used_by.join(", ") || "—"}</td></tr>
            {#if sel.spec}<tr><td class="text-[#6B7280] pr-2">Spesifikasi</td><td>{sel.spec}</td></tr>{/if}
            <tr><td class="text-[#6B7280] pr-2">Sumber</td><td>{sel.source || "—"}</td></tr>
            <tr><td class="text-[#6B7280] pr-2">Katalog</td><td class="break-all">{sel.csv}</td></tr>
          </tbody>
        </table>
        <div class="rounded border border-[#272732] p-2 text-[11px]"><b>Lisensi:</b> {sel.licence}</div>
        {#if sel.prompt}<details><summary class="cursor-pointer text-[#9CA3AF]">Prompt</summary><div class="text-[11px] mt-1 select-text">{sel.prompt}</div></details>{/if}
        {#if sel.paths[0]}<button class="btn w-full" onclick={() => copy(sel.paths[0].path)}>Salin path file</button>{/if}
        <div>
          <div class="text-[#6B7280]">Dipakai di CAStudio ({sel.uses.length})</div>
          {#each sel.uses.slice(0, 8) as u}<div class="text-[10px] truncate">{u.used_in} · {u.target_id || "—"} · {new Date(u.at).toLocaleString()}</div>{/each}
        </div>
      </aside>
    {/if}
  </div>
</div>
