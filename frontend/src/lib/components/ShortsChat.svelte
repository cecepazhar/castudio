<script lang="ts">
  import { chatSend, type ChatReply } from "$lib/shorts";

  let { episodeId, projectId, onChanged, onClose }: { episodeId?: string; projectId?: string; onChanged: (episodeId?: string) => void; onClose: () => void } = $props();

  type Msg = { role: "user" | "assistant"; content: string; actions?: ChatReply["actions"]; model?: string };
  let sessionId = $state<string | undefined>(localStorage.getItem("shorts_chat_session") ?? undefined);
  let msgs = $state<Msg[]>(JSON.parse(localStorage.getItem("shorts_chat_msgs") ?? "[]"));
  let text = $state("");
  let sending = $state(false);
  let box: HTMLDivElement | undefined = $state();

  function persist() {
    if (sessionId) localStorage.setItem("shorts_chat_session", sessionId);
    localStorage.setItem("shorts_chat_msgs", JSON.stringify(msgs.slice(-60)));
  }

  async function send() {
    const m = text.trim();
    if (!m || sending) return;
    text = "";
    msgs.push({ role: "user", content: m });
    sending = true;
    try {
      const r = await chatSend(m, sessionId, episodeId, projectId);
      sessionId = r.session_id;
      msgs.push({ role: "assistant", content: r.reply, actions: r.actions, model: r.model });
      if (r.actions.length) onChanged(r.episode_id ?? undefined);
    } catch (e) {
      msgs.push({ role: "assistant", content: `⚠ ${e}` });
    } finally {
      sending = false;
      persist();
      setTimeout(() => box?.scrollTo({ top: box.scrollHeight, behavior: "smooth" }), 30);
    }
  }

  function reset() {
    sessionId = undefined;
    msgs = [];
    localStorage.removeItem("shorts_chat_session");
    localStorage.removeItem("shorts_chat_msgs");
  }
</script>

<aside class="w-80 shrink-0 border-l border-[#272732] flex flex-col min-h-0 bg-[#0D0D11]">
  <div class="px-3 py-2.5 border-b border-[#272732] flex items-center gap-2">
    <div class="text-white font-semibold flex-1">💬 Produser AI</div>
    <button class="btn-ghost" title="Percakapan baru" onclick={reset}>↺</button>
    <button class="btn-ghost" onclick={onClose}>✕</button>
  </div>
  <div class="flex-1 overflow-y-auto p-3 space-y-3" bind:this={box}>
    {#if !msgs.length}
      <div class="text-[#6B7280] space-y-2">
        <p>Minta AI mengerjakan short untuk Anda. Contoh:</p>
        {#each ["Buat short papercraft 39 detik tentang kenapa kerja pakai suara hujan bikin fokus", "Tulis ulang naskah episode ini, lebih santai", "Buat suara dan finish videonya", "Siapkan judul, caption, tag dan cover"] as ex}
          <button class="block w-full text-left px-2 py-1.5 rounded-lg border border-[#272732] hover:border-[#8B5CF6] text-[#D1D5DB]" onclick={() => { text = ex; send(); }}>{ex}</button>
        {/each}
        <p class="text-[10px]">Model ikut Pengaturan AI (tombol AI di atas, mis. OpenCode Go). Persetujuan tetap lewat tombol Anda.</p>
      </div>
    {/if}
    {#each msgs as m}
      <div class={m.role === "user" ? "ml-6" : "mr-2"}>
        <div class="rounded-xl px-3 py-2 whitespace-pre-wrap select-text {m.role === 'user' ? 'bg-[#8B5CF6]/20 text-white' : 'bg-[#18181F] text-[#E5E7EB]'}">{m.content}</div>
        {#if m.actions?.length}
          <details class="mt-1 text-[10px] text-[#6B7280]">
            <summary>{m.actions.length} aksi tool{m.model ? ` · ${m.model}` : ""}</summary>
            {#each m.actions as a}<div class={a.ok ? "" : "text-[#F87171]"}>{a.ok ? "✓" : "✗"} {a.tool} — {a.summary}</div>{/each}
          </details>
        {/if}
      </div>
    {/each}
    {#if sending}<div class="text-[#C4B5FD]">⏳ AI sedang bekerja…</div>{/if}
  </div>
  <div class="p-2 border-t border-[#272732] flex gap-1.5">
    <textarea class="inp h-16 resize-none" placeholder="Ketik perintah… (Enter kirim, Shift+Enter baris baru)" bind:value={text}
      onkeydown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(); } }}></textarea>
    <button class="btn-primary self-end" disabled={sending || !text.trim()} onclick={send}>➤</button>
  </div>
</aside>
