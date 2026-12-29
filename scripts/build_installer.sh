#!/usr/bin/env bash
# Compila la app y arma el instalador con su SHA256 en dist_rust/.
# --remap-path-prefix evita que el binario lleve dentro la carpeta del usuario.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$(cygpath -w "$HOME")=~"$'\x1f'"--remap-path-prefix=$(cygpath -w "$PWD")=."
cargo build --release --features custom-protocol
MSYS_NO_PATHCONV=1 "$(cygpath -u "$LOCALAPPDATA")/Programs/Inno Setup 6/ISCC.exe" /ODist_rust installer/setup_rust.iss
cd dist_rust
certutil -hashfile ControlPasesSESEQ_Setup.exe SHA256 | sed -n 2p | tr -d ' \r' > ControlPasesSESEQ_Setup.exe.sha256
