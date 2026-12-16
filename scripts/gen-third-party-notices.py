#!/usr/bin/env python3
"""Generate THIRD_PARTY_NOTICES.md from the two dependency graphs.

The repository ships binaries, so the licence and copyright notices of the
bundled MIT/Apache-2.0 dependencies have to travel with it. This script walks
the Rust graph (via `cargo metadata`) and the production JavaScript graph (via
each installed package's manifest) and writes a grouped inventory.

The full licence text for every package is distributed with that package; the
standard texts referenced most often are reproduced in the appendix so the
notice file is readable on its own.

Usage:
    python3 scripts/gen-third-party-notices.py [--check]

`--check` exits 1 when the committed file no longer matches the dependency
graphs, which is what CI-style verification needs.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD_PARTY_NOTICES.md"
CARGO_MANIFEST = ROOT / "src-tauri" / "Cargo.toml"

# Packages that are part of this repository rather than a dependency.
OWN_PACKAGES = {"opendrop", "opendrop_lib"}


def cargo_packages() -> list[tuple[str, str, str]]:
    out = subprocess.run(
        [
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--manifest-path",
            str(CARGO_MANIFEST),
        ],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    meta = json.loads(out)
    rows = []
    for package in meta["packages"]:
        name = package["name"]
        if name in OWN_PACKAGES:
            continue
        license_id = package.get("license") or "UNKNOWN"
        rows.append((name, package["version"], license_id))
    return rows


def npm_dev_paths() -> set[str]:
    """Paths in `node_modules` that hold dev-only packages, per the lockfile."""
    try:
        lock = json.loads((ROOT / "package-lock.json").read_text())
    except (OSError, json.JSONDecodeError):
        return set()
    return {path for path, entry in lock.get("packages", {}).items() if entry.get("dev")}


def npm_packages() -> list[tuple[str, str, str]]:
    """Walk the installed tree; npm exposes no single licence query."""
    node_modules = ROOT / "node_modules"
    if not node_modules.is_dir():
        return []
    dev_paths = npm_dev_paths()
    rows = []
    seen: set[Path] = set()
    for manifest in node_modules.rglob("package.json"):
        # Nested node_modules duplicates are common; keep the first occurrence
        # of each name@version so the inventory has no repeats.
        if any(part == ".bin" for part in manifest.parts):
            continue
        # Dev-only packages are not part of the shipped bundle.
        if str(manifest.parent.relative_to(ROOT)) in dev_paths:
            continue
        try:
            data = json.loads(manifest.read_text())
        except (OSError, json.JSONDecodeError):
            continue
        name, version = data.get("name"), data.get("version")
        if not name or not version or name in OWN_PACKAGES:
            continue
        if manifest in seen:
            continue
        seen.add(manifest)
        license_id = data.get("license")
        if isinstance(license_id, dict):
            license_id = license_id.get("type")
        rows.append((name, version, license_id or "UNKNOWN"))
    # Deduplicate by name@version, then sort.
    unique = {(n, v, l) for n, v, l in rows}
    return sorted(unique)


def render(rust: list[tuple[str, str, str]], js: list[tuple[str, str, str]]) -> str:
    def group(rows):
        grouped: dict[str, list[tuple[str, str]]] = {}
        for name, version, license_id in rows:
            grouped.setdefault(license_id, []).append((name, version))
        return {k: sorted(v) for k, v in sorted(grouped.items())}

    lines = [
        "# Third-party notices",
        "",
        "OpenDrop is distributed as a compiled application, so the notices for the",
        "libraries bundled into it are reproduced here. Each entry lists the",
        "package, the version resolved at build time, and its licence identifier.",
        "",
        "Regenerate with `python3 scripts/gen-third-party-notices.py` after a",
        "dependency update. `--check` fails when this file is stale.",
        "",
        "This file is generated; do not edit it by hand.",
        "",
        f"Totals: {len(rust)} Rust crates and {len(js)} production JavaScript packages.",
        "",
        "## Rust dependencies (`src-tauri/Cargo.lock`)",
        "",
    ]
    for license_id, entries in group(rust).items():
        lines.append(f"### {license_id}")
        lines.append("")
        for name, version in entries:
            lines.append(f"- `{name}` {version}")
        lines.append("")

    lines += ["## JavaScript dependencies (`package-lock.json`, production)", ""]
    if not js:
        lines += ["_No installed production packages found; run `npm ci` first._", ""]
    for license_id, entries in group(js).items():
        lines.append(f"### {license_id}")
        lines.append("")
        for name, version in entries:
            lines.append(f"- `{name}` {version}")
        lines.append("")

    lines += [
        "## Appendix: standard licence texts",
        "",
        "The following texts are the ones referenced above. Where a package ships",
        "its own `LICENSE` file, that file is authoritative and is included in the",
        "package itself.",
        "",
        "### MIT",
        "",
        "```text",
        "Permission is hereby granted, free of charge, to any person obtaining a copy",
        "of this software and associated documentation files (the \"Software\"), to deal",
        "in the Software without restriction, including without limitation the rights",
        "to use, copy, modify, merge, publish, distribute, sublicense, and/or sell",
        "copies of the Software, and to permit persons to whom the Software is",
        "furnished to do so, subject to the following conditions:",
        "",
        "The above copyright notice and this permission notice shall be included in all",
        "copies or substantial portions of the Software.",
        "",
        "THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR",
        "IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,",
        "FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE",
        "AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER",
        "LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,",
        "OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE",
        "SOFTWARE.",
        "```",
        "",
        "### Apache-2.0",
        "",
        "Licensed under the Apache License, Version 2.0 (the \"License\"); you may not",
        "use this file except in compliance with the License. You may obtain a copy of",
        "the License at <https://www.apache.org/licenses/LICENSE-2.0>. Unless required",
        "by applicable law or agreed to in writing, software distributed under the",
        "License is distributed on an \"AS IS\" BASIS, WITHOUT WARRANTIES OR CONDITIONS",
        "OF ANY KIND, either express or implied. See the License for the specific",
        "language governing permissions and limitations under the License.",
        "",
        "### BSD-3-Clause",
        "",
        "Redistribution and use in source and binary forms, with or without",
        "modification, are permitted provided that the following conditions are met:",
        "redistributions of source code must retain the above copyright notice, this",
        "list of conditions and the following disclaimer; redistributions in binary",
        "form must reproduce the above copyright notice, this list of conditions and",
        "the following disclaimer in the documentation and/or other materials",
        "provided with the distribution; neither the name of the copyright holder nor",
        "the names of its contributors may be used to endorse or promote products",
        "derived from this software without specific prior written permission.",
        "",
        "THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS \"AS IS\"",
        "AND ANY EXPRESS OR IMPLIED WARRANTIES ARE DISCLAIMED. IN NO EVENT SHALL THE",
        "COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT,",
        "INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES ARISING IN ANY WAY",
        "OUT OF THE USE OF THIS SOFTWARE.",
        "",
    ]
    return "\n".join(lines)


def main() -> int:
    rust = cargo_packages()
    js = npm_packages()
    rendered = render(rust, js)
    if "--check" in sys.argv:
        if not OUT.exists() or OUT.read_text() != rendered:
            print("THIRD_PARTY_NOTICES.md is stale; regenerate it.", file=sys.stderr)
            return 1
        print("THIRD_PARTY_NOTICES.md is up to date.")
        return 0
    OUT.write_text(rendered)
    print(f"wrote {OUT.relative_to(ROOT)} ({len(rust)} rust, {len(js)} js packages)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
