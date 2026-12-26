import { open as openDialog } from "@tauri-apps/plugin-dialog";

/** Let the user pick a folder for the database file. Resolves to the path, or null if cancelled. */
export async function pickDbFolder(): Promise<string | null> {
  const selected = await openDialog({ directory: true });
  return typeof selected === "string" ? selected : null;
}
