"""Les collisions de la broche et du porte-outil pendant le parcours.

Au-dessus de chaque outil, la broche est une pile de cylindres — l'écrou
de pince, le nez, le corps (src/core/machine.pile_broche) — dont le bas
est à la pointe de l'outil + son dépassement (sa longueur hors de la
pince). Tout le long du parcours simulé (coupes ET déplacements
rapides: ses sommets, et des points intermédiaires sur ses segments — une
longue ligne droite passait « à travers » une bride sans rien dire),
chaque cylindre est comparé:

- aux obstacles FIXES (l'étau ou le mandrin, la table, la pièce STEP):
  leur carte de hauteurs (le dessus vu d'en haut) dilatée au rayon du
  cylindre dit, en une lecture, la plus haute matière sous lui;
- à la MATIÈRE du brut telle qu'elle est À CE MOMENT (enlevement.Brut
  appliqué point par point, en Rust quand le noyau est là): un écrou qui
  descend dans une poche étroite touche ses parois, pas ce que l'outil
  vient d'enlever.

Un contact au-delà de la tolérance est une collision; les sommets
consécutifs d'un même contact font UN événement (le premier sommet, la
pénétration la plus forte).
"""

import math
import time
from typing import Callable, Dict, List, Optional, Sequence, Tuple

import numpy as np

#: en dessous (mm), un effleurement n'est pas une collision
TOLERANCE = 0.05
#: les sommets traités d'un coup pour la matière: entre deux, la barre
#: d'état avance et Annuler agit
PAQUET = 500
#: ce que dure un paquet, à peu près (s)
DUREE_PAQUET = 0.05
#: au plus ce nombre de points vérifiés le long du parcours (au-delà, le
#: pas entre deux points s'allonge)
POINTS_MAX = 2_000_000


def _grille(xs, ys, marge: float, pas: float = None):
    from src.core.usinage3d import Grille
    x0, x1 = float(np.min(xs)) - marge, float(np.max(xs)) + marge
    y0, y1 = float(np.min(ys)) - marge, float(np.max(ys)) + marge
    if pas is None:
        pas = max(0.5, math.sqrt((x1 - x0) * (y1 - y0) / 250000.0))
    return Grille(x0, x1, y0, y1, pas=pas)


def _pas_borne(longueur, pas: float) -> float:
    """`pas`, allongé s'il ferait plus de POINTS_MAX points."""
    pas = max(float(pas), 1e-6)
    total = np.maximum(1.0, np.ceil(longueur / pas - 1e-9)).sum()
    return pas * total / POINTS_MAX if total > POINTS_MAX else pas


def _points_du_parcours(xs, ys, zs, pas: float):
    """Le parcours point par point: ses sommets, et sur chaque segment
    plus long que `pas` (en XY) des points intermédiaires espacés d'au
    plus `pas`. Rend (x, y, z, sommet): `sommet` est celui où le segment
    ARRIVE (son outil, son dépassement); les points sont dans l'ordre du
    parcours, le dernier de chaque segment est son sommet."""
    n = len(xs)
    longueur = np.hypot(np.diff(xs), np.diff(ys))
    pas = _pas_borne(longueur, pas)
    morceaux = np.maximum(1, np.ceil(longueur / pas - 1e-9)).astype(np.int64)
    total = int(morceaux.sum())
    segment = np.repeat(np.arange(n - 1), morceaux)
    rang = np.arange(total) - np.repeat(np.cumsum(morceaux) - morceaux,
                                        morceaux) + 1
    f = rang / morceaux[segment]
    x = xs[segment] + f * (xs[segment + 1] - xs[segment])
    y = ys[segment] + f * (ys[segment + 1] - ys[segment])
    z = zs[segment] + f * (zs[segment + 1] - zs[segment])
    # (le sommet d'arrivée, exactement)
    bout = rang == morceaux[segment]
    x[bout], y[bout], z[bout] = (xs[segment[bout] + 1], ys[segment[bout] + 1],
                                 zs[segment[bout] + 1])
    return (np.concatenate([xs[:1], x]), np.concatenate([ys[:1], y]),
            np.concatenate([zs[:1], z]),
            np.concatenate([[0], segment + 1]))


def _disque(rayon_cases: float) -> Tuple[np.ndarray, np.ndarray]:
    r = int(math.ceil(rayon_cases))
    dj, di = np.mgrid[-r:r + 1, -r:r + 1]
    garde = dj * dj + di * di <= rayon_cases * rayon_cases + 1e-9
    return dj[garde], di[garde]


def _matiere_python(b, x, y, z, coupe, formes, depasse, cylindres,
                    pas: float, tolerance: float, premier: bool):
    """Le parcours point par point: l'outil enlève la matière jusqu'au
    point, PUIS chaque cylindre de la broche est comparé à ce qu'il reste
    sous lui — ni la matière déjà partie (une fausse alerte), ni celle qui
    ne l'est pas encore. Rend (n, cylindres, 4): la pénétration la plus
    forte de chaque sommet (0: aucune) et le point du premier contact.
    `formes`: l'outil de chaque sommet. (`noyau.broche` en Rust)"""
    n = len(x)
    contacts = np.zeros((n, len(cylindres), 4))
    disques = [_disque(r / b.pas) for r, _z in cylindres]
    plus_bas = min(z0 for _r, z0 in cylindres)
    plafond = b.z_haut - tolerance

    def verifier_point(i, px, py, pz):
        ci = math.floor((px - b.x0) / b.pas)
        cj = math.floor((py - b.y0) / b.pas)
        for k, ((_r, z0), (dj, di)) in enumerate(zip(cylindres, disques)):
            bas = pz + depasse[i] + z0
            if not bas < plafond:
                continue
            J, I = cj + dj, ci + di
            dans = (J >= 0) & (J < b.ny) & (I >= 0) & (I < b.nx)
            if not dans.any():
                continue
            haut = float(b.h[J[dans], I[dans]].max())
            if haut > bas + tolerance:
                c = contacts[i, k]
                if c[0] == 0.0:
                    c[1:] = px, py, pz
                c[0] = max(c[0], haut - bas)

    if premier:
        verifier_point(0, x[0], y[0], z[0])
    for i in range(1, n):
        x0, y0, z0 = float(x[i - 1]), float(y[i - 1]), float(z[i - 1])
        x1, y1, z1 = float(x[i]), float(y[i]), float(z[i])
        if not min(z0, z1) + depasse[i] + plus_bas < plafond:
            # la broche reste au-dessus du brut: rien à regarder
            if coupe[i]:
                b.passer(x0, y0, z0, x1, y1, z1, formes[i])
            continue
        dx, dy, dz = x1 - x0, y1 - y0, z1 - z0
        morceaux = max(1, math.ceil(math.hypot(dx, dy) / pas - 1e-9))
        avant = (x0, y0, z0)
        for q in range(1, morceaux + 1):
            f = q / morceaux
            p = ((x1, y1, z1) if q == morceaux
                 else (x0 + f * dx, y0 + f * dy, z0 + f * dz))
            if coupe[i]:
                b.passer(*avant, *p, formes[i])
            verifier_point(i, *p)
            avant = p
    return contacts


def _contacts_matiere(b, res, xs, ys, zs, dep, outils, pile, formes,
                      pas: float, progression) -> List[Tuple]:
    """Les contacts de la broche avec la matière du brut `b` (modifié):
    [(sommet, composant, obstacle, pénétration, x, y, z)]."""
    from src.core import noyau, sim3d
    from src.core.vcarve import avancer
    n = len(xs)
    coupe = np.asarray(res.get('k'), dtype=int) == sim3d.COUPE
    defaut = {'forme': 'plate', 'rayon': 1.0}
    cylindres = np.array([(r, z0) for _c, r, z0, _z1 in pile], dtype=float)
    pas = _pas_borne(np.hypot(np.diff(xs), np.diff(ys)), pas)
    noms = list(dict.fromkeys(outils))
    natifs = [noyau.outil(formes.get(o) or defaut, max(1e-3, float(
        (formes.get(o) or defaut).get('rayon', 1.0)))) for o in noms]
    natif = noyau.actif() and None not in natifs
    rangs = np.asarray(sim3d.codes_outils(outils)) if natif else None
    contacts, a, lot = [], 0, PAQUET
    while a < n - 1:
        fin = min(n, a + 1 + lot)
        avancer(progression, 0.3 + 0.7 * a / n, f"matière: sommet {a}/{n}")
        t = time.perf_counter()
        q = slice(a, fin)
        communs = (dep[q], cylindres, pas, TOLERANCE, a == 0)
        if natif:
            c = noyau.broche(b, xs[q], ys[q], zs[q], coupe[q], rangs[q],
                             natifs, *communs)
        else:
            c = _matiere_python(b, xs[q], ys[q], zs[q], coupe[q],
                                [formes.get(o) or defaut for o in outils[q]],
                                *communs)
        for i, k in zip(*np.nonzero(c[:, :, 0])):
            contacts.append((a + int(i), pile[k][0], "matière du brut",
                             *(float(v) for v in c[i, k])))
        a = fin - 1
        t = time.perf_counter() - t
        if t < DUREE_PAQUET / 2:
            lot *= 2
        elif t > DUREE_PAQUET * 2:
            lot = max(20, lot // 2)
    return contacts


def hors_courses(res: Dict, machine: Dict) -> List[Dict]:
    """Les axes où le parcours est plus ÉTENDU que la course de la
    machine: [{'axe', 'etendue', 'course', 'de', 'a'}].

    Où la pièce est posée sur la table, NeoDrive ne le sait pas (c'est le
    palpage qui le dit): seul ce qui ne tient nulle part est signalé.
    Sommets de COUPE seulement, en X et Y: les approches et les hauteurs
    de dégagement simulées sont en partie supposées."""
    from src.core import machine as mc
    from src.core.sim3d import COUPE
    m = mc.normaliser(machine)
    coupe = np.asarray(res.get('k') or [], dtype=int) == COUPE
    # (le genre est celui du segment qui ARRIVE: son départ compte aussi)
    coupe[:-1] |= coupe[1:]
    sortie = []
    for axe, cle in (('X', 'course_x'), ('Y', 'course_y')):
        valeurs = np.asarray(res.get(axe.lower()) or [], dtype=float)
        if len(coupe) == len(valeurs):
            valeurs = valeurs[coupe]
        if len(valeurs) < 2:
            continue
        de, a = float(valeurs.min()), float(valeurs.max())
        if a - de > float(m[cle]) + TOLERANCE:
            sortie.append({'axe': axe, 'etendue': a - de,
                           'course': float(m[cle]), 'de': de, 'a': a})
    return sortie


def verifier(res: Dict, depassements: Dict[str, float], machine: Dict,
             obstacles: Sequence[Tuple[str, np.ndarray]] = (),
             brut=None, formes: Dict = None, depassement_defaut: float = 20.0,
             progression: Callable = None) -> Dict:
    """Les collisions du parcours `res` (sim_cycles.simuler):
    {'evenements': [{'debut', 'fin', 'x', 'y', 'z', 'composant',
    'obstacle', 'penetration', 'outil'}], 'sommets', 'duree'}.

    `depassements`: la longueur hors pince de chaque outil (référence →
    mm); `obstacles`: [(nom, triangles)] fixes; `brut` (enlevement.Brut,
    intact) et `formes`: la matière, enlevée au fil du parcours."""
    from src.core import machine as mc
    from src.core.usinage3d import carte_piece, dilater_disque
    from src.core.vcarve import avancer
    debut_t = time.time()
    xs = np.asarray(res.get('x') or [], dtype=float)
    ys = np.asarray(res.get('y') or [], dtype=float)
    zs = np.asarray(res.get('z') or [], dtype=float)
    n = len(xs)
    sortie = {'evenements': [], 'sommets': n, 'duree': 0.0,
              'courses': hors_courses(res, machine)}
    if n < 2:
        return sortie
    outils = list(res.get('outil') or [''] * n)
    dep = np.array([float(depassements.get(o, depassement_defaut))
                    for o in outils])
    pile = mc.pile_broche(machine)
    r_max = max(r for _n, r, _a, _b in pile)
    # entre deux points vérifiés, moins d'un quart du plus petit rayon:
    # aucun cylindre n'enjambe un obstacle
    r_min = min(r for _n, r, _a, _b in pile)
    # (sommet, composant, obstacle, pénétration, x, y, z)
    contacts = []

    # 1. les obstacles fixes: une carte par obstacle, dilatée par rayon
    fixes = [(nom, np.asarray(t, dtype=float)) for nom, t in obstacles
             if t is not None and len(t)]
    if fixes:
        g = _grille(xs, ys, r_max + 5.0)
        px, py, pz, ps = _points_du_parcours(xs, ys, zs,
                                             max(g.pas, r_min / 4.0))
        j, i = g.indices(px, py)
        avancer(progression, 0.0, "obstacles fixes")
        for k, (nom, T) in enumerate(fixes):
            H = carte_piece(T, g, -1e9)
            cache = {}
            for composant, r, z0, _z1 in pile:
                D = dilater_disque(H, r / g.pas, cache)
                bas = pz + dep[ps] + z0
                pen = D[j, i] - bas
                for q in np.nonzero(pen > TOLERANCE)[0]:
                    contacts.append((int(ps[q]), composant, nom,
                                     float(pen[q]), float(px[q]),
                                     float(py[q]), float(pz[q])))
            avancer(progression, 0.3 * (k + 1) / len(fixes),
                    f"obstacles fixes ({nom})")

    # 2. la matière, telle qu'elle est quand la broche passe
    if brut is not None:
        b = brut.copie()
        b.remettre()
        contacts += _contacts_matiere(b, res, xs, ys, zs, dep, outils, pile,
                                      formes or {}, max(b.pas, r_min / 4.0),
                                      progression)
    avancer(progression, 1.0, "fini")

    # 3. les événements: un contact continu = un événement
    contacts.sort(key=lambda c: (c[1], c[2], c[0]))
    for c in contacts:
        idx, composant, obstacle, pen, cx, cy, cz = c
        dernier = sortie['evenements'][-1] if sortie['evenements'] else None
        if (dernier is not None and dernier['composant'] == composant
                and dernier['obstacle'] == obstacle
                and idx <= dernier['fin'] + 1):
            dernier['fin'] = idx
            if pen > dernier['penetration']:
                dernier['penetration'] = pen
            continue
        # (où la broche touche: un sommet, ou un point de son segment)
        sortie['evenements'].append({
            'debut': idx, 'fin': idx, 'x': cx, 'y': cy, 'z': cz,
            'composant': composant, 'obstacle': obstacle,
            'penetration': pen, 'outil': outils[idx]})
    sortie['evenements'].sort(key=lambda e: e['debut'])
    sortie['duree'] = time.time() - debut_t
    return sortie


def resume(rapport: Dict) -> str:
    """« ⚠ 2 collisions: écrou de pince contre l'étau (X… Y… Z…) … »."""
    ev = rapport.get('evenements') or []
    courses = [f"⚠ Hors course: le parcours va de {c['axe']} {c['de']:.1f} "
               f"à {c['a']:.1f} ({c['etendue']:.1f} mm), la machine a "
               f"{c['course']:.0f} mm en {c['axe']}"
               for c in rapport.get('courses') or []]
    if courses:
        reste = resume({**rapport, 'courses': []})
        return "\n".join(courses + [reste])
    if not ev:
        return (f"Aucune collision de la broche ni du porte-outil "
                f"({rapport.get('sommets', 0)} sommets vérifiés)")
    lignes = [f"⚠ {len(ev)} collision(s) de la broche ou du porte-outil:"]
    for e in ev[:6]:
        lignes.append(f"  {e['composant']} contre {e['obstacle']} — "
                      f"X {e['x']:.2f} Y {e['y']:.2f} Z {e['z']:.2f}, "
                      f"{e['penetration']:.2f} mm"
                      + (f" [{e['outil']}]" if e.get('outil') else ""))
    if len(ev) > 6:
        lignes.append(f"  … et {len(ev) - 6} autre(s)")
    return "\n".join(lignes)
