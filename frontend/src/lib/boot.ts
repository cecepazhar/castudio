// Tells the splash window (src/splash.rs) how far the boot got, then that the UI is ready.
// Outside Tauri (browser preview) the calls just fail quietly.
import { invoke } from "@tauri-apps/api/core";

const step = (text: string, pct: number) => invoke("cmd_splash_step", { text, pct }).catch(() => {});
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

let done = false;

/** Run the boot work with progress on the splash, then let the main window show. */
export async function boot(work: () => Promise<unknown>): Promise<void> {
  if (done) return;
  done = true;
  await step("Memuat pengaturan…", 25);
  await step("Memuat proyek…", 55);
  await Promise.race([work().catch(() => {}), sleep(6000)]);
  await step("Menyiapkan tampilan…", 80);
  if (document.fonts?.ready) await Promise.race([document.fonts.ready, sleep(300)]);
  await step("Siap", 96);
  await invoke("cmd_splash_ready").catch(() => {});
}
