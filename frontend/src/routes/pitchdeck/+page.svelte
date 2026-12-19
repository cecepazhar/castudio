<script lang="ts">
  // Pitch Deck and Proposal & SPK are now one menu: Presentation Studio.
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  onMount(() => goto("/presentation?kind=pitchdeck", { replaceState: true }));
</script>
