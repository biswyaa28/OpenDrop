import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
import { platform } from "@tauri-apps/plugin-os";
import { openLocalFile } from "./androidBridge";
import { isDirectoryPath } from "./files";

export function currentPlatform(): string | null {
  try {
    return platform();
  } catch {
    return null;
  }
}

export function isMobile(): boolean {
  const current = currentPlatform();
  return current === "ios" || current === "android";
}

export function isAndroid(): boolean {
  return currentPlatform() === "android";
}

/**
 * Open a received file or folder with the OS default handler.
 *
 * Android keeps received files in app-private storage, which no other app may
 * read: `openPath` hands out a path the viewer cannot access. The shell copies
 * the file into the public Download folder (or exposes it through a
 * FileProvider URI) and launches the intent itself.
 *
 * A folder has no viewer at all, so it gets an explanatory message instead of a
 * generic failure — the history entry already points at the exported copy.
 */
export async function openSavedPath(path: string): Promise<void> {
  if (openLocalFile(path)) return;

  if (isAndroid() && (await isDirectoryPath(path))) {
    throw new Error("Folder saved under Download/OpenDrop in your Files app");
  }

  await openPath(path);
}

/**
 * Select the item in Finder/Explorer. Mobile platforms have no file manager
 * reveal concept, so they fall back to opening the item directly.
 */
export async function revealSavedPath(path: string): Promise<void> {
  if (isMobile()) {
    await openSavedPath(path);
    return;
  }
  await revealItemInDir(path);
}
