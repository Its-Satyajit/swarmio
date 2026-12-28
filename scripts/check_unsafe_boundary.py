#!/usr/bin/env python3
"""Enforce the Swarmio FFI boundary.

All application-level `unsafe` Rust must live under `src/ffi/`, and the only
unsafe-code lint suppression allowed is the documented module-level attribute
in `src/ffi/mod.rs`. Comments and string/char literals are stripped before
scanning so ordinary prose does not trigger false positives.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOTS = ("src", "tests", "examples", "build.rs")
FFI_DIR = pathlib.PurePosixPath("src/ffi")
ALLOW_TEXT = "allow(unsafe_code)"

UNSAFE_RE = re.compile(r"\bunsafe\b")
ALLOW_RE = re.compile(r"allow\s*\(\s*unsafe_code\b")


def strip_rust(text: str) -> str:
    """Return Rust source with comments and literals replaced by spaces."""
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        if text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j == -1 else j
            out.append(" ")
            continue
        if text.startswith("/*", i):
            depth = 1
            i += 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth += 1
                    i += 2
                elif text.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
            out.append(" ")
            continue
        c = text[i]
        # Raw strings: r"...", r#"..."#, br#"..."#, cr#"..."#
        raw_prefix = i
        if c in "bc" and i + 1 < n and text[i + 1] == "r":
            raw_prefix = i + 1
        if text[raw_prefix] == "r":
            j = raw_prefix + 1
            hashes = 0
            while j < n and text[j] == "#":
                hashes += 1
                j += 1
            if j < n and text[j] == '"':
                end = '"' + "#" * hashes
                k = text.find(end, j + 1)
                i = n if k == -1 else k + len(end)
                out.append(" ")
                continue
        if c == '"':
            i += 1
            while i < n:
                if text[i] == "\\":
                    i += 2
                elif text[i] == '"':
                    i += 1
                    break
                else:
                    i += 1
            out.append(" ")
            continue
        if c == "'":
            # Character literal vs lifetime token.
            if i + 1 < n and text[i + 1] == "\\":
                j = text.find("'", i + 2)
                if j != -1 and j - i <= 12:
                    i = j + 1
                    out.append(" ")
                    continue
            elif i + 2 < n and text[i + 2] == "'":
                i += 3
                out.append(" ")
                continue
            out.append(c)
            i += 1
            continue
        out.append(c)
        i += 1
    return "".join(out)


def rust_files() -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for root in ROOTS:
        p = pathlib.Path(root)
        if p.is_file() and p.suffix == ".rs":
            files.append(p)
        elif p.is_dir():
            files.extend(sorted(p.rglob("*.rs")))
    return files


def main() -> int:
    errors: list[str] = []
    allow_locations: list[str] = []
    for path in rust_files():
        rel = pathlib.PurePosixPath(path.as_posix())
        code = strip_rust(path.read_text(encoding="utf-8", errors="replace"))
        in_ffi = rel.parts[:2] == FFI_DIR.parts
        if not in_ffi:
            for match in UNSAFE_RE.finditer(code):
                line = code.count("\n", 0, match.start()) + 1
                errors.append(
                    f"{rel}:{line}: `unsafe` outside src/ffi/ (FFI boundary violation)"
                )
            for match in ALLOW_RE.finditer(code):
                line = code.count("\n", 0, match.start()) + 1
                errors.append(
                    f"{rel}:{line}: `{ALLOW_TEXT}` outside src/ffi/ is not allowed"
                )
        else:
            for match in ALLOW_RE.finditer(code):
                line = code.count("\n", 0, match.start()) + 1
                allow_locations.append(f"{rel}:{line}")

    if len(allow_locations) != 1:
        errors.append(
            "expected exactly one `allow(unsafe_code)` in src/ffi/, found "
            f"{len(allow_locations)}: {', '.join(allow_locations) or 'none'}"
        )
    elif not allow_locations[0].startswith("src/ffi/mod.rs:"):
        errors.append(
            "the single `allow(unsafe_code)` must live in src/ffi/mod.rs, found "
            f"{allow_locations[0]}"
        )

    if errors:
        print("FFI boundary check failed:", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1
    print("FFI boundary check passed: all unsafe code is inside src/ffi/.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
