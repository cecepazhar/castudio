<script lang="ts">
  // CAStudio mark: the violet diamond with its cross, on a dark rounded tile.
  let { size = 22 }: { size?: number } = $props();
  const uid = `cas-${Math.random().toString(36).slice(2, 8)}`;
</script>

<span class="inline-flex items-center justify-center rounded-md bg-[#0A0A0C] border border-[#8B5CF6]/50 shadow-[0_0_10px_rgba(139,92,246,0.3)] shrink-0" style="width:{size}px;height:{size}px">
  <svg style="width:{size * 0.7}px;height:{size * 0.7}px" viewBox="0 0 512 512" fill="none" aria-hidden="true">
    <defs>
      <linearGradient id={uid} x1="0%" y1="0%" x2="100%" y2="100%">
        <stop offset="0%" stop-color="#C084FC" />
        <stop offset="100%" stop-color="#8B5CF6" />
      </linearGradient>
    </defs>
    <polygon points="256,92 396,256 256,420 116,256" stroke="url(#{uid})" stroke-width="32" stroke-linejoin="round" stroke-linecap="round" />
    <line x1="256" y1="92" x2="256" y2="420" stroke="#C084FC" stroke-width="28" stroke-linecap="round" />
    <line x1="116" y1="256" x2="396" y2="256" stroke="#A855F7" stroke-width="28" stroke-linecap="round" />
  </svg>
</span>
