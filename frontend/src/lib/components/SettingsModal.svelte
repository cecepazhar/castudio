<script lang="ts">
  import { getAiSettings, saveAiSettings, generateAi, type AiSettings } from "$lib/api";
  import { onMount } from "svelte";
  import { aiModels, OPENCODE_GO_URL, type ModelInfo } from "$lib/shorts";

  const PRESETS = [
    { name: "9Router lokal", url: "http://localhost:20128/v1", hint: "Kunci opsional" },
    { name: "OpenCode Go", url: OPENCODE_GO_URL, hint: "Butuh API key OpenCode Go" },
  ];

  interface Props {
    isOpen: boolean;
    onClose: () => void;
    /** render as a panel inside a page (Settings) instead of a dialog */
    inline?: boolean;
  }

  let { isOpen, onClose, inline = false }: Props = $props();

  let settings = $state<AiSettings>({
    base_url: "http://localhost:20128/v1",
    api_key: "",
    model: "gpt-4o",
    reasoning_effort: "",
  });


  let saving = $state(false);
  let testing = $state(false);
  let testResult = $state<string | null>(null);
  let testSuccess = $state<boolean | null>(null);

  let models = $state<ModelInfo[]>([]);
  let loadingModels = $state(false);
  let modelError = $state<string | null>(null);
  let modelFilter = $state("");
  let showAll = $state(false);

  const shown = $derived(
    models.filter((m) => (showAll || m.chat) && (m.id + " " + m.name).toLowerCase().includes(modelFilter.toLowerCase()))
  );

  const EFFORT_LABEL: Record<string, string> = { none: "Tanpa mikir", minimal: "Minimal", low: "Low", medium: "Medium", high: "High", xhigh: "X-High", max: "Max" };
  const current = $derived(models.find((m) => m.id === settings.model.trim()));
  const efforts = $derived(current?.efforts ?? []);
  // A model change drops an effort the new model does not offer.
  $effect(() => {
    if (current && settings.reasoning_effort && !efforts.includes(settings.reasoning_effort)) settings.reasoning_effort = "";
  });

  function usePreset(url: string) {
    if (settings.base_url.trim() !== url) {
      settings.base_url = url;
      models = [];
    }
    loadModels();
  }

  async function loadModels(quiet = false) {
    loadingModels = true;
    modelError = null;
    try {
      models = await aiModels(settings.base_url, settings.api_key);
      if (!models.length && !quiet) modelError = "Provider tidak mengembalikan daftar model.";
    } catch (e) {
      models = [];
      if (!quiet) modelError = `${e}`;
    } finally {
      loadingModels = false;
    }
  }

  onMount(async () => {
    try {
      const s = await getAiSettings();
      settings = { ...s, reasoning_effort: s.reasoning_effort ?? "" };
      // Quietly load the model list so the effort choices for the saved model show up.
      if (settings.base_url.trim()) loadModels(true);
    } catch (e) {
      console.error(e);
    }
  });

  async function handleSave() {
    saving = true;
    try {
      await saveAiSettings(settings);
      if (inline) { testResult = "✓ Pengaturan AI disimpan."; testSuccess = true; } else onClose();
    } catch (e) {
      testResult = `Gagal menyimpan: ${e}`; testSuccess = false;
    } finally {
      saving = false;
    }
  }

  async function handleTest() {
    testing = true;
    testResult = null;
    testSuccess = null;
    try {
      await saveAiSettings(settings);
      const res = await generateAi({
        user_prompt: "Respond with exactly 'CAStudio AI OK' and nothing else.",
        temperature: 0.1,
      });
      testResult = res.text.trim();
      testSuccess = true;
    } catch (e: any) {
      testResult = `Error: ${e}`;
      testSuccess = false;
    } finally {
      testing = false;
    }
  }
</script>

{#if isOpen}
  <div class={inline ? "w-full" : "fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4"}>
    <div class="bg-[#121217] border border-[#272732] rounded-xl w-full {inline ? 'max-w-2xl' : 'max-w-lg max-h-[90vh] shadow-2xl'} overflow-hidden flex flex-col">
      <!-- Modal Header -->
      <div class="px-5 py-4 border-b border-[#272732] flex items-center justify-between">
        <div class="flex items-center gap-2">
          <div class="w-3 h-3 rounded-full bg-[#8B5CF6]"></div>
          <h3 class="font-bold text-white text-sm">Pengaturan AI & Model</h3>
        </div>
        <button onclick={onClose} class="text-[#9CA3AF] hover:text-white p-1 rounded {inline ? 'hidden' : ''}" aria-label="Tutup">
          <svg class="w-4 h-4" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
            <line x1="18" y1="6" x2="6" y2="18"></line>
            <line x1="6" y1="6" x2="18" y2="18"></line>
          </svg>
        </button>
      </div>

      <!-- Modal Body -->
      <div class="p-5 space-y-4 text-xs overflow-y-auto">
        <div>
          <span class="block text-[#D1D5DB] font-medium mb-1.5">Provider</span>
          <div class="flex flex-wrap gap-2">
            {#each PRESETS as p}
              <button
                onclick={() => usePreset(p.url)}
                title={p.hint}
                class="px-3 py-1.5 rounded-lg border text-xs transition-colors {settings.base_url.trim() === p.url ? 'border-[#8B5CF6] bg-[#8B5CF6]/15 text-white' : 'border-[#272732] text-[#9CA3AF] hover:text-white hover:border-[#374151]'}"
              >{p.name}</button>
            {/each}
          </div>
        </div>

        <div>
          <label for="ai-base-url-input" class="block text-[#D1D5DB] font-medium mb-1.5">Base URL (OpenAI-Compatible)</label>
          <input
            id="ai-base-url-input"
            type="text"
            bind:value={settings.base_url}
            placeholder="http://localhost:20128/v1"
            class="w-full bg-[#18181F] border border-[#272732] rounded-lg px-3 py-2 text-white placeholder-[#6B7280] focus:border-[#8B5CF6] focus:outline-none"
          />
        </div>

        <div>
          <label for="ai-key-input" class="block text-[#D1D5DB] font-medium mb-1.5">API Key {settings.base_url.trim() === OPENCODE_GO_URL ? "(OpenCode Go)" : "(opsional untuk 9Router lokal)"}</label>
          <input
            id="ai-key-input"
            type="password"
            bind:value={settings.api_key}
            placeholder="sk-..."
            class="w-full bg-[#18181F] border border-[#272732] rounded-lg px-3 py-2 text-white placeholder-[#6B7280] focus:border-[#8B5CF6] focus:outline-none"
          />
          {#if settings.base_url.trim() === OPENCODE_GO_URL}
            <span class="text-[10px] text-[#6B7280] mt-1 block">Ambil kunci di opencode.ai → Go → API keys.</span>
          {/if}
        </div>

        <div>
          <div class="flex items-center justify-between mb-1.5">
            <label for="ai-model-input" class="text-[#D1D5DB] font-medium">Model</label>
            <button onclick={() => loadModels()} disabled={loadingModels} class="text-[11px] text-[#A78BFA] hover:text-white disabled:opacity-50">
              {loadingModels ? "Memuat..." : models.length ? "Muat ulang daftar" : "Ambil daftar model"}
            </button>
          </div>
          <input
            id="ai-model-input"
            type="text"
            bind:value={settings.model}
            placeholder="hy4-flash / deepseek-v4.1-flash / gpt-4o"
            class="w-full bg-[#18181F] border border-[#272732] rounded-lg px-3 py-2 text-white placeholder-[#6B7280] focus:border-[#8B5CF6] focus:outline-none"
          />
          {#if modelError}
            <span class="text-[10px] text-[#F87171] mt-1 block break-all">{modelError}</span>
          {/if}
          {#if models.length}
            <div class="mt-2 flex items-center gap-2">
              <input
                bind:value={modelFilter}
                placeholder="Cari model..."
                class="flex-1 bg-[#18181F] border border-[#272732] rounded-lg px-2 py-1 text-white placeholder-[#6B7280] focus:border-[#8B5CF6] focus:outline-none"
              />
              <label class="flex items-center gap-1 text-[10px] text-[#9CA3AF] whitespace-nowrap">
                <input type="checkbox" bind:checked={showAll} /> semua
              </label>
            </div>
            <div class="mt-1.5 max-h-48 overflow-y-auto rounded-lg border border-[#272732] divide-y divide-[#1E1E28]">
              {#each shown as m (m.id)}
                <button
                  onclick={() => m.chat && (settings.model = m.id)}
                  disabled={!m.chat}
                  title={m.chat ? m.id : "Model ini memakai API lain (bukan chat-completions), belum didukung CAStudio"}
                  class="w-full text-left px-2.5 py-1.5 flex items-center justify-between gap-2 {settings.model === m.id ? 'bg-[#8B5CF6]/20 text-white' : 'text-[#D1D5DB] hover:bg-[#1E1E28]'} disabled:opacity-40 disabled:hover:bg-transparent"
                >
                  <span class="truncate">{m.name}</span>
                  <span class="text-[10px] text-[#6B7280] font-mono shrink-0">{m.id}{m.chat ? "" : " · API lain"}{m.chat && !m.tools ? " · tanpa tools" : ""}</span>
                </button>
              {:else}
                <div class="px-2.5 py-2 text-[#6B7280]">Tidak ada model yang cocok.</div>
              {/each}
            </div>
            <span class="text-[10px] text-[#6B7280] mt-1 block">{models.filter((m) => m.chat).length} model bisa dipakai{models.some((m) => !m.chat) ? `, ${models.filter((m) => !m.chat).length} lainnya memakai API yang belum didukung` : ""}.</span>
          {/if}
        </div>

        {#if efforts.length}
          <div>
            <span class="block text-[#D1D5DB] font-medium mb-1.5">Effort berpikir <span class="text-[#6B7280] font-normal">({current?.name})</span></span>
            <div class="flex flex-wrap gap-1.5">
              {#each ["", ...efforts] as e}
                <button
                  onclick={() => (settings.reasoning_effort = e)}
                  class="px-2.5 py-1 rounded-lg border text-[11px] transition-colors {settings.reasoning_effort === e ? 'border-[#8B5CF6] bg-[#8B5CF6]/15 text-white' : 'border-[#272732] text-[#9CA3AF] hover:text-white'}"
                >{e ? (EFFORT_LABEL[e] ?? e) : "Default"}</button>
              {/each}
            </div>
            <span class="text-[10px] text-[#6B7280] mt-1 block">Lebih tinggi = jawaban lebih matang tapi lebih lambat & memakai lebih banyak kuota. Untuk naskah & caption, Low/Default biasanya cukup.</span>
          </div>
        {:else if settings.reasoning_effort}
          <div class="text-[10px] text-[#6B7280]">Effort: {settings.reasoning_effort} <button class="text-[#A78BFA] hover:text-white" onclick={() => (settings.reasoning_effort = "")}>hapus</button></div>
        {/if}

        {#if testResult}
          <div class="p-3 rounded-lg border text-[11px] {testSuccess ? 'bg-[#064E3B]/40 border-[#059669] text-[#34D399]' : 'bg-[#7F1D1D]/40 border-[#DC2626] text-[#F87171]'}">
            {testResult}
          </div>
        {/if}
      </div>

      <!-- Modal Footer -->
      <div class="px-5 py-3 border-t border-[#272732] bg-[#0A0A0C] flex items-center justify-between">
        <button
          onclick={handleTest}
          disabled={testing}
          class="px-3 py-1.5 rounded-lg border border-[#374151] hover:bg-[#1F2937] text-[#D1D5DB] text-xs font-medium transition-colors disabled:opacity-50"
        >
          {testing ? "Menguji..." : "Test Koneksi"}
        </button>

        <div class="flex items-center gap-2">
          <button
            onclick={onClose}
            class="px-3 py-1.5 rounded-lg hover:bg-[#1E1E28] text-[#9CA3AF] text-xs transition-colors {inline ? 'hidden' : ''}"
          >
            Batal
          </button>
          <button
            onclick={handleSave}
            disabled={saving}
            class="px-4 py-1.5 rounded-lg bg-[#8B5CF6] hover:bg-[#7C3AED] text-white text-xs font-semibold shadow-lg shadow-[#8B5CF6]/30 transition-all disabled:opacity-50"
          >
            {saving ? "Menyimpan..." : "Simpan"}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
