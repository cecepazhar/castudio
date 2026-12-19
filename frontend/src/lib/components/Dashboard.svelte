<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { goto } from "$app/navigation";
  import { call } from "$lib/api";
  import { connectInfo, type ConnectInfo } from "$lib/shorts";

  let d = $state<any>(null);
  let err = $state("");
  let rechecking = $state(false);
  let info = $state<ConnectInfo | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  // status colours are reserved for state and always shown with an icon + label
  const GOOD = "#0aac23", WARN = "#fbb315", CRIT = "#dc3c3d";
  const ACCENT = "#8b5cf6", TRACK = "#2e2346";

  const STAGE: Record<string, string> = {
    brief: "Brief", "script-review": "Review naskah", building: "Dibangun", "picture-ready": "Gambar siap", review: "Review final", approved: "Disetujui",
  };
  const STATE_LABEL: Record<string, string> = { queued: "Antre", running: "Berjalan", done: "Selesai", failed: "Gagal", cancelled: "Dibatalkan", interrupted: "Terputus" };
  const LANE_LABEL: Record<string, string> = { render: "Render", ai: "AI & suara", convert: "Konversi", light: "Ringan" };
  const STUDIO_LABEL: Record<string, string> = { shorts: "Shorts", ebook: "E-Book", deck: "Presentation", convert: "Convert", audio: "Audio", asset: "Aset", ai: "AI" };

  function compact(n: number | null | undefined): string {
    if (n == null) return "—";
    if (Math.abs(n) >= 1e6) return (n / 1e6).toFixed(1).replace(/\.0$/, "") + "M";
    if (Math.abs(n) >= 1e4) return (n / 1e3).toFixed(1).replace(/\.0$/, "") + "K";
    return n.toLocaleString("id-ID");
  }
  function bytes(n: number): string {
    if (!n) return "0 B";
    const u = ["B", "KB", "MB", "GB", "TB"]; let i = 0; let v = n;
    while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
    return `${v.toFixed(v >= 10 || i === 0 ? 0 : 1)} ${u[i]}`;
  }
  function ago(ms: number): string {
    if (!ms) return "—";
    const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
    if (s < 60) return `${s} dtk lalu`;
    if (s < 3600) return `${Math.round(s / 60)} mnt lalu`;
    if (s < 86400) return `${Math.round(s / 3600)} jam lalu`;
    return new Date(ms).toLocaleDateString("id-ID");
  }

  async function load(fresh = false) {
    try { d = await call("dashboard_stats", { fresh }); err = ""; }
    catch (e) { err = String(e); }
    const active = (d?.queue?.by_state?.running ?? 0) + (d?.queue?.by_state?.queued ?? 0);
    timer = setTimeout(() => load(true), active ? 1500 : 5000);
  }

  async function recheck() {
    rechecking = true;
    try { d = await call("dashboard_stats", { fresh: true, recheck: true }); } catch (e) { err = String(e); }
    rechecking = false;
  }

  async function cancelJob(id: string) { try { await call("queue_cancel", { id }); await load(true); } catch (e) { err = String(e); } }
  async function retryJob(id: string) { try { await call("queue_retry", { id }); await load(true); } catch (e) { err = String(e); } }

  onMount(async () => { await load(true); try { info = await connectInfo(); } catch { /* optional */ } });
  onDestroy(() => clearTimeout(timer));

  const active = $derived((d?.queue?.by_state?.running ?? 0) + (d?.queue?.by_state?.queued ?? 0));
  const rate = $derived(d?.queue?.success_rate_7d);
  const healthByStudio = $derived.by(() => {
    const g: Record<string, any[]> = {};
    for (const c of d?.health?.checks ?? []) (g[c.studio] ??= []).push(c);
    return g;
  });
  const saved = $derived(d?.convert?.bytes_in ? Math.round((1 - d.convert.bytes_out / d.convert.bytes_in) * 100) : null);
</script>

<div class="h-full overflow-auto p-5 text-[12px] text-[#D1D5DB] space-y-4">
  <div class="flex items-end gap-3">
    <div>
      <h1 class="text-[16px] font-bold text-white">Dashboard</h1>
      <div class="text-[#6B7280]">Semua studio, antrean, dan status alat. Data asli, diperbarui otomatis{d ? ` · ${ago(d.generated_at)}` : ""}.</div>
    </div>
    <div class="ml-auto flex gap-2">
      <button class="btn" onclick={() => load(true)}>Muat ulang</button>
      <button class="btn" disabled={rechecking} onclick={recheck}>{rechecking ? "Memeriksa alat…" : "Cek ulang alat"}</button>
    </div>
  </div>

  {#if err}<div class="text-red-300">{err}</div>{/if}

  {#if d}
    <!-- headline + stat tiles -->
    <div class="grid gap-3" style="grid-template-columns: 1.4fr repeat(4, 1fr);">
      <div class="card p-4">
        <div class="text-[#9CA3AF]">Job aktif di antrean</div>
        <div class="text-[48px] leading-none font-semibold text-white mt-1">{active}</div>
        <div class="text-[#9CA3AF] mt-2">{d.queue.by_state.running} berjalan · {d.queue.by_state.queued} antre{d.workers_here ? "" : " · worker tidak berjalan di proses ini"}</div>
      </div>
      <div class="card p-4"><div class="text-[#9CA3AF]">Sukses 7 hari</div><div class="text-[24px] font-semibold text-white mt-1">{rate == null ? "—" : `${Math.round(rate * 100)}%`}</div><div class="text-[#6B7280]">dari job yang selesai</div></div>
      <div class="card p-4"><div class="text-[#9CA3AF]">Selesai 24 jam</div><div class="text-[24px] font-semibold text-white mt-1">{compact(d.queue.done_24h)}</div><div class="text-[#6B7280]">{d.queue.failed_24h} gagal</div></div>
      <div class="card p-4"><div class="text-[#9CA3AF]">Aset CAForge siap</div><div class="text-[24px] font-semibold text-white mt-1">{compact((d.assets.by_media?.visual?.ready ?? 0) + (d.assets.by_media?.audio?.ready ?? 0))}</div><div class="text-[#6B7280]">dari {compact(d.assets.total)} · {d.assets.mounted ? "disk terpasang" : "disk dilepas"}</div></div>
      <div class="card p-4"><div class="text-[#9CA3AF]">Alat siap</div><div class="text-[24px] font-semibold text-white mt-1">{d.health.ok}/{d.health.total}</div><div class="text-[#6B7280]">dicek {ago(d.health.checked_at)}</div></div>
    </div>

    <!-- lanes -->
    <div class="card p-4">
      <div class="flex items-center mb-2"><div class="font-semibold text-white">Jalur antrean</div><div class="ml-auto text-[#6B7280]">batas job bersamaan per jalur (Pengaturan → <code>queue_limits</code>)</div></div>
      <div class="grid grid-cols-4 gap-4">
        {#each Object.entries(d.queue.lanes) as [lane, l]}
          {@const x = l as any}
          <div>
            <div class="flex"><span>{LANE_LABEL[lane] ?? lane}</span><span class="ml-auto text-[#9CA3AF]">{x.running}/{x.limit} berjalan{x.queued ? ` · ${x.queued} antre` : ""}</span></div>
            <div class="h-2 rounded-full mt-1 overflow-hidden" style="background:{TRACK}" title="{x.running} dari {x.limit} slot dipakai">
              <div class="h-full rounded-full" style="width:{Math.min(100, (x.running / Math.max(1, x.limit)) * 100)}%; background:{ACCENT}"></div>
            </div>
          </div>
        {/each}
      </div>
    </div>

    <div class="grid grid-cols-3 gap-3">
      <!-- active jobs -->
      <div class="card p-4 col-span-2">
        <div class="font-semibold text-white mb-2">Job aktif</div>
        {#if !d.active_jobs.length}
          <div class="text-[#6B7280]">Tidak ada job yang berjalan atau antre.</div>
        {:else}
          <table class="w-full">
            <thead class="text-[#6B7280] text-left"><tr><th class="py-1">Job</th><th>Jalur</th><th>Status</th><th class="w-40">Progres</th><th></th></tr></thead>
            <tbody>
              {#each d.active_jobs as j (j.id)}
                <tr class="border-t border-[#1F1F28]">
                  <td class="py-1.5 pr-2"><div class="text-white truncate max-w-[280px]">{j.title}</div><div class="text-[10px] text-[#6B7280]">{j.kind}{j.message ? ` · ${j.message}` : ""}</div></td>
                  <td>{LANE_LABEL[j.lane] ?? j.lane}</td>
                  <td>{STATE_LABEL[j.state] ?? j.state}</td>
                  <td>
                    <div class="h-2 rounded-full overflow-hidden" style="background:{TRACK}" title="{Math.round(j.progress * 100)}%">
                      <div class="h-full rounded-full" style="width:{Math.round(j.progress * 100)}%; background:{ACCENT}"></div>
                    </div>
                    <div class="text-[10px] text-[#9CA3AF] mt-0.5" style="font-variant-numeric: tabular-nums">{Math.round(j.progress * 100)}%</div>
                  </td>
                  <td class="text-right"><button class="text-[#9CA3AF] hover:text-white" onclick={() => cancelJob(j.id)}>Batalkan</button></td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
        {#if d.recent_failures.length}
          <div class="font-semibold text-white mt-4 mb-1">Gagal terakhir</div>
          {#each d.recent_failures as j (j.id)}
            <div class="flex items-start gap-2 py-1 border-t border-[#1F1F28]">
              <span style="color:{CRIT}" aria-hidden="true">✕</span>
              <div class="flex-1 min-w-0"><div class="text-white truncate">{j.title} <span class="text-[#6B7280]">· {ago(j.finished_at)}</span></div><div class="text-[10px] text-[#9CA3AF] truncate">Gagal: {j.message}</div></div>
              <button class="text-violet-300 hover:text-white" onclick={() => retryJob(j.id)}>Ulangi</button>
            </div>
          {/each}
        {/if}
      </div>

      <!-- health -->
      <div class="card p-4">
        <div class="font-semibold text-white mb-2">Status alat</div>
        {#each Object.entries(healthByStudio) as [studio, checks]}
          <div class="text-[10px] uppercase tracking-wide text-[#6B7280] mt-2">{STUDIO_LABEL[studio] ?? studio}</div>
          {#each checks as c}
            <div class="flex gap-2 py-0.5" title={c.detail}>
              <span style="color:{c.ok ? GOOD : WARN}" aria-hidden="true">{c.ok ? "✓" : "!"}</span>
              <span class="flex-1 truncate">{c.name}</span>
              <span class="text-[10px] {c.ok ? 'text-[#6B7280]' : 'text-[#D1D5DB]'}">{c.ok ? "Siap" : "Perlu diatur"}</span>
            </div>
          {/each}
        {/each}
      </div>
    </div>

    <!-- studios -->
    <div class="grid grid-cols-3 gap-3">
      <button class="card p-4 text-left hover:border-violet-500" onclick={() => goto("/shorts")}>
        <div class="font-semibold text-white">Shorts Studio</div>
        <div class="text-[24px] font-semibold text-white mt-1">{d.shorts.episodes} <span class="text-[12px] font-normal text-[#9CA3AF]">episode</span></div>
        <div class="text-[#9CA3AF]">{d.shorts.finished} jadi · {d.shorts.publish_packs} paket publikasi</div>
        <div class="mt-2 space-y-0.5">
          {#each Object.entries(d.shorts.by_stage) as [s, n]}<div class="flex"><span>{STAGE[s] ?? s}</span><span class="ml-auto" style="font-variant-numeric: tabular-nums">{n}</span></div>{/each}
        </div>
      </button>
      <button class="card p-4 text-left hover:border-violet-500" onclick={() => goto("/ebook")}>
        <div class="font-semibold text-white">E-Book Studio</div>
        <div class="text-[24px] font-semibold text-white mt-1">{d.ebook.chapters} <span class="text-[12px] font-normal text-[#9CA3AF]">bab</span></div>
        <div class="text-[#9CA3AF]">di {d.ebook.projects_with_chapters} proyek · {d.ebook_jobs.done ?? 0} build/terbit selesai</div>
      </button>
      <button class="card p-4 text-left hover:border-violet-500" onclick={() => goto("/presentation")}>
        <div class="font-semibold text-white">Presentation Studio</div>
        <div class="text-[24px] font-semibold text-white mt-1">{d.presentation.pitchdeck + d.presentation.proposal + d.presentation.spk} <span class="text-[12px] font-normal text-[#9CA3AF]">dokumen</span></div>
        <div class="text-[#9CA3AF]">{d.presentation.pitchdeck} pitch deck · {d.presentation.proposal} proposal · {d.presentation.spk} SPK</div>
      </button>
      <button class="card p-4 text-left hover:border-violet-500" onclick={() => goto("/audio")}>
        <div class="font-semibold text-white">Audio Studio</div>
        <div class="text-[24px] font-semibold text-white mt-1">{d.audio.jobs.done ?? 0} <span class="text-[12px] font-normal text-[#9CA3AF]">audio selesai</span></div>
        <div class="text-[#9CA3AF]">{d.audio.library?.items ?? 0} di pustaka · {d.audio.jobs.active ?? 0} aktif</div>
      </button>
      <button class="card p-4 text-left hover:border-violet-500" onclick={() => goto("/convert")}>
        <div class="font-semibold text-white">Convert Studio</div>
        <div class="text-[24px] font-semibold text-white mt-1">{compact(d.convert.files_converted)} <span class="text-[12px] font-normal text-[#9CA3AF]">file dikonversi</span></div>
        <div class="text-[#9CA3AF]">{d.convert.jobs ?? 0} batch{saved != null ? ` · ${bytes(d.convert.bytes_in)} → ${bytes(d.convert.bytes_out)} (${saved}% lebih kecil)` : ""}</div>
      </button>
      <button class="card p-4 text-left hover:border-violet-500" onclick={() => goto("/assets")}>
        <div class="font-semibold text-white">Asset Library</div>
        <div class="text-[24px] font-semibold text-white mt-1">{d.assets.by_media?.visual?.ready ?? 0} <span class="text-[12px] font-normal text-[#9CA3AF]">gambar</span> · {d.assets.by_media?.audio?.ready ?? 0} <span class="text-[12px] font-normal text-[#9CA3AF]">suara</span></div>
        <div class="text-[#9CA3AF] truncate">{d.assets.root ?? "CAAssets belum ditemukan"}{d.assets.inbox_pending ? ` · ${d.assets.inbox_pending} menunggu CAForge` : ""}</div>
      </button>
    </div>

    <div class="grid grid-cols-3 gap-3">
      <div class="card p-4">
        <div class="font-semibold text-white mb-1">Pemakaian AI (30 hari)</div>
        <div>{d.ai.runs_30d} panggilan · {d.ai.runs_7d} minggu ini{d.ai.failed_30d ? ` · ${d.ai.failed_30d} gagal` : ""}</div>
        {#each d.ai.by_model_30d as m}<div class="flex text-[#9CA3AF]"><span class="truncate">{m.model}</span><span class="ml-auto" style="font-variant-numeric: tabular-nums">{m.runs}</span></div>{/each}
      </div>
      <div class="card p-4">
        <div class="font-semibold text-white mb-1">Jadwal publikasi</div>
        {#if Object.keys(d.schedules.by_status).length}
          {#each Object.entries(d.schedules.by_status) as [s, n]}<div class="flex"><span>{s}</span><span class="ml-auto">{n}</span></div>{/each}
        {:else}<div class="text-[#6B7280]">Belum ada jadwal.</div>{/if}
        {#each d.schedules.upcoming as u}<div class="text-[10px] text-[#9CA3AF]">{u.platform} · {new Date(u.at * (u.at < 1e12 ? 1000 : 1)).toLocaleString("id-ID")}</div>{/each}
      </div>
      <div class="card p-4">
        <div class="font-semibold text-white mb-1">Penyimpanan & koneksi agent</div>
        <div class="flex"><span>Shorts</span><span class="ml-auto">{bytes(d.storage.shorts_bytes)}</span></div>
        <div class="flex"><span>Ekspor</span><span class="ml-auto">{bytes(d.storage.exports_bytes)}</span></div>
        <div class="flex"><span>Hasil konversi</span><span class="ml-auto">{bytes(d.storage.convert_bytes)}</span></div>
        {#if info}<div class="mt-2 text-[10px] text-[#9CA3AF] break-all">MCP HTTP: <code class="select-text">{info.mcp_http_url}</code> · {info.tools} tool · stdio: <code class="select-text">{info.mcp_command}</code></div>{/if}
      </div>
    </div>
  {:else if !err}
    <div class="text-[#6B7280]">Memuat…</div>
  {/if}
</div>

<style>
  .card { background: #111116; border: 1px solid #272732; border-radius: 8px; }
</style>
