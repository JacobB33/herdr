#!/usr/bin/env python3
"""Write the update manifest for this fork's releases.

Reuses the official preview manifest format, minus Windows, which the fork does
not build. Pass the previous manifest as --output so older builds stay listed;
SSH machine setup looks up the exact build the client is running.
"""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import preview  # noqa: E402

FORK_TARGETS = ("linux-x86_64", "linux-aarch64", "macos-x86_64", "macos-aarch64")

if __name__ == "__main__":
    preview.ASSET_TARGETS = FORK_TARGETS
    sys.argv.insert(1, "manifest")
    raise SystemExit(preview.main())
