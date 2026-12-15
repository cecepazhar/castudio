<script lang="ts">
  import ShortsStudio from "$lib/components/ShortsStudio.svelte";
  import { projectStore } from "$lib/stores/projectStore.svelte";
</script>

<ShortsStudio projectId={projectStore.activeProject?.id} />
