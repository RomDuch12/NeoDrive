"""Points X/Y lus dans un fichier CSV ou texte.

Un tableur français écrit « 1,5;2,5 »: la virgule y est la décimale. Un
tableur anglais écrit « 1.5,2.5 »: elle y sépare. Les confondre perçait
en X1 Y5 au lieu de X1,5 Y2,5, sans un mot."""
import re
from typing import List, Tuple

#: titres de colonne reconnus (sans accent ni casse, unité ôtée)
_TITRES = {'x': 'x', 'y': 'y', 'posx': 'x', 'posy': 'y',
           'positionx': 'x', 'positiony': 'y'}


def _nombre(texte: str):
    """Le nombre écrit ici (virgule ou point décimal), ou None."""
    t = texte.strip().strip('"\'').strip().replace('\u00a0', '')
    t = re.sub(r'\s*mm$', '', t, flags=re.I)
    if not re.fullmatch(r'[+-]?(\d+([.,]\d*)?|[.,]\d+)([eE][+-]?\d+)?', t):
        return None
    return float(t.replace(',', '.'))


def _separateur(lignes: list):
    """Le séparateur du fichier: celui que TOUTES ses lignes partagent
    compte, pas celui d'une ligne isolée."""
    for s in (';', '\t'):
        if any(s in ligne for ligne in lignes):
            return s
    # « 1,5 2,5 »: des nombres à virgule séparés par des blancs
    a_blancs = [li for li in lignes
                if re.fullmatch(r'[+-]?\d+,\d+(\s+[+-]?\d+([.,]\d+)?)+', li)]
    if a_blancs:
        return None
    return ',' if any(',' in ligne for ligne in lignes) else None


def lire_points(texte: str) -> Tuple[List[dict], int]:
    """(points [{'x', 'y'}], nombre de lignes illisibles). Les lignes
    vides, les commentaires (#) et la ligne de titres ne comptent pas
    comme illisibles."""
    lignes = [li.strip() for li in texte.splitlines()]
    lignes = [li for li in lignes if li and not li.startswith('#')]
    if lignes and lignes[0].lower().startswith('sep='):
        del lignes[0]                # « sep=; », la ligne d'Excel
    sep = _separateur(lignes)
    ix, iy = 0, 1
    points, perdues = [], 0
    for rang, ligne in enumerate(lignes):
        cases = ligne.split(sep) if sep else ligne.split()
        if rang == 0 and all(_nombre(c) is None for c in cases):
            noms = [_TITRES.get(re.sub(r'[^a-z]', '', re.sub(
                r'[(\[].*', '', c.lower()))) for c in cases]
            if 'x' in noms and 'y' in noms:
                ix, iy = noms.index('x'), noms.index('y')
            continue
        x = _nombre(cases[ix]) if len(cases) > ix else None
        y = _nombre(cases[iy]) if len(cases) > iy else None
        if x is None or y is None:
            perdues += 1
        else:
            points.append({'x': x, 'y': y})
    return points, perdues


def lire_fichier(chemin: str) -> Tuple[List[dict], int]:
    """`lire_points` d'un fichier, quel que soit son encodage."""
    with open(chemin, 'rb') as f:
        brut = f.read()
    if brut[:2] in (b'\xff\xfe', b'\xfe\xff'):
        texte = brut.decode('utf-16', errors='replace')
    else:
        try:
            texte = brut.decode('utf-8-sig')
        except UnicodeDecodeError:
            texte = brut.decode('cp1252', errors='replace')
    return lire_points(texte)
