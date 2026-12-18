<script lang="ts">
  import DocStudio from "$lib/components/DocStudio.svelte";
  import { projectStore } from "$lib/stores/projectStore.svelte";
</script>

<DocStudio
  projectId={projectStore.activeProject?.id}
  heading="Proposal & SPK"
  kinds={[
    { key: "proposal", label: "Proposal", noun: "proposal" },
    { key: "spk", label: "SPK", noun: "SPK" },
  ]}
/>
