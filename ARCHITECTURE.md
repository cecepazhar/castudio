# CAStudio Architecture

## 1. Overview
CAStudio adalah studio rekayasa konten otonom lokal (local-first autonomous content engineering studio). Berbasis pada paradigma "Single Source of Truth (Project Bible) to Omnichannel Outputs".

## 2. Diagram Arsitektur (v0.2)

```
 Claude Code · Hermes · OpenClaw        n8n / skrip            UI (Svelte 5, SvelteKit statis)
        │ MCP stdio (castudio-mcp)      │ MCP HTTP /mcp, REST    │ invoke cmd_call + perintah lama
        └───────────────┬───────────────┴───────────┬────────────┘
                        ▼                           ▼
              castudio_core::api  — satu daftar tool untuk semua studio
   project_ shorts_ ebook_ deck_ audio_ convert_ asset_ queue_ dashboard_
                        │
              queue (SQLite `jobs`, jalur render/ai/convert/light, heartbeat, batal/ulang)
                        │
  ┌──────────┬──────────┼───────────┬───────────┬──────────┬───────────┐
 Shorts    E-Book   Presentation   Audio     Convert   Asset Library  Dashboard
  │ CALakon  │ fathbook  │ PDF (Edge)  │ calakon_suara │ ffmpeg   │ CAForge CAAssets
  │ (gaya)   │ EPUB/HTML │ PPTX native │ ElevenLabs    │          │ (baca saja + inbox)
```

Rute UI: `/` Dashboard · `/projects` · `/content` · `/instagram` · `/shorts` · `/ebook` · `/presentation` ·
`/audio` · `/convert` · `/assets` · `/repurpose` · `/automation` · `/prompt-studio` · `/settings`.

## 3. Desain Komponen
- **API & MCP** (`api.rs`, `mcp.rs`): satu fungsi `call(tool, args)`; MCP stdio, MCP Streamable HTTP (`POST /mcp`), REST `/api/v1/call/{tool}`, CLI `castudio-mcp call`. Panduan: `docs/AGENTS.md`.
- **Antrean** (`queue.rs`): setiap pekerjaan berat adalah job `kind` + argumen JSON di tabel `jobs`; dikerjakan aplikasi atau `castudio-mcp`; job tanpa heartbeat > 30 dtk menjadi `interrupted`.
- **Asset Library** (`assets.rs`): membaca katalog CAForge (`CAAssets`) tanpa mengubahnya; kiriman balik lewat `CAAssets/inbox/castudio/`.
- **Dashboard** (`dashboard.rs`): angka asli dari antrean, studio, aset, jadwal, AI, penyimpanan, dan status alat.
- **Repurposing Engine**: Memproses teks input dan memecahnya sesuai template channel tujuan.
- **Automation Engine**: Menjalankan thread background Tokio Cron untuk memeriksa jadwal penerbitan dan memanggil n8n/HTTP endpoint.
- **Design Tokens**: Mengikuti CADS v1.0, aksen Violet `#8b5cf6`, latar belakang `#0A0A0C`.
