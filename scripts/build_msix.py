"""Arma el paquete MSIX para la Microsoft Store (sin firmar: lo firma la Store).

Uso:   python scripts/build_msix.py

La identidad (Partner Center > Identidad del producto) está en
installer/msix/identidad.json.
"""
import glob
import json
import os
import re
import shutil
import subprocess
from pathlib import Path
from xml.sax.saxutils import escape

from PIL import Image

RAIZ = Path(__file__).resolve().parent.parent
SALIDA = RAIZ / "dist_msix"
CONTENIDO = SALIDA / "contenido"
def main():
    identidad = json.loads((RAIZ / "installer/msix/identidad.json").read_text(encoding="utf-8"))

    version = re.search(r'APP_VERSION: &str = "([\d.]+)"',
                        (RAIZ / "src-tauri/src/version.rs").read_text(encoding="utf-8")).group(1)

    # Sin --remap-path-prefix el binario lleva dentro la carpeta del usuario de
    # Windows que lo compiló (rutas de las dependencias).
    flags = [f"--remap-path-prefix={Path.home()}=~", f"--remap-path-prefix={RAIZ}=."]
    subprocess.run(["cargo", "build", "--release", "--features", "custom-protocol"], cwd=RAIZ, check=True,
                   env={**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)})

    shutil.rmtree(CONTENIDO, ignore_errors=True)
    (CONTENIDO / "Assets").mkdir(parents=True)
    shutil.copy2(RAIZ / "target/release/ControlPasesSESEQ.exe", CONTENIDO)

    # El icono de la app (no el logo institucional) en los tamaños que pide la Store.
    icono = Image.open(RAIZ / "assets/icon.ico")
    icono.size = max(icono.info["sizes"])
    icono = icono.convert("RGBA")
    for nombre, lado in (("StoreLogo", 50), ("Square44x44Logo", 44), ("Square150x150Logo", 150)):
        icono.resize((lado, lado), Image.LANCZOS).save(CONTENIDO / "Assets" / f"{nombre}.png")

    manifiesto = (RAIZ / "installer/msix/AppxManifest.xml").read_text(encoding="utf-8")
    for clave, valor in {**identidad, "version": f"{version}.0"}.items():
        manifiesto = manifiesto.replace("{{%s}}" % clave.upper(), escape(valor, {'"': "&quot;"}))
    (CONTENIDO / "AppxManifest.xml").write_text(manifiesto, encoding="utf-8")

    makeappx = sorted(glob.glob(r"C:\Program Files (x86)\Windows Kits\10\bin\10.*\x64\makeappx.exe"))[-1]
    paquete = SALIDA / f"ControlPases_{version}.msix"
    subprocess.run([makeappx, "pack", "/o", "/d", str(CONTENIDO), "/p", str(paquete)], check=True)
    print(f"\n{paquete}  ({paquete.stat().st_size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
