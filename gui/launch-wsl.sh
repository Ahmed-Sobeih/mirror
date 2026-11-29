#!/usr/bin/env bash
set -euo pipefail
umask 077
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"

if ! command -v python3 >/dev/null || ! python3 -c 'import sys; raise SystemExit(sys.version_info < (3, 10))'; then
  echo "Mirror requires Python 3.10 or newer inside Ubuntu WSL." >&2
  exit 1
fi

if [[ -f SHA256SUMS && -f REVISION ]]; then
  sha256sum --strict --check --quiet SHA256SUMS
  revision=$(<REVISION)
  if [[ ! $revision =~ ^[a-f0-9]{40}$ || $(uname -m) != x86_64 ]]; then
    echo "Use the Linux x86-64 package or build the two Mirror tools for this WSL installation." >&2
    exit 1
  fi
  # Copy from the extracted Windows folder into WSL's Linux filesystem.
  # The founder's CLI installation and network directories stay independent.
  runtime="${XDG_DATA_HOME:-$HOME/.local/share}/mirror-gui/runtime/$revision"
  mkdir -p -- "$runtime"
  for binary in mirror-v1 mirror-wallet; do
    if [[ ! -x "$runtime/$binary" ]] || ! cmp -s -- "bin/$binary" "$runtime/$binary"; then
      stage=$(mktemp "$runtime/.install.XXXXXXXX")
      install -m 700 -- "bin/$binary" "$stage"
      mv -fT -- "$stage" "$runtime/$binary"
    fi
  done
  exec python3 ./serve.py --bin-dir "$runtime" --open-windows "$@"
fi
exec python3 ./serve.py --open-windows "$@"
