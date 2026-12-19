<script lang="ts">
  import ConvertStudio from "$lib/components/ConvertStudio.svelte";
  import ComposeStudio from "$lib/components/ComposeStudio.svelte";

  let view = $state<"convert" | "compose">("convert");
</script>

<div class="h-full flex flex-col min-h-0 bg-[#0A0A0C]">
  <div class="flex gap-1 px-4 pt-3 text-xs">
    <button class="px-3 py-1.5 rounded-t-lg border border-b-0 {view === 'convert' ? 'border-[#8b5cf6] text-white bg-[#2a1f4d]' : 'border-[#272732] text-[#9CA3AF]'}" onclick={() => (view = "convert")}>Konversi & kompres</button>
    <button class="px-3 py-1.5 rounded-t-lg border border-b-0 {view === 'compose' ? 'border-[#8b5cf6] text-white bg-[#2a1f4d]' : 'border-[#272732] text-[#9CA3AF]'}" onclick={() => (view = "compose")}>Gambar ↔ video & audio → video</button>
  </div>
  <div class="flex-1 min-h-0 border-t border-[#272732]">
    {#if view === "convert"}<ConvertStudio />{:else}<ComposeStudio />{/if}
  </div>
</div>
