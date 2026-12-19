<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import DocStudio from "./DocStudio.svelte";
  import { call, type PitchKind } from "$lib/api";
  import { projectStore } from "$lib/stores/projectStore.svelte";

  // Presentation Studio: one place for pitch decks, proposals and SPKs, with a template gallery on top.
  type Builtin = { key: PitchKind; kind: PitchKind; name: string; description: string; units: number };
  type Mine = { id: string; kind: PitchKind; title: string; project_id: string; project: string; units: number };
  const KINDS: { key: PitchKind; label: string; noun: string }[] = [
    { key: "pitchdeck", label: "Pitch deck", noun: "pitch deck" },
    { key: "proposal", label: "Proposal", noun: "proposal" },
    { key: "spk", label: "SPK", noun: "SPK" },
  ];
  const ICON: Record<string, string> = { pitchdeck: "📊", proposal: "📄", spk: "✍️" };

  let builtin = $state<Builtin[]>([]);
  let mine = $state<Mine[]>([]);
  let showGallery = $state(true);
  let focus = $state<{ kind: PitchKind; id?: string; n: number } | undefined>(undefined);
  let err = $state("");
  let n = 0;
  const projectId = $derived(projectStore.activeProject?.id);

  async function loadGallery() {
    try { const g = await call<{ builtin: Builtin[]; templates: Mine[] }>("deck_gallery"); builtin = g.builtin; mine = g.templates; } catch (e) { err = String(e); }
  }

  async function useBuiltin(b: Builtin) {
    if (!projectId) { err = "Pilih proyek dulu (menu Proyek & Dokumen)."; return; }
    const title = prompt(`Judul master ${b.name}:`, `Master ${b.name}`);
    if (!title) return;
    try {
      const d = await call<{ id: string }>("deck_starter", { project_id: projectId, kind: b.kind, title });
      focus = { kind: b.kind, id: d.id, n: ++n };
      showGallery = false;
      loadGallery();
    } catch (e) { err = String(e); }
  }

  function openMine(t: Mine) {
    if (t.project_id !== projectId) { err = `Template "${t.title}" ada di proyek ${t.project}. Buka proyek itu untuk memakainya.`; return; }
    focus = { kind: t.kind, id: t.id, n: ++n };
    showGallery = false;
  }

  onMount(() => {
    loadGallery();
    const k = page.url.searchParams.get("kind") as PitchKind | null;
    if (k && KINDS.some((x) => x.key === k)) { focus = { kind: k, n: ++n }; showGallery = false; }
  });
</script>

<div class="h-full flex flex-col min-h-0 bg-[#0A0A0C] text-xs text-[#D1D5DB]">
  <div class="px-4 py-2 border-b border-[#272732] flex items-center gap-3">
    <div class="font-bold text-white text-sm">Presentation Studio</div>
    <div class="text-[#6B7280]">Pitch deck, proposal, dan SPK ber-brand · ekspor PDF dan PPTX</div>
    <button class="ml-auto btn" onclick={() => (showGallery = !showGallery)}>{showGallery ? "Sembunyikan galeri" : "🗂 Galeri template"}</button>
  </div>
  {#if err}<div class="px-4 py-1.5 text-red-300 flex gap-2"><span class="flex-1">{err}</span><button onclick={() => (err = "")}>✕</button></div>{/if}
  {#if showGallery}
    <div class="px-4 py-3 border-b border-[#272732] space-y-2">
      <div class="text-[#9CA3AF]">Mulai dari template bawaan:</div>
      <div class="grid grid-cols-3 gap-2">
        {#each builtin as b}
          <button class="text-left rounded-lg border border-[#272732] bg-[#111116] p-3 hover:border-violet-500" onclick={() => useBuiltin(b)}>
            <div class="text-white font-semibold">{ICON[b.kind]} {b.name}</div>
            <div class="text-[#9CA3AF] mt-1">{b.description}</div>
          </button>
        {/each}
      </div>
      {#if mine.length}
        <div class="text-[#9CA3AF] pt-1">Template Anda ({mine.length}):</div>
        <div class="flex flex-wrap gap-2">
          {#each mine as t}
            <button class="rounded-lg border border-[#272732] bg-[#111116] px-3 py-2 hover:border-violet-500 text-left" onclick={() => openMine(t)}>
              <div class="text-white">{ICON[t.kind]} {t.title}</div>
              <div class="text-[10px] text-[#6B7280]">{t.project} · {t.units} {t.kind === "pitchdeck" ? "slide" : "bagian"}</div>
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
  <div class="flex-1 min-h-0">
    <DocStudio {projectId} heading="Presentation Studio" kinds={KINDS} {focus} />
  </div>
</div>
