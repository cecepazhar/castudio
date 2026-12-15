# Shorts Studio

Video short vertikal 9:16 dalam tiga gaya: **papercraft**, **pixelcore**, dan **stickman / isometric**. Satu
modul inti (`crates/castudio-core/src/shorts/`) melayani empat pintu:

| Pintu | Untuk | Cara pakai |
|---|---|---|
| UI `/shorts` | Anda | menu **Shorts Studio** |
| Panel chat | Anda, lewat AI | chat di kanan halaman Shorts; modelnya ikut Pengaturan AI utama (tombol AI di title bar: preset OpenCode Go + daftar model, mis. `hy4-flash`, `deepseek-v4.1-flash`), atau diganti khusus chat di ⚙ → Chat AI |
| MCP (stdio) | Claude Code, Hermes | `castudio-mcp` (atau `castudio mcp`) |
| HTTP API lokal | n8n, skrip | `http://127.0.0.1:20130/api/v1/shorts` + Bearer token (⚙ → Koneksi agent) |

Semua pintu memanggil `shorts::api::call(tool, args)`, jadi kemampuannya sama persis.

## Alur satu episode

1. **Naskah:** `shorts_create`, lalu beat (waktu, caption, VO, visual) ditulis dengan `shorts_generate_script` atau diisi sendiri. ✋ Anda menyetujui naskah.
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
5. **Publikasi:** `shorts_publish_pack` menulis judul YouTube, caption TikTok/IG/X, hashtag, dan tag, lalu membuat `out/cover.jpg`, `out/publish.json`, dan `out/publish.md`. `shorts_push` mengantrikan ke YouTube, TikTok, Instagram, dan X lewat kanal **n8n_webhook** di Automation & Drip. Flow n8n yang mengunggah; payload membawa `media_urls` (video, cover) dan `extra` (judul, tag, platform).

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

## Build di mesin ini

`~/.local/share/hermes-build-tools/toolbin` berisi `as`/`gcc` lama (Fedora 44) yang merusak build `ring`. Build dengan PATH tanpa folder itu:

```bash
PATH=$(echo "$PATH" | tr ':' '\n' | grep -v hermes-build-tools | paste -sd:) cargo build -p castudio-app -p castudio-core --bins
```
