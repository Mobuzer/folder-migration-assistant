#!/usr/bin/env python3
"""Build the English edition of Folder Migration Assistant.

Copies the project source into a scratch directory, replaces every known
UI string literal using locales/en.map, checks that no Chinese text remains
in production literals, then compiles the English executable.
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CJK = re.compile(r"[\u3400-\u9fff]")
IDENT = re.compile(r"[A-Za-z0-9_]")


def load_map() -> dict[str, str]:
    table: dict[str, str] = {}
    path = ROOT / "locales" / "en.map"
    for no, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line:
            continue
        if " => " not in line:
            raise SystemExit(f"en.map:{no}: missing ' => ' separator")
        key, value = line.split(" => ", 1)
        if key in table:
            raise SystemExit(f"en.map:{no}: duplicate key {key!r}")
        table[key] = value
    return table


def escape_value(value: str) -> str:
    """Escape bare double quotes but keep intended escape sequences (\\n)."""
    out: list[str] = []
    i = 0
    while i < len(value):
        ch = value[i]
        if ch == "\\" and i + 1 < len(value):
            out.append(value[i : i + 2])
            i += 2
            continue
        if ch == '"':
            out.append('\\"')
        else:
            out.append(ch)
        i += 1
    return "".join(out)


def scan_code(src: str, rust: bool):
    """Yield (content_start, content_end) of string literals outside comments.

    For Rust files everything from the first #[cfg(test)] onward is skipped.
    """
    limit = len(src)
    if rust:
        m = re.search(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]", src)
        if m:
            limit = m.start()
    i = 0
    n = limit
    while i < n:
        ch = src[i]
        nxt = src[i + 1] if i + 1 < n else ""
        if ch == "/" and nxt == "/":
            j = src.find("\n", i + 2)
            i = n if j < 0 else j + 1
            continue
        if ch == "/" and nxt == "*":
            depth = 1
            j = i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth += 1
                    j += 2
                elif src.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            i = j
            continue
        if rust:
            raw_start = None
            if ch == "r" and (i == 0 or not IDENT.match(src[i - 1])):
                raw_start = i + 1
            elif ch == "b" and nxt == "r":
                raw_start = i + 2
            if raw_start is not None:
                j = raw_start
                hashes = 0
                while j < n and src[j] == "#":
                    hashes += 1
                    j += 1
                if j < n and src[j] == '"':
                    close = '"' + "#" * hashes
                    end = src.find(close, j + 1)
                    if end < 0 or end + len(close) > n:
                        raise SystemExit("unterminated raw string literal")
                    yield (j + 1, end)
                    i = end + len(close)
                    continue
            if ch == "'":
                # char literal or lifetime
                if nxt == "\\" and i + 3 < n:
                    j = src.find("'", i + 2)
                    if j > 0:
                        i = j + 1
                        continue
                elif i + 2 < n and src[i + 2] == "'":
                    i += 3
                    continue
                i += 1
                continue
        if ch == '"':
            j = i + 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    break
                j += 1
            if j >= n:
                raise SystemExit("unterminated string literal")
            yield (i + 1, j)
            i = j + 1
            continue
        i += 1


def localize_text(path: Path, table: dict[str, str], rust: bool) -> tuple[str, int, list[str]]:
    src = path.read_text(encoding="utf-8")
    spans = list(scan_code(src, rust))
    parts: list[str] = []
    last = 0
    replaced = 0
    leftovers: list[str] = []
    for start, end in spans:
        raw = src[start:end]
        new = table.get(raw)
        if new is None and CJK.search(raw):
            new = None
        parts.append(src[last:start])
        if new is not None:
            parts.append(escape_value(new))
            replaced += 1
        else:
            parts.append(raw)
            if CJK.search(raw):
                leftovers.append(raw)
        last = end
    parts.append(src[last:])
    return "".join(parts), replaced, leftovers


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--work", default=str(Path(os.environ.get("TEMP", ".")) / "fma_en_build"))
    ap.add_argument("--target-dir", default=str(Path(os.environ.get("TEMP", ".")) / "fma_en_target"))
    ap.add_argument("--skip-build", action="store_true")
    args = ap.parse_args()

    table = load_map()
    work = Path(args.work)
    if work.exists():
        shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    for rel in ("src", "ui", "assets", "scripts"):
        shutil.copytree(ROOT / rel, work / rel)
    for rel in ("Cargo.toml", "Cargo.lock", "build.rs"):
        shutil.copy2(ROOT / rel, work / rel)
    en_scripts = ROOT / "locales" / "scripts_en"
    if en_scripts.is_dir():
        for ps in en_scripts.glob("*.ps1"):
            shutil.copy2(ps, work / "scripts" / ps.name)

    total = 0
    all_left: list[str] = []
    for path in sorted((work / "src").glob("*.rs"), key=lambda p: p.name):
        text, count, left = localize_text(path, table, rust=True)
        path.write_text(text, encoding="utf-8", newline="\n")
        total += count
        all_left.extend(f"{path.name}: {x!r}" for x in left)
        print(f"{path.name}: replaced {count}, leftover {len(left)}")
    for path in sorted((work / "ui").glob("*.slint")):
        text, count, left = localize_text(path, table, rust=False)
        path.write_text(text, encoding="utf-8", newline="\n")
        total += count
        all_left.extend(f"{path.name}: {x!r}" for x in left)
        print(f"{path.name}: replaced {count}, leftover {len(left)}")
    print(f"total replaced: {total}")
    if all_left:
        print("UNTRANSLATED CHINESE LITERALS:")
        for item in all_left:
            print("  ", item)
        return 1
    if args.skip_build:
        return 0

    env = os.environ.copy()
    env.setdefault("CARGO_HOME", r"D:\A1\rust\cargo")
    env.setdefault("RUSTUP_HOME", r"D:\A1\rust\rustup")
    cargo = Path(env["CARGO_HOME"]) / "bin" / "cargo.exe"
    cmd = [str(cargo), "build", "--offline", "--release", "--target-dir", args.target_dir]
    print("running:", " ".join(cmd))
    result = subprocess.run(cmd, cwd=work, env=env)
    if result.returncode != 0:
        return result.returncode
    exe = Path(args.target_dir) / "release" / "folder-migration-assistant.exe"
    if not exe.exists():
        print("built executable missing:", exe)
        return 1
    out_dir = ROOT / "dist" / "en"
    out_dir.mkdir(parents=True, exist_ok=True)
    dest = out_dir / "Folder Migration Assistant.exe"
    shutil.copy2(exe, dest)
    print(f"English executable: {dest} ({dest.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())