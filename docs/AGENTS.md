# Mengendalikan CAStudio dari agent dan n8n

Semua studio CAStudio (Shorts, E-Book, Presentation, Audio, Convert, Asset Library, antrean, dashboard) bisa
dipanggil sebagai **tool**. Setiap pintu memanggil fungsi yang sama, `castudio_core::api::call(tool, args)`, jadi
kemampuannya sama persis.

| Pintu | Untuk | Alamat / perintah |
|---|---|---|
| MCP stdio | Claude Code, Hermes, OpenClaw, agent MCP lain | `castudio-mcp` (atau `castudio mcp`) |
| MCP HTTP (Streamable HTTP, respons JSON) | n8n (node MCP Client), agent lewat jaringan | `POST http://127.0.0.1:20130/mcp` + `Authorization: Bearer <token>` |
| REST | n8n (HTTP Request), skrip | `GET /api/v1/tools`, `POST /api/v1/call/<tool>` (body = argumen JSON) |
| CLI | skrip, uji cepat | `castudio-mcp tools`, `castudio-mcp call <tool> '<json>'` |
| Tanpa aplikasi | server/headless | `castudio-mcp http` menjalankan server HTTP + antrean tanpa membuka jendela |

Token, URL MCP, dan URL REST ada di aplikasi: Shorts Studio → ⚙ → **Koneksi agent**. Server HTTP hanya mendengar di
`127.0.0.1`. Bila n8n berjalan di mesin lain, ubah setting `agent_http_bind` (mis. `0.0.0.0`) dan `agent_http_port`;
token tetap wajib. Lebih aman lewat tunnel (SSH, Tailscale) daripada membuka port.

## Daftar tool

Nama tool diawali studionya: `shorts_*`, `ebook_*`, `deck_*`, `audio_*`, `convert_*`, `asset_*`, `queue_*`,
`dashboard_*`. Daftar lengkap dengan schema: `castudio-mcp tools` atau `GET /api/v1/tools`.

**Pekerjaan panjang masuk antrean.** Tool seperti `shorts_build`, `convert_start`, `ebook_build`, `audio_book`
mengembalikan job. Pantau dengan `queue_get` / `queue_wait`, batalkan dengan `queue_cancel`, ulangi dengan
`queue_retry`. Tambahkan `"wait": true` untuk menunggu sampai selesai. Antrean disimpan di database, jadi job tetap
ada walau aplikasi ditutup; job dikerjakan oleh aplikasi atau oleh `castudio-mcp` yang sedang berjalan.

**Keputusan tetap milik pengguna.** `shorts_approve`, `shorts_push` (posting), hapus, dan membatalkan pekerjaan
pengguna hanya dipanggil setelah pengguna bilang ya.

## Claude Code

```powershell
claude mcp add castudio -- "C:\Program Files\CAStudio\castudio-mcp.exe"
```

(Ganti path sesuai lokasi instalasi; di Linux/macOS: `claude mcp add castudio -- /path/to/castudio-mcp`.)

## Hermes

`config.yaml`:

```yaml
mcp_servers:
  castudio:
    command: C:\Program Files\CAStudio\castudio-mcp.exe
    args: []
```

## OpenClaw dan agent MCP lain

Daftarkan server MCP stdio dengan perintah `castudio-mcp` tanpa argumen (cara mendaftarkannya mengikuti dokumentasi
agent tersebut). Bila agent hanya mendukung MCP lewat HTTP, pakai `http://127.0.0.1:20130/mcp` dengan header
`Authorization: Bearer <token>`.

## n8n

**MCP Client (disarankan):** di node MCP Client Tool pilih transport *HTTP Streamable*, endpoint
`http://127.0.0.1:20130/mcp`, autentikasi *Bearer* dengan token dari aplikasi. Semua tool CAStudio muncul di node itu.

**HTTP Request:** `POST http://127.0.0.1:20130/api/v1/call/<tool>` dengan header `Authorization: Bearer <token>`
dan body JSON berisi argumen. Jawaban: `{ "ok": true, "result": ... }` atau `{ "ok": false, "error": "..." }`.

Contoh siap impor: [`docs/n8n/castudio-convert-and-wait.json`](n8n/castudio-convert-and-wait.json) (konversi file lalu
menunggu job selesai) dan [`docs/n8n/castudio-dashboard.json`](n8n/castudio-dashboard.json) (ambil ringkasan
dashboard). Ganti `GANTI_DENGAN_TOKEN` dengan token Anda setelah impor.

## Contoh panggilan

```powershell
castudio-mcp call queue_stats
castudio-mcp call convert_start '{"files":["C:\\Musik\\a.wav"],"target":"mp3","wait":true}'
castudio-mcp call dashboard_stats
```

```bash
curl -s -X POST http://127.0.0.1:20130/api/v1/call/queue_list \
  -H "Authorization: Bearer $CASTUDIO_TOKEN" -d '{"state":"active"}'
```
