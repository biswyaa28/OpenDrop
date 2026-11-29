import { readDir, stat } from "@tauri-apps/plugin-fs";
import type { StagedItem, StagedKind } from "../types";
import { basename } from "./format";

/** Safety cap so staging an enormous folder never freezes the UI. */
const MAX_SCANNED_ENTRIES = 1_200;
const STAT_CONCURRENCY = 12;

export function normalizeSelection(
  selection: string | string[] | null,
): string[] {
  if (!selection) return [];
  return Array.isArray(selection) ? selection : [selection];
}

function childPath(parent: string, name: string): string {
  const separator = parent.includes("\\") && !parent.includes("/") ? "\\" : "/";
  return `${parent.replace(/[\\/]+$/, "")}${separator}${name}`;
}

function guessKind(path: string): StagedKind {
  const name = basename(path);
  const dot = name.lastIndexOf(".");
  return dot > 0 && dot < name.length - 1 ? "file" : "folder";
}

interface MeasuredPath {
  kind: StagedKind;
  size: number | null;
  complete: boolean;
}

async function measureDirectory(
  root: string,
): Promise<{ bytes: number; complete: boolean }> {
  let bytes = 0;
  let visited = 0;
  let complete = true;
  const stack = [root];

  while (stack.length > 0) {
    const directory = stack.pop();
    if (!directory) break;

    let entries: Awaited<ReturnType<typeof readDir>>;
    try {
      entries = await readDir(directory);
    } catch {
      complete = false;
      continue;
    }

    const files: string[] = [];
    for (const entry of entries) {
      visited += 1;
      if (visited > MAX_SCANNED_ENTRIES) {
        complete = false;
        break;
      }
      const path = childPath(directory, entry.name);
      if (entry.isDirectory) {
        stack.push(path);
      } else if (entry.isFile) {
        files.push(path);
      }
    }

    for (let index = 0; index < files.length; index += STAT_CONCURRENCY) {
      const batch = files.slice(index, index + STAT_CONCURRENCY);
      const sizes = await Promise.all(
        batch.map(async (file) => {
          try {
            return (await stat(file)).size;
          } catch {
            complete = false;
            return 0;
          }
        }),
      );
      bytes += sizes.reduce((sum, size) => sum + size, 0);
    }

    if (visited > MAX_SCANNED_ENTRIES) break;
  }

  return { bytes, complete };
}

/**
 * Whether `path` is a directory. A failed stat (outside the fs scope, or the
 * path is gone) reports "not a directory" so the caller can let the OS handler
 * produce the real error.
 */
export async function isDirectoryPath(path: string): Promise<boolean> {
  try {
    return (await stat(path)).isDirectory;
  } catch {
    return false;
  }
}

/** Best-effort kind and size for a selected path. Never throws. */
export async function measurePath(path: string): Promise<MeasuredPath> {
  try {
    const info = await stat(path);
    if (info.isFile) {
      return { kind: "file", size: info.size, complete: true };
    }
    if (info.isDirectory) {
      const measured = await measureDirectory(path);
      return {
        kind: "folder",
        size: measured.bytes,
        complete: measured.complete,
      };
    }
  } catch {
    // Dialog/drag selections are usually pre-scoped; if stat is unavailable,
    // keep the guessed kind and let the backend do the authoritative work.
    // The size must settle on a number: `null` means "still measuring", and
    // leaving it there would pin the UI on "Measuring…" forever.
  }
  return { kind: guessKind(path), size: 0, complete: false };
}

/** Build a staged item immediately, then refine it with `measurePath`. */
export function stagedDraft(path: string, kind?: StagedKind): StagedItem {
  return {
    path,
    name: basename(path),
    kind: kind ?? guessKind(path),
    size: null,
    complete: false,
  };
}
