# Shorts Studio

Video short vertikal 9:16 dalam tiga gaya: **papercraft**, **pixelcore**, dan **stickman / isometric**. Satu
modul inti (`crates/castudio-core/src/shorts/`) melayani empat pintu:

| Pintu | Untuk | Cara pakai |
|---|---|---|
| UI `/shorts` | Anda | menu **Shorts Studio** |
| Panel chat | Anda, lewat AI | chat di kanan halaman Shorts; modelnya ikut Pengaturan AI utama (tombol AI di title bar: preset OpenCode Go + daftar model, mis. `hy4-flash`, `deepseek-v4.1-flash`), atau diganti khusus chat di ⚙ → Chat AI |
| MCP (stdio) | Claude Code, Hermes, OpenClaw | `castudio-mcp` (atau `castudio mcp`); server ini melayani semua studio, lihat [AGENTS.md](AGENTS.md) |
| HTTP API lokal | n8n, skrip | `http://127.0.0.1:20130/api/v1/shorts` + Bearer token (⚙ → Koneksi agent) |

Semua pintu memanggil `castudio_core::api::call(tool, args)` (tool Shorts diteruskan ke `shorts::api::call`), jadi kemampuannya sama persis. Langkah panjang (suara, adegan, build, finish, paket publikasi) berjalan di antrean CAStudio (`queue_*`, Dashboard).

## Alur satu episode

1. **Naskah:** `shorts_create` (atau `shorts_from_document` untuk membuat short dari bab E-Book: di UI, **+ Baru → 📖 Dari bab E-Book**; teks bab menjadi bahan naskah dan dibaca ulang setiap kali naskah ditulis), lalu beat (waktu, caption, VO, visual) ditulis dengan `shorts_generate_script` atau diisi sendiri. ✋ Anda menyetujui naskah.
2. **Gambar:**
   - papercraft / pixelcore: `shorts_agent_brief` menulis `AGENT_BRIEF.md`. Claude Code atau Hermes membangun adegan dengan skill-nya dan merender `render/film.mp4` (hanya gambar, tanpa caption dan end card).
   - stickman / isometric: `shorts_stickman_scene` menulis dan memeriksa `reel/scene.json`, lalu `shorts_build` membuat suara dan video dengan engine stick-figure.
   - ✋ Anda menyetujui still.
3. **Suara:** `shorts_voice`. Provider yang tersedia:
   - ElevenLabs: voice ID apa pun, termasuk clone suara Anda. Istilah di `en_terms` (nama produk, domain) dibaca gaya Inggris.
   - Edge: gratis, perlu internet.
   - Kokoro: offline, hanya bahasa Inggris.
   - `file`: rekaman sendiri, `vo/<beat>.wav` atau `vo/full.wav`.

   Baris yang tidak berubah dipakai ulang, dan ada batas karakter per run.
4. **Hasil:** `shorts_finish` mengerjakan caption (ASS), end card dari brand kit, bed suara, stem, dan VO dengan ducking, lalu meratakan ke -14 LUFS, encode H.264, dan QA (`qa/report.json`, `qa/contact.jpg`). ✋ Anda menyetujui final.
5. **Publikasi:** `shorts_publish_pack` menulis judul, deskripsi (YouTube, Facebook), caption, hashtag, dan tag untuk YouTube, TikTok, Instagram, Facebook Reels, Threads, dan X, lalu membuat `out/cover.jpg`, `out/publish.json`, dan `out/publish.md`. `shorts_push` mengantrikan ke YouTube, TikTok, Instagram, dan X lewat kanal **n8n_webhook** di Automation & Drip. Flow n8n yang mengunggah; payload membawa `media_urls` (video, cover) dan `extra` (judul, tag, platform).

Persetujuan (`shorts_approve`) adalah keputusan Anda. Panel chat tidak diberi tool approve dan delete. Lewat MCP, deskripsi tool meminta agent hanya memanggilnya setelah Anda bilang ya.

## Folder episode

`~/.local/share/castudio/shorts/<id>/` (bisa diubah di ⚙ → Suara & kunci):

```
episode.json   beats, voice, beds, end card, approvals, job
AGENT_BRIEF.md brief untuk agent (papercraft / pixelcore)
reel/          proyek stick-figure (script.json, scene.json, qa/)
render/        film.mp4 (gambar) + *.wav (stem dari adegan)
vo/            <beat>.wav, manifest.json (hash per baris)
out/           <id>.mp4, cover.jpg, publish.json, publish.md
qa/            report.json, contact.jpg, captions.ass, endcard.png, ffmpeg-args.txt
log.txt
```

## Menghubungkan agent

Claude Code:

```bash
claude mcp add castudio-shorts -- /path/to/castudio-mcp
```

Hermes (`config.yaml`):

```yaml
mcp_servers:
  castudio-shorts:
    command: /path/to/castudio-mcp
    args: []
```

CLI tanpa MCP: `castudio-mcp tools`, `castudio-mcp call shorts_finish '{"id":"…","wait":true}'`.

Langkah yang lama (voice, scene, build, finish, publish pack) berjalan sebagai job: hasil langsung kembali, lalu cek dengan `shorts_job`. Tambahkan `"wait": true` untuk menunggu sampai selesai.

## Alat yang dipakai

Dicek oleh `shorts_doctor` (⚙ → Cek alat):
- ffmpeg dengan libx264: sistem, atau `ffmpeg-static` dari kit stick-figure. Fallback ke libopenh264.
- node + Playwright + Chromium dari kit stick-figure, untuk end card dan cover.
- Skill `stick-figure`, `papercraft`, dan `pixelcore` di `~/.claude/skills` atau `~/.hermes/skills`.
- [CALakon](https://github.com/cecepazhar/calakon): perintah `calakon` dan gaya `calakon-*` (lihat di bawah). Kit CALakon (python, node, browsers) juga dipakai untuk suara, end card, dan cover kalau kit stick-figure tidak ada.

## Gaya CALakon

Daftar gaya di `/shorts` tidak lagi tetap. Selain empat gaya bawaan (papercraft, pixelcore, stickman, isometric), CAStudio memindai folder skill `calakon-*` yang punya `calakon.json` dan menampilkan setiap gaya (gaya dengan dua tampilan, misalnya krayon, muncul per tampilan: `krayon:naive`, `krayon:storybook`). Daftarnya juga tersedia sebagai tool `shorts_styles`.

Folder yang dipindai, berurutan: pengaturan `shorts_calakon_skills` (daftar folder), env `CALAKON_STYLES_PATH`, repo CALakon yang dicatat installer (`config.json`), lalu `~/.claude/skills`, `~/.hermes/skills`, `~/.agents/skills`. Perintah `calakon` dicari lewat pengaturan `shorts_calakon`, env `CALAKON_CLI`, skill `calakon-inti`, lalu PATH.

Gaya mode `engine` dibangun CAStudio sendiri dengan alur yang sama seperti stickman: beat jadi `reel/script.json`, AI CAStudio menulis `reel/scene.json` (atau agent memakai `shorts_stickman_scene`), lalu `calakon check`, `calakon voice`, dan `calakon build`; hasilnya masuk `render/film.mp4`, dan end card brand, loudness serta QA tetap dikerjakan `shorts_finish`. Persetujuan naskah di CAStudio diteruskan ke `calakon approve script`. Kunci ElevenLabs dikirim lewat environment, tidak pernah lewat argumen atau log. Episode lama (`stickman`, `papercraft`, dan seterusnya) tetap terbuka.

## Build di mesin ini

`~/.local/share/hermes-build-tools/toolbin` berisi `as`/`gcc` lama (Fedora 44) yang merusak build `ring`. Build dengan PATH tanpa folder itu:

```bash
PATH=$(echo "$PATH" | tr ':' '\n' | grep -v hermes-build-tools | paste -sd:) cargo build -p castudio-app -p castudio-core --bins
```

## Siap share (v0.2)

- `shorts_share_text`: teks siap tempel per platform (judul, deskripsi/caption + hashtag, tag).
- `shorts_share_zip`: `out/<id>-share.zip` berisi video, versi lain, cover, `publish.md`, dan `share/<platform>.txt`.
- `shorts_reformat`: versi 16:9, 1:1, atau 4:5 dari video jadi (latar blur), untuk YouTube/Facebook/feed.
- Di tab Publikasi: tombol Salin per kolom, Bagikan (share sheet sistem, atau salin + buka folder), ZIP, dan 16:9/1:1/4:5.

## Windows

Di Windows, `castudio-mcp.exe` ada di folder instalasi CAStudio. Kit CALakon ada di `%LOCALAPPDATA%\calakon`
(python, node, browsers). ffmpeg dicari berurutan: setting, ffmpeg bawaan aplikasi, PATH, lalu kit.
