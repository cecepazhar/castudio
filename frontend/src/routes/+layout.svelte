<script lang="ts">
  import "../app.css";
  import { page } from "$app/state";
  import { onMount, type Snippet } from "svelte";
  import { windowMinimize, windowMaximize, windowClose, windowStartDragging, appVersionGet } from "$lib/api";
  import Logo from "$lib/components/Logo.svelte";
  import { boot } from "$lib/boot";
  import { projectStore } from "$lib/stores/projectStore.svelte";
  import FloatingAiCard from "$lib/components/FloatingAiCard.svelte";
  import SettingsModal from "$lib/components/SettingsModal.svelte";

  let { children }: { children: Snippet } = $props();

  let isCollapsed = $state(typeof localStorage !== "undefined" && localStorage.getItem("castudio_sidebar_collapsed") === "true");
  let showSettingsModal = $state(false);

  onMount(() => {
    void boot(() => projectStore.init());
  });

  const menus = [
    {
      key: "dashboard",
      label: "Dashboard",
      href: "/",
      icon: "M4 5a1 1 0 011-1h4a1 1 0 011 1v5a1 1 0 01-1 1H5a1 1 0 01-1-1V5zm10 0a1 1 0 011-1h4a1 1 0 011 1v2a1 1 0 01-1 1h-4a1 1 0 01-1-1V5zM4 15a1 1 0 011-1h4a1 1 0 011 1v4a1 1 0 01-1 1H5a1 1 0 01-1-1v-4zm10-3a1 1 0 011-1h4a1 1 0 011 1v7a1 1 0 01-1 1h-4a1 1 0 01-1-1v-7z",
    },
    {
      key: "projects",
      label: "Proyek & Dokumen",
      href: "/projects",
      icon: "M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z",
    },
    {
      key: "content",
      label: "Content Builder",
      href: "/content",
      icon: "M9 12h6m-6 4h6m2 5H7a2 2 0 01-2-2V5a2 2 0 012-2h5.586a1 1 0 01.707.293l5.414 5.414a1 1 0 01.293.707V19a2 2 0 01-2 2z",
    },
    {
      key: "instagram",
      label: "Instagram Suite",
      href: "/instagram",
      icon: "M4 16l4.586-4.586a2 2 0 012.828 0L16 16m-2-2l1.586-1.586a2 2 0 012.828 0L20 14m-6-6h.01M6 20h12a2 2 0 002-2V6a2 2 0 00-2-2H6a2 2 0 00-2 2v12a2 2 0 002 2z",
    },
    {
      key: "shorts",
      label: "Shorts Studio",
      href: "/shorts",
      icon: "M7 4v16M17 4v16M3 8h4m10 0h4M3 12h18M3 16h4m10 0h4M4 20h16a1 1 0 001-1V5a1 1 0 00-1-1H4a1 1 0 00-1 1v14a1 1 0 001 1z",
    },
    {
      key: "ebook",
      label: "E-Book Studio",
      href: "/ebook",
      icon: "M12 6.253v13m0-13C10.832 5.477 9.246 5 7.5 5S4.168 5.477 3 6.253v13C4.168 18.477 5.754 18 7.5 18s3.332.477 4.5 1.253m0-13C13.168 5.477 14.754 5 16.5 5c1.747 0 3.332.477 4.5 1.253v13C19.832 18.477 18.247 18 16.5 18c-1.746 0-3.332.477-4.5 1.253",
    },
    {
      key: "presentation",
      label: "Presentation Studio",
      href: "/presentation",
      icon: "M7 12l3-3 3 3 4-4M8 21l4-4 4 4M3 4h18M4 4h16v12a1 1 0 01-1 1H5a1 1 0 01-1-1V4z",
    },
    {
      key: "audio",
      label: "Audio Studio",
      href: "/audio",
      icon: "M9 19V6l12-3v13M9 19c0 1.105-1.343 2-3 2s-3-.895-3-2 1.343-2 3-2 3 .895 3 2zm12-3c0 1.105-1.343 2-3 2s-3-.895-3-2 1.343-2 3-2 3 .895 3 2zM9 10l12-3",
    },
    {
      key: "convert",
      label: "Convert Studio",
      href: "/convert",
      icon: "M8 7h12m0 0l-4-4m4 4l-4 4m0 6H4m0 0l4 4m-4-4l4-4",
    },
    {
      key: "assets",
      label: "Asset Library",
      href: "/assets",
      icon: "M19 11H5m14 0a2 2 0 012 2v6a2 2 0 01-2 2H5a2 2 0 01-2-2v-6a2 2 0 012-2m14 0V9a2 2 0 00-2-2M5 11V9a2 2 0 012-2m0 0V5a2 2 0 012-2h6a2 2 0 012 2v2M7 7h10",
    },
    {
      key: "repurpose",
      label: "Omni-Repurpose",
      href: "/repurpose",
      icon: "M4 4v5h.582m15.356 2A8.001 8.001 0 004.582 9m0 0H9m11 11v-5h-.581m0 0a8.003 8.003 0 01-15.357-2m15.357 2H15",
    },
    {
      key: "automation",
      label: "Automation & Drip",
      href: "/automation",
      icon: "M13 10V3L4 14h7v7l9-11h-7z",
    },
    {
      key: "prompt_studio",
      label: "Prompt Studio",
      href: "/prompt-studio",
      icon: "M5 3v4M3 5h4M6 17v4m-2-2h4m5-16l2.286 6.857L21 12l-5.714 2.286L13 21l-2.286-6.857L5 12l5.714-2.286L13 3z",
    },
    {
      key: "settings",
      label: "Pengaturan",
      href: "/settings",
      icon: "M10.325 4.317c.426-1.756 2.924-1.756 3.35 0a1.724 1.724 0 002.573 1.066c1.543-.94 3.31.826 2.37 2.37a1.724 1.724 0 001.065 2.572c1.756.426 1.756 2.924 0 3.35a1.724 1.724 0 00-1.066 2.573c.94 1.543-.826 3.31-2.37 2.37a1.724 1.724 0 00-2.572 1.065c-.426 1.756-2.924 1.756-3.35 0a1.724 1.724 0 00-2.573-1.066c-1.543.94-3.31-.826-2.37-2.37a1.724 1.724 0 00-1.065-2.572c-1.756-.426-1.756-2.924 0-3.35a1.724 1.724 0 001.066-2.573c-.94-1.543.826-3.31 2.37-2.37.996.608 2.296.07 2.572-1.065z M15 12a3 3 0 11-6 0 3 3 0 016 0z",
    },
  ];

  const NO_DRAG = "button, input, textarea, a, select, [role='button'], .no-drag";
  const settingsMenu = menus.find((m) => m.key === "settings")!;
  const navMenus = menus.filter((m) => m.key !== "settings");
  const current = $derived(menus.find((m) => isActive(m.href)) ?? menus[0]);

  let appVersion = $state("");
  onMount(() => { appVersionGet().then((v) => (appVersion = v)).catch(() => {}); });

  function toggleSidebar() {
    isCollapsed = !isCollapsed;
    try { localStorage.setItem("castudio_sidebar_collapsed", String(isCollapsed)); } catch {}
  }

  function startDragging(e: MouseEvent) {
    if (e.button !== 0 || (e.target as HTMLElement | null)?.closest(NO_DRAG)) return;
    windowStartDragging().catch(() => {});
  }

  function isActive(href: string): boolean {
    if (href === "/") {
      return page.url.pathname === "/";
    }
    return page.url.pathname.startsWith(href);
  }
</script>

<div class="h-screen w-screen flex flex-col bg-[#0A0A0C] text-[#EDEDED] overflow-hidden select-none font-sans">
  <!-- Title bar: shares the window background with the sidebar, no dividing line (caframework / CAMark shell) -->
  <header
    data-tauri-drag-region
    onmousedown={startDragging}
    ondblclick={(e) => { if (!(e.target as HTMLElement | null)?.closest(NO_DRAG)) windowMaximize(); }}
    class="h-12 flex items-center gap-2 pl-3 pr-1 shrink-0 select-none cursor-default text-xs text-[#9CA3AF] z-50"
  >
    <div class="flex items-center gap-1.5 min-w-0 flex-1" data-tauri-drag-region>
      <svg class="w-3.5 h-3.5 shrink-0 text-white" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true">
        <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d={current.icon} />
      </svg>
      <span class="font-semibold text-white shrink-0" data-tauri-drag-region>{current.label}</span>
      {#if projectStore.activeProject}
        <span class="text-[#4B5563]" data-tauri-drag-region>/</span>
        <span class="text-[#9CA3AF] truncate max-w-[260px]" data-tauri-drag-region>{projectStore.activeProject.title}</span>
      {/if}
    </div>

    <div class="flex items-center gap-1 shrink-0" data-tauri-drag-region>
      <span class="hidden sm:block w-1.5 h-1.5 mx-1 rounded-full bg-emerald-500 animate-pulse shadow-[0_0_6px_rgba(16,185,129,0.8)]" title="Zero-Knowledge Local Engine aktif"></span>
      <span class="hidden sm:flex items-center gap-1 px-2 py-0.5 rounded-md text-[10px] font-bold text-amber-300 bg-amber-500/10 mr-1">★ PRO</span>
      <button onclick={() => (showSettingsModal = true)} title="Pengaturan AI & Model" aria-label="Pengaturan AI & Model" class="h-8 px-2 rounded-md flex items-center gap-1.5 hover:bg-[#1E1E28] hover:text-white transition-colors">
        <svg class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M9.813 15.904L9 18.75l-.813-2.846a4.5 4.5 0 00-3.09-3.09L2.25 12l2.846-.813a4.5 4.5 0 003.09-3.09L9 5.25l.813 2.846a4.5 4.5 0 003.09 3.09L15.75 12l-2.846.813a4.5 4.5 0 00-3.09 3.09z" /></svg>
        <span class="hidden lg:inline">AI</span>
      </button>
      <a href="/settings" title="Pengaturan" aria-label="Pengaturan" class="h-8 w-8 rounded-md flex items-center justify-center hover:bg-[#1E1E28] hover:text-white transition-colors">
        <svg class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d={settingsMenu.icon} /></svg>
      </a>
      <div class="flex items-center pl-1 ml-1 border-l border-[#272732]">
        <button onclick={windowMinimize} class="h-8 w-9 rounded-md flex items-center justify-center hover:bg-[#1E1E28] hover:text-white transition-colors" title="Minimize" aria-label="Minimize">
          <svg class="w-3 h-3" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2"><line x1="5" y1="12" x2="19" y2="12"></line></svg>
        </button>
        <button onclick={windowMaximize} class="h-8 w-9 rounded-md flex items-center justify-center hover:bg-[#1E1E28] hover:text-white transition-colors" title="Maximize" aria-label="Maximize">
          <svg class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="4" y="4" width="16" height="16" rx="2"></rect></svg>
        </button>
        <button onclick={windowClose} class="h-8 w-9 rounded-md flex items-center justify-center hover:bg-rose-500 hover:text-white transition-colors" title="Close" aria-label="Close">
          <svg class="w-3 h-3" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>
        </button>
      </div>
    </div>
  </header>

  <div class="flex-1 flex min-h-0 overflow-hidden">
    <!-- Sidebar: flat on the window background, no border or card -->
    <aside class="flex flex-col shrink-0 transition-[width] duration-200 {isCollapsed ? 'w-16' : 'w-60'}" aria-label="Navigasi">
      <div class="h-14 flex items-center shrink-0 {isCollapsed ? 'justify-center px-2' : 'justify-between pl-4 pr-3'}">
        {#if isCollapsed}
          <button onclick={toggleSidebar} title="Perluas sidebar" aria-label="Perluas sidebar" class="p-1.5 rounded-lg hover:bg-[#18181F] transition-colors"><Logo size={24} /></button>
        {:else}
          <div class="flex items-center gap-2 min-w-0">
            <Logo size={24} />
            <span class="font-bold text-white text-lg tracking-tight truncate">CAStudio</span>
            {#if appVersion}<span class="text-[10px] px-1.5 py-0.5 rounded border border-[#374151] text-[#9CA3AF] font-mono shrink-0">v{appVersion}</span>{/if}
          </div>
          <button onclick={toggleSidebar} title="Ciutkan sidebar" aria-label="Ciutkan sidebar" class="p-1 rounded-md text-[#6B7280] hover:text-white hover:bg-[#18181F] transition-colors shrink-0">
            <svg class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M11 19l-7-7 7-7m8 14l-7-7 7-7" /></svg>
          </button>
        {/if}
      </div>

      <nav class="flex-1 min-h-0 overflow-y-auto px-2 space-y-0.5 pt-1 text-[13px]">
        {#each navMenus as m (m.key)}
          {@const active = isActive(m.href)}
          <a
            href={m.href}
            title={isCollapsed ? m.label : ""}
            aria-current={active ? "page" : undefined}
            class="relative px-2.5 py-2 rounded-lg flex items-center gap-3 transition-colors {isCollapsed ? 'justify-center' : ''} {active ? 'bg-[#8B5CF6]/15 text-white font-medium' : 'text-[#9CA3AF] hover:bg-[#18181F] hover:text-white'}"
          >
            {#if active}<span class="absolute -left-2 top-1.5 bottom-1.5 w-[3px] rounded-r bg-[#8B5CF6]" aria-hidden="true"></span>{/if}
            <svg class="w-[18px] h-[18px] shrink-0 {active ? 'text-[#C4B5FD]' : ''}" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d={m.icon} />
            </svg>
            {#if !isCollapsed}<span class="truncate">{m.label}</span>{/if}
          </a>
        {/each}
      </nav>

      <div class="p-2 space-y-0.5 text-[13px]">
        {#each [settingsMenu] as m}
          {@const active = isActive(m.href)}
          <a href={m.href} title={isCollapsed ? m.label : ""} aria-current={active ? "page" : undefined}
            class="relative px-2.5 py-2 rounded-lg flex items-center gap-3 transition-colors {isCollapsed ? 'justify-center' : ''} {active ? 'bg-[#8B5CF6]/15 text-white font-medium' : 'text-[#9CA3AF] hover:bg-[#18181F] hover:text-white'}">
            {#if active}<span class="absolute -left-2 top-1.5 bottom-1.5 w-[3px] rounded-r bg-[#8B5CF6]" aria-hidden="true"></span>{/if}
            <svg class="w-[18px] h-[18px] shrink-0 {active ? 'text-[#C4B5FD]' : ''}" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d={m.icon} /></svg>
            {#if !isCollapsed}<span class="truncate">{m.label}</span>{/if}
          </a>
        {/each}
        <div class="flex items-center gap-2.5 px-2 py-2 rounded-lg hover:bg-[#18181F] transition-colors {isCollapsed ? 'justify-center' : ''}" title="Prof. Cecep · Sovereign Author">
          <div class="w-8 h-8 rounded-full bg-[#8B5CF6]/25 flex items-center justify-center text-[11px] font-bold text-[#C4B5FD] shrink-0">CA</div>
          {#if !isCollapsed}
            <div class="min-w-0">
              <div class="text-white text-xs font-semibold truncate">Prof. Cecep</div>
              <div class="text-[10px] text-[#6B7280] truncate">Sovereign Author</div>
            </div>
          {/if}
        </div>
      </div>
    </aside>

    <!-- Raised content panel: only its top-left corner rounds into the shell -->
    <main class="flex-1 min-w-0 flex flex-col overflow-hidden">
      <div class="flex-1 min-w-0 flex flex-col overflow-hidden bg-[#121217] rounded-tl-xl border-t border-l border-[#272732] relative">
        {@render children()}
      </div>
    </main>
  </div>

  <!-- Global Floating Smart Card AI Assistant -->
  {#if !page.url.pathname.startsWith("/shorts")}
    <!-- Shorts Studio has its own AI panel; the floating button would cover its message box -->
    <FloatingAiCard />
  {/if}

  <!-- Global Settings Modal -->
  <SettingsModal
    isOpen={showSettingsModal}
    onClose={() => (showSettingsModal = false)}
  />
</div>
