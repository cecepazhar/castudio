<script lang="ts">
  import { onMount } from "svelte";
  import SettingsModal from "$lib/components/SettingsModal.svelte";
  import ShortsSettings from "$lib/components/ShortsSettings.svelte";
  import Logo from "$lib/components/Logo.svelte";
  import { appVersionGet } from "$lib/api";
  import { projectStore } from "$lib/stores/projectStore.svelte";

  const SECTIONS = [
    { key: "ai", label: "AI & Model", note: "Provider, model, effort", icon: "M9.813 15.904L9 18.75l-.813-2.846a4.5 4.5 0 00-3.09-3.09L2.25 12l2.846-.813a4.5 4.5 0 003.09-3.09L9 5.25l.813 2.846a4.5 4.5 0 003.09 3.09L15.75 12l-2.846.813a4.5 4.5 0 00-3.09 3.09z" },
    { key: "shorts", label: "Shorts Studio", note: "Brand kit, suara, agent", icon: "M7 4v16M17 4v16M3 8h4m10 0h4M3 12h18M3 16h4m10 0h4M4 20h16a1 1 0 001-1V5a1 1 0 00-1-1H4a1 1 0 00-1 1v14a1 1 0 001 1z" },
    { key: "about", label: "Tentang", note: "Versi & pembuat", icon: "M13 16h-1v-4h-1m1-4h.01M21 12a9 9 0 11-18 0 9 9 0 0118 0z" },
  ] as const;
  type Key = (typeof SECTIONS)[number]["key"];

  let section = $state<Key>("ai");
  let version = $state("");
  onMount(() => { appVersionGet().then((v) => (version = v)).catch(() => {}); });
</script>

<div class="flex-1 flex min-h-0 text-xs">
  <!-- Section list: same flat look as the app sidebar -->
  <aside class="w-56 shrink-0 p-3 space-y-0.5 border-r border-[#272732]/60">
    <div class="px-2.5 pt-1 pb-3">
      <h1 class="text-white font-bold text-sm">Pengaturan</h1>
      <p class="text-[#6B7280] mt-0.5">Konfigurasi studio Anda</p>
    </div>
    {#each SECTIONS as s (s.key)}
      <button
        onclick={() => (section = s.key)}
        aria-current={section === s.key ? "page" : undefined}
        class="relative w-full text-left px-2.5 py-2 rounded-lg flex items-center gap-3 transition-colors {section === s.key ? 'bg-[#8B5CF6]/15 text-white' : 'text-[#9CA3AF] hover:bg-[#18181F] hover:text-white'}"
      >
        {#if section === s.key}<span class="absolute -left-1 top-1.5 bottom-1.5 w-[3px] rounded-r bg-[#8B5CF6]" aria-hidden="true"></span>{/if}
        <svg class="w-[18px] h-[18px] shrink-0 {section === s.key ? 'text-[#C4B5FD]' : ''}" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d={s.icon} /></svg>
        <span class="min-w-0">
          <span class="block text-[13px] {section === s.key ? 'font-medium' : ''}">{s.label}</span>
          <span class="block text-[10px] text-[#6B7280] truncate">{s.note}</span>
        </span>
      </button>
    {/each}
  </aside>

  <section class="flex-1 min-w-0 overflow-y-auto p-6">
    {#if section === "ai"}
      <SettingsModal isOpen={true} inline onClose={() => {}} />
    {:else if section === "shorts"}
      <ShortsSettings inline projectId={projectStore.activeProject?.id} onClose={() => {}} />
    {:else}
      <div class="max-w-xl rounded-xl border border-[#272732] bg-[#121217] p-6 space-y-4">
        <div class="flex items-center gap-3">
          <Logo size={44} />
          <div>
            <div class="text-white text-lg font-bold">CAStudio</div>
            <div class="text-[#9CA3AF]">Autonomous Content Engineering Studio</div>
          </div>
          {#if version}<span class="ml-auto text-[10px] px-1.5 py-0.5 rounded border border-[#374151] text-[#9CA3AF] font-mono">v{version}</span>{/if}
        </div>
        <p class="text-[#9CA3AF] leading-relaxed">Buku, konten, sosial, shorts, omni-repurpose dan otomasi — dikerjakan lokal di perangkat Anda.</p>
        <div class="pt-3 border-t border-[#272732] text-[#D1D5DB]">
          <div>by <b class="text-white">Cecep Azhar</b></div>
          <div class="text-[#9CA3AF]">Founder, Fathforce Studio · 2027</div>
        </div>
      </div>
    {/if}
  </section>
</div>
