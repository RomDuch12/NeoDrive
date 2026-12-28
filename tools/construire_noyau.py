"""Construit le noyau de calcul (noyau/, Rust) et le pose là où NeoDrive le
charge: src/core/neodrive_noyau.dll.

    python tools/construire_noyau.py [--verifier]

Il faut Rust (https://rustup.rs) et les outils C++ de Visual Studio; aucune
dépendance n'est téléchargée. Rien n'est refait si la bibliothèque en place
sort déjà de ces sources-là (leur empreinte est dedans). `--verifier` ne
construit rien: il dit seulement si elle est à jour (code 1 sinon).

neodrive.spec l'appelle avant chaque construction de l'exe. Sans Rust, elle
s'arrête, sauf si NEODRIVE_SANS_NOYAU=1: NeoDrive calcule alors en Python,
plus lentement.
"""
from __future__ import annotations

import hashlib
import os
import pathlib
import shutil
import subprocess
import sys

RACINE = pathlib.Path(__file__).resolve().parents[1]
CRATE = RACINE / 'noyau'
CIBLE = RACINE / 'src' / 'core' / 'neodrive_noyau.dll'


def empreinte(crate: pathlib.Path = CRATE) -> str:
    """L'empreinte des sources (fins de ligne égalisées: un dépôt cloné
    avec autocrlf donne la même)."""
    h = hashlib.sha256()
    fichiers = [crate / 'Cargo.toml', crate / 'Cargo.lock', crate / 'build.rs',
                *sorted((crate / 'src').rglob('*.rs'))]
    for f in fichiers:
        h.update(f.relative_to(crate).as_posix().encode() + b'\0')
        h.update(f.read_bytes().replace(b'\r\n', b'\n') + b'\0')
    return h.hexdigest()[:16]


def empreinte_de(dll: pathlib.Path) -> str:
    """L'empreinte que porte une bibliothèque ('' si elle est illisible).
    Lue dans un autre processus: chargée ici, elle ne pourrait plus être
    remplacée."""
    if not dll.is_file():
        return ''
    code = ("import ctypes, sys; d = ctypes.CDLL(sys.argv[1]); "
            "d.nd_sources.restype = ctypes.c_char_p; "
            "print(d.nd_sources().decode())")
    r = subprocess.run([sys.executable, '-c', code, str(dll)],
                       capture_output=True, text=True)
    return r.stdout.strip() if r.returncode == 0 else ''


def a_jour() -> bool:
    return empreinte_de(CIBLE) == empreinte()


def rustc(*arguments) -> str:
    """Ce que répond le compilateur ('' s'il n'est pas là)."""
    programme = shutil.which('rustc')
    if programme is None:
        return ''
    r = subprocess.run([programme, *arguments], capture_output=True,
                       text=True, encoding='utf-8', cwd=CRATE)
    return r.stdout.strip() if r.returncode == 0 else ''


def version_rust() -> str:
    """« 1.99.1 »: la bibliothèque standard de Rust que le noyau emporte."""
    mots = rustc('--version').split()
    return mots[1] if len(mots) > 1 else ''


def licences_rust() -> dict:
    """Ses avis de copyright et ses licences (nom → fichier), tels que
    Rust les installe à côté du compilateur."""
    racine = rustc('--print', 'sysroot')
    if not racine:
        return {}
    doc = pathlib.Path(racine) / 'share' / 'doc' / 'rust'
    noms = ['COPYRIGHT-library.html'] + [
        f'licenses/{n}.txt' for n in ('Apache-2.0', 'MIT', 'BSD-2-Clause',
                                      'LLVM-exception', 'Unicode-3.0')]
    return {n: str(doc / n) for n in noms if (doc / n).is_file()}


def construire() -> bool:
    """Vrai si la bibliothèque en place sort de ces sources."""
    if a_jour():
        print('noyau: à jour')
        return True
    cargo = shutil.which('cargo')
    if cargo is None:
        print('noyau: Rust (cargo) est absent — https://rustup.rs')
        return False
    env = dict(os.environ, NEODRIVE_NOYAU_SOURCES=empreinte())
    r = subprocess.run([cargo, 'build', '--release', '--offline', '--locked'],
                       cwd=CRATE, env=env)
    if r.returncode:
        print('noyau: la construction a échoué')
        return False
    produit = CRATE / 'target' / 'release' / 'neodrive_noyau.dll'
    neuf = CIBLE.with_suffix('.neuf')
    shutil.copyfile(produit, neuf)
    try:
        os.replace(neuf, CIBLE)
    except PermissionError:
        neuf.unlink(missing_ok=True)
        print(f'noyau: {CIBLE.name} est utilisé (NeoDrive tourne depuis les '
              'sources?) — le fermer et recommencer')
        return False
    print(f'noyau: {CIBLE.relative_to(RACINE)} '
          f'({CIBLE.stat().st_size / 1024:.0f} Ko)')
    return a_jour()


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if '--verifier' in argv:
        ok = a_jour()
        print('noyau: ' + ('à jour' if ok else 'à reconstruire'))
        return 0 if ok else 1
    return 0 if construire() else 1


if __name__ == '__main__':
    raise SystemExit(main())
