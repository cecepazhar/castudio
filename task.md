# CAStudio Task List & Status

> Versi: 0.1.0 (rilis) · pengembangan pasca-v0.1.0 di bawah  
> Status v0.1.0: selesai diimplementasikan & lulus verifikasi build.
> Diperbarui: 2026-12-19 · Daftar tugas lengkap, keputusan, dan log bukti v0.2 ada di Notes: `C:\Notes\notes\4 - Product\5 CAStudio\task.md` dan `plan-v0.2.md`.

## Implementasi Selesai
- [x] **T01 - T04**: Scaffolding monorepo (`crates/castudio-core`, `crates/castudio-app`, `frontend`), Tauri v2, Svelte 5 Runes.
- [x] **T05**: Project & Project Bible Core storage.
- [x] **T06**: AI Provider hub (BYO OpenAI / 9Router / Ollama).
- [x] **T07**: Modular Canvas Content Builder (Blocks & Markdown editor).
- [x] **T08**: Instagram Suite (Carousel 4:5 preview/export, Reels script generator, Caption cleaner).
- [x] **T09**: Omni-Channel Repurposing Engine (1 sumber ke Thread, Email, Slide, dsb).
- [x] **T10**: E-Book Studio & Compiler (EPUB, HTML, Markdown).
- [x] **T11 - T12**: Visual Engine, slide deck generator, multi-format export.
- [x] **T13 - T14**: Pitchdeck 10-slide VC/Client & SPK generator.
- [x] **T17**: Prompt Studio (kurasi prompt teks, media, QA, dan development).
- [x] **T18**: Content Automation & Drip Publishing dengan Tokio Cron background runner.
- [x] **T19**: Local Inbound Webhook Server (integrasi n8n dua arah).
- [x] **CADS v1.0 Standard**: SvelteKit native routing, Titlebar frameless, Floating Smart Card AI Assistant.

## Pasca-v0.1.0 — Selesai (sudah di-commit, belum di-push)

Legenda: **Tes** = unit test/`svelte-check` lolos · **Uji nyata** = dijalankan dengan alat sungguhan · **Belum** = belum dicoba di aplikasi yang berjalan.

- [x] **T23 - Jembatan E-Book Studio ke fathbook** (`dee938a`; engine Windows di repo `cecepazhar-ebooks` `e7e3a99`)
  - Terbitkan bab CAStudio ke folder buku fathbook (`content/*.md`, `metadata.json`, manifest hash agar file yang diedit manual tidak tertimpa tanpa "Timpa").
  - Bangun PDF, DOCX, cover, dan `check` lewat engine fathbook; impor buku dari repo kembali jadi bab; urutan bab (▲/▼); cek alat (python, pandoc, poppler, Chrome/Edge).
  - Engine disesuaikan untuk Windows: deteksi Edge/Chrome, mode UTF-8, profil browser sementara.
  - Tes: 10 unit test. Uji nyata: build penuh `HASIL: LULUS` (PDF A5 9 halaman, DOCX, cover; Edge). **Belum:** tombol di UI dan fungsi `build()` Rust di aplikasi.
- [x] **T24 - Shorts dari bab E-Book** (`c0cc706`)
  - Tool `shorts_from_document` (MCP, HTTP, chat) dan pemilih "Dari bab E-Book" di form episode baru; teks bab dibaca ulang tiap naskah ditulis, dengan aturan tanpa klaim di luar bab.
  - Tes: 3 unit test (ekstraksi teks, pemotongan). **Belum:** alur database/UI dan hasil naskah AI.
- [x] **T25 - Gaya CALakon di Shorts** (`c0cc706`, `991c050`, `9a57ffe`; dikerjakan sesi `C:\Product\calakon`)
  - Modul `calakon`, tool `shorts_styles`, `Style` bisa berisi gaya CALakon, daftar gaya di `/shorts`. Isinya tidak saya audit; lihat commit-nya.
- [x] **T26 - Pitch Deck dan Proposal & SPK terpisah, ber-brand sendiri** (`bf9b5af`)
  - Brand sendiri (warna, font, logo, kontak, penandatangan; global atau per proyek), master starter (deck 10 slide, proposal, SPK), clone dengan variabel `{{...}}` + penyesuaian AI, pratinjau, ekspor HTML/PDF. Rute `/pitchdeck` dan `/proposal`.
  - Tes: 9 unit test. Uji nyata: PDF dicetak Edge (deck 16:9, proposal/SPK A4 dengan footer dan nomor halaman). **Belum:** alur database/UI dan penyesuaian AI.
- [x] **T38 - Convert Studio: konversi dan kompres audio, video, gambar** (`447d45e`)
  - Modul `convert.rs` (ffmpeg), rute `/convert`, menu "Convert Studio". Banyak file sekaligus, progres per file, tombol batal, hasil tidak pernah menimpa file yang ada, file asli tidak diubah.
  - Audio: MP3, M4A, WAV, FLAC, OGG, OPUS, WMA, AIFF. Video: MP4 (H.264/H.265), MKV, WEBM, MOV, AVI, GIF animasi. Gambar: JPG, PNG, WEBP, AVIF, BMP, TIFF, ICO. Suara dari video, satu gambar dari video, GIF ke MP4 juga bisa.
  - Kompres: tab "Kompres" (format tetap, kualitas Tinggi/Seimbang/Kecil), batas ukuran px, FPS, bitrate, sample rate, mono, buang suara, hapus metadata, potong mulai-selesai.
  - Format yang tidak didukung ffmpeg di komputer itu otomatis dinonaktifkan dengan alasannya.
  - Tes: 11 unit test (termasuk konversi nyata ke 24 kombinasi format yang hasilnya dibuka ulang, dan pembatalan tanpa file setengah jadi); clippy bersih; `svelte-check` 0 error. Uji tampilan: halaman dijalankan di browser dengan data tiruan (alur pilih file, tab, opsi, progres, gagal sebagian). **Belum:** dijalankan di aplikasi Tauri (dialog file, seret-lepas, tombol Buka).

## v0.2 "Siap Pakai" — Selesai (19 Des 2026, belum di-push)

- [x] **T40** Antrean terpusat (`queue.rs`, tabel `jobs`, jalur, heartbeat, batal/ulang) + bug job macet Windows — `37cfd1f`
- [x] **T41** Satu daftar tool + MCP stdio/HTTP, REST, CLI, `castudio-mcp http`, `docs/AGENTS.md`, workflow n8n — `7cb4562`
- [x] **T42** Asset Library CAForge (`assets.rs`, `/assets`) — `dece4ca`; **T42a** inbox + sync status di repo caforge — `e76f33d`
- [x] **T43** Dashboard sebagai halaman awal — `fd40fb6`
- [x] **T44** Convert: slideshow, gambar+audio, waveform, video→gambar; ffmpeg bawaan — `4a033a2`
- [x] **T45** Shorts siap share (6 platform, deskripsi, ZIP, 16:9/1:1/4:5) — `72e120b`
- [x] **T46/T47** Gaya pensil dan boneka tangan dibangun e2e dari CAStudio (gaya dibuat sesi CALakon; commit di repo CALakon tertunda) — `0deba87`
- [x] **T48** E-Book: outline→bab, AI tulis bab, cover, ekspor buku utuh, callout (T35), perbaikan `save_blocks` macet — `2738fd2`
- [x] **T49/T50** Presentation Studio + PPTX native — `43db9ef`
- [x] **T51–T53** Audio Studio: audio book, SFX, music — `55b467a`
- [x] Clippy bersih (Rust 1.100) — `22fb9b0`

## Pasca-v0.1.0 — Tersisa

### P0 — Verifikasi di aplikasi
- [ ] **T27** Jalankan `cargo tauri dev` dan uji tiga alur baru dari ujung ke ujung: Terbitkan Buku (atur repo `C:\Product\cecepazhar-ebooks`, Terbitkan, Bangun), episode Shorts dari bab, master lalu clone lalu PDF, dan Convert Studio (tambah file lewat dialog dan seret-lepas, konversi, batal, tombol Buka). Catat hasilnya di sini.

### P1
- [ ] **T28** Push commit ke remote (repo `castudio` tertinggal 5 commit dari `origin/main`).
- [ ] **T29** Tes database terisolasi: `test_core_db_and_project_lifecycle` menulis ke database aplikasi asli. Beri data dir terpisah untuk tes, lalu tambah tes `create_from`, `clone_doc`, dan `publish` yang memakai database.
- [ ] **T30** Tes untuk modul Shorts selain `voice.rs`, dan tes integrasi `ebook::build()` dengan repo uji.
- [ ] **T31** Selaraskan dokumen: `docs/SHORTS.md` (alur Windows, bukan hanya Linux/Fedora), `RELEASE_NOTES`, dan `PRD_AUDIT.md`. `PRD_AUDIT.md` mencatat Marketing, Social Hub, dan Clipper belum ada, sedangkan task.md di vault menandai T15, T16, T19 lulus; tentukan mana yang benar dan perbarui.
- [ ] **T32** Android: build fathbook dan engine Shorts tidak bisa jalan di APK. Sembunyikan atau beri pesan jelas di UI.

### P2
- [x] **T33** Ekspor PPTX → T50.
- [x] **T34** → T41.
- [ ] **T35** Editor: pilihan jenis callout (TIP/WARNING/DANGER) selain awalan teks `TIP:`; halaman hak cipta E-Book menampilkan "Seri X ·" dengan pemisah menggantung bila kontak kosong.
- [x] **T36** (generator pitchdeck lama dihapus di T49) Bersihkan sisa kode: `cmd_generate_pitchdeck` dan `generate_pitchdeck` tidak lagi dipakai UI; tipe `Style` di `frontend/src/lib/shorts.ts` untuk gaya CALakon.
- [ ] **T37** `npm audit`: 3 kerentanan (2 rendah, 1 tinggi) di dependensi frontend belum ditangani.
- [ ] **T39** Convert Studio: ffmpeg belum ikut terpasang bersama aplikasi (pengguna memasang sendiri; UI memberi petunjuk). Fitur Format Factory yang belum ada: gabung/potong banyak klip, putar/crop, watermark, subtitle, target ukuran file, konversi dokumen (PDF/DOCX), dan antrean paralel.
