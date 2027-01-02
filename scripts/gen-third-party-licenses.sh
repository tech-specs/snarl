#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Regenerate THIRD-PARTY-LICENSES from Cargo.lock (cargo-about).
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
if ! command -v cargo-about >/dev/null 2>&1; then
  echo "install cargo-about: cargo install cargo-about --locked --features cli" >&2
  exit 1
fi
cargo about generate --fail --locked --workspace -c "$root/about.toml" -o "$root/THIRD-PARTY-LICENSES" "$root/about.hbs"
{
  echo
  echo "Named notices from NOTICE"
  echo "-------------------------"
  echo
  cat "$root/NOTICE"
} >>"$root/THIRD-PARTY-LICENSES"
# Font texts are also copied into release archives from docs/licenses/fonts/.
echo "wrote $root/THIRD-PARTY-LICENSES ($(wc -c < "$root/THIRD-PARTY-LICENSES") bytes)"
