<script lang="ts">
  import DocStudio from "$lib/components/DocStudio.svelte";
  import { projectStore } from "$lib/stores/projectStore.svelte";
</script>

<DocStudio projectId={projectStore.activeProject?.id} heading="Pitch Deck" kinds={[{ key: "pitchdeck", label: "Pitch deck", noun: "pitch deck" }]} />
