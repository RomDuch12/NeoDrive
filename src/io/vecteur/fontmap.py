"""Faire correspondre le nom d'une police déclarée à un fichier installé.

Un DXF, un SVG ou un PDF déclare une police par son **nom** (`Arial`,
`Helvetica`, un style AutoCAD) — jamais le fichier lui-même. Ce module fait
le pont vers ce que le poste a réellement : `textvec.available_fonts()`.

Quand rien ne correspond, on **ne devine pas en silence**. Le texte est
un contenu du dessin, pas un détail : rendre `Verdana` en trébuchant sur
la première police venue produirait un résultat que personne n'a choisi.
La substitution est donc comptée dans le compte rendu de l'import, et
mémorisée par nom de police quand un `ask` la choisit; sans lui, c'est la
police par défaut, sans jamais bloquer un import.
"""
from __future__ import annotations

import functools
import pathlib
import re

from . import textvec

#: Correspondances usuelles, des noms de familles PDF/DXF/SVG génériques
#: vers une police Windows presque toujours installée. N'évite pas la
#: substitution explicite ; réduit seulement le nombre de fois où elle
#: est demandée pour un nom aussi courant qu'« Arial ».
COMMON_ALIASES = {
    'arial': 'Arial', 'helvetica': 'Arial', 'arialmt': 'Arial',
    'times new roman': 'Times New Roman', 'times': 'Times New Roman',
    'timesnewromanpsmt': 'Times New Roman',
    'courier new': 'Courier New', 'courier': 'Courier New',
    'couriernewpsmt': 'Courier New',
    'calibri': 'Calibri', 'segoe ui': 'Segoe UI', 'verdana': 'Verdana',
    'tahoma': 'Tahoma', 'georgia': 'Georgia',
}


#: les substitutions choisies, {nom en minuscules: chemin} — le temps de
#: la séance
_CHOIX: dict = {}


def remembered(nom: str) -> str:
    """Le chemin déjà choisi pour ce nom de police, ou vide."""
    return _CHOIX.get((nom or '').strip().lower(), '')


def remember(nom: str, chemin: str) -> None:
    """Mémorise un choix."""
    if nom:
        _CHOIX[nom.strip().lower()] = chemin


def forget(nom: str) -> None:
    _CHOIX.pop((nom or '').strip().lower(), None)


def _normal(nom: str) -> str:
    """« ABCDEF+Arial-BoldMT », « Arial,Bold » → « arial bold »."""
    nom = re.sub(r'^[A-Z]{6}\+', '', nom.strip())
    nom = re.sub(r'(PS)?MT\b', '', nom)
    nom = re.sub(r'[-,_]+', ' ', nom).lower()
    nom = re.sub(r'\b(regular|normal|roman)$', '', nom.strip())
    return ' '.join(nom.split())


@functools.lru_cache(maxsize=256)
def _by_family(nom: str) -> str:
    """Cherche `nom` parmi les polices installées: le nom complet, le nom
    du fichier (« arialbd », ce qu'un style DXF déclare), puis la famille
    sans sa graisse (`Arial Bold` → `Arial`)."""
    cible = _normal(nom)
    if not cible:
        return ''
    polices = [(_normal(famille), chemin)
               for famille, chemin in textvec.available_fonts()]
    for famille, chemin in polices:
        if famille == cible:
            return chemin
    for _famille, chemin in polices:
        if pathlib.PurePath(chemin).stem.lower() == cible:
            return chemin
    # la famille la plus longue qui ouvre le nom demandé; sinon la plus
    # courte que le nom ouvre
    debuts = [(len(f), c) for f, c in polices
              if f and cible.startswith(f + ' ')]
    if debuts:
        return max(debuts)[1]
    suites = [(len(f), c) for f, c in polices if f.startswith(cible + ' ')]
    return min(suites)[1] if suites else ''


def cached_ask(ask):
    """Enveloppe `ask` pour qu'un même nom ne soit demandé qu'une fois
    par lecture — décliner (rendre None) compte aussi, sans quoi chaque
    occurrence du même texte redemanderait."""
    vu: dict = {}

    def enveloppe(nom, candidats):
        if nom not in vu:
            vu[nom] = ask(nom, candidats)
        return vu[nom]
    return enveloppe


def resolve(nom: str, *, ask=None) -> tuple[str, bool]:
    """Le chemin d'une police pour le nom déclaré. Rend `(chemin, exact)`.

    `exact` est faux quand on a dû se rabattre sur une substitution ou la
    police par défaut — utile pour compter, dans le compte rendu d'import,
    combien de texte n'a pas eu son vrai visage.

    `ask(nom, candidats) -> chemin | None`, si fourni, est appelé une
    seule fois par nom absent : c'est le point d'entrée du dialogue
    utilisateur. Sans `ask` — ligne de commande, autotest — on retombe
    silencieusement sur un alias connu, puis la police par défaut.
    """
    nom = (nom or '').strip()
    if not nom:
        return (textvec.default_font_path(), False)

    souvenir = remembered(nom)
    if souvenir:
        return (souvenir, True)

    trouve = _by_family(nom)
    if trouve:
        return (trouve, True)

    alias = COMMON_ALIASES.get(nom.lower())
    if alias:
        trouve = _by_family(alias)
        if trouve:
            return (trouve, True)

    if ask is not None:
        candidats = textvec.available_fonts()
        choix = ask(nom, candidats)
        if choix:
            remember(nom, choix)
            return (choix, True)

    return (textvec.default_font_path(), False)
