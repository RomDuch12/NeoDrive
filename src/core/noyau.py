"""Le noyau de calcul, en Rust (dossier noyau/): les boucles que ni Python ni
numpy ne font vite — la matière enlevée, les cartes de hauteurs, le squelette
d'une image, l'image de la vue 3D, la lecture des séquences, les surfaces
d'une pièce STEP.

La bibliothèque (`neodrive_noyau.dll`) sort de `tools/construire_noyau.py`;
l'exe l'emporte. Sans elle, NeoDrive fait la même chose en Python, plus
lentement: chaque appelant demande `actif()` et garde son code Python, qui est
aussi la référence des tests (tests/test_noyau.py). NEODRIVE_SANS_NOYAU=1
force Python.

Ici on valide TOUT avant d'appeler (types, tailles, contiguïté): de l'autre
côté, il n'y a plus que des adresses. ctypes lâche le verrou de Python pendant
l'appel: la fenêtre reste vivante, et le noyau prend tous les cœurs.
"""

import ctypes
import os
import sys
from contextlib import contextmanager
from ctypes import POINTER, Structure, byref, c_double, c_int32, c_int64, c_void_p

import numpy as np

#: la version de l'interface: celle de noyau/src/lib.rs
ABI = 4
NOM = 'neodrive_noyau.dll'

#: les genres d'outil (noyau/src/matiere.rs) — « filet » coupe comme une plate
GENRES = {'plate': 0, 'filet': 0, 'boule': 1, 'cone': 2, 'tslot': 3}

#: ce que rendent les fonctions qui lisent un parcours
FAIT, A_PYTHON, PLEIN, TRONQUE = 0, 1, 2, 3


class Outil(Structure):
    _fields_ = [('genre', c_int32), ('reserve', c_int32), ('rayon', c_double),
                ('tangente', c_double), ('pointe', c_double),
                ('hauteur', c_double)]


class Brut(Structure):
    _fields_ = [('ny', c_int64), ('nx', c_int64), ('x0', c_double),
                ('y0', c_double), ('pas', c_double), ('z_bas', c_double),
                ('z_haut', c_double), ('court2', c_double),
                ('phases', c_int64), ('rayon_fin', c_int64)]


class Suivi(Structure):
    _fields_ = [('pas', c_double), ('tolerance', c_double),
                ('premier', c_int64), ('n_cylindres', c_int64)]


class Etat(Structure):
    _fields_ = [('ou', c_int64), ('lignes', c_int64)] + [
        (n, c_double) for n in ('px', 'py', 'pz', 'ox', 'oy', 'oz', 'mx',
                                'my', 'c', 's', 'avance')] + [
        ('feed', c_int64), ('place', c_int64), ('ecrits', c_int64)]


class Feed(Structure):
    _fields_ = [('debut', c_int64), ('longueur', c_int64),
                ('avance', c_double)]


class Bilan(Structure):
    _fields_ = [('mouvements', c_int64), ('arcs', c_int64),
                ('ecrits', c_int64), ('longueur', c_double)]


class Plume(Structure):
    _fields_ = [('rgba', c_double * 4), ('epaisseur', c_double),
                ('biais', c_double), ('derriere', c_double),
                ('lisse', c_int64)]


class Trace(Structure):
    _fields_ = [('segments', c_int64), ('mouvements', c_int64),
                ('z_bas', c_double), ('z_haut', c_double)]


class Plan(Structure):
    _fields_ = [('ny', c_int64), ('nx', c_int64), ('x0', c_double),
                ('y0', c_double), ('pas', c_double),
                ('tolerance', c_double)]


class Bspline(Structure):
    _fields_ = [('pu', c_int64), ('pv', c_int64), ('nu', c_int64),
                ('nv', c_int64), ('poles', c_void_p), ('poids', c_void_p),
                ('u', c_void_p), ('v', c_void_p)]


_V, _N, _D = c_void_p, c_int64, c_double
_SIGNATURES = {
    'nd_enlever': [_V, POINTER(Brut), _V, _V, _N, _V, _V, _V, _V, _V, _N,
                   POINTER(Outil)],
    'nd_broche': [_V, POINTER(Brut), _V, _V, _N, _V, _V, _V, _V, _V, _N,
                  POINTER(Outil), _V, POINTER(Suivi), _V, _V],
    'nd_carte_piece': [_V, _N, _N, _N, _D, _D, _D, _V, _V, _D, _V],
    'nd_dilater': [_V, _N, _N, _V, _N, _V, _N],
    'nd_distance': [_V, _N, _N, _V],
    'nd_anneaux': [_V, _V, POINTER(Plan), _V, _V, _V, _N, _V, POINTER(_V)],
    'nd_anneaux_lire': [_V, _V, _V, _V],
    'nd_simplifier': [_V, _N, _D, POINTER(_N)],
    'nd_proche': [_V, _N, _N, _D, _V],
    'nd_amincir': [_V, _N, _N, _N],
    'nd_retirer_escaliers': [_V, _N, _N],
    'nd_sequence': [_V, _N, POINTER(Etat), POINTER(Feed), _N, _V, _N,
                    _V, _V, _V, _V, _V, _N],
    'nd_compter': [_V, _N, POINTER(Bilan)],
    'nd_parcours': [_V, _N, _N, _N, _D, _V, _V, _V, _V, _N, POINTER(Bilan)],
    'nd_niveaux': [_V, _N, _V, _N, POINTER(_N)],
    'nd_trace': [_V, _N, _V, _N, POINTER(Trace)],
    'nd_bornes': [_V, _N, _V],
    'nd_epurer': [_V, _N, _V, POINTER(_N)],
    'nd_opaques': [_V, _V, _V, _V, _N, _N, _N, _V, _V],
    'nd_transparents': [_V, _V, _V, _V, _V, _N, _N, _N, _V, _V, _V],
    'nd_traits': [_V, _N, POINTER(Plume), _N, _N, _V, _V, _V],
    'nd_bspline': [POINTER(Bspline), _V, _N, _V],
    'nd_bspline_grille': [POINTER(Bspline), _V, _N, _V, _N, _V],
    'nd_proches': [_V, _N, _V, _N, _V],
    'nd_affiner': [POINTER(Bspline), _V, _N, _V, _D, _N, _V],
    'nd_rayons_libres': [_V, _N, _V, _N, _V, _D, _V],
    'nd_dedans': [_V, _N, _V, _N, _V, _V],
}


class ErreurNoyau(RuntimeError):
    """Le noyau a refusé des arguments, ou s'est arrêté sur une faute."""


def chemin() -> str:
    """Où la bibliothèque doit être: dans l'exe, ou à côté de ce module."""
    dossier = getattr(sys, '_MEIPASS', None) or os.path.dirname(
        os.path.abspath(__file__))
    return os.path.join(dossier, NOM)


#: la bibliothèque (None: pas encore cherchée; False: pas là), et pourquoi
_dll = None
_raison = ""
_coupe = 0


def _charger():
    global _raison
    if os.environ.get('NEODRIVE_SANS_NOYAU', '') not in ('', '0'):
        _raison = "écarté (NEODRIVE_SANS_NOYAU)"
        return False
    ou = chemin()
    if not os.path.isfile(ou):
        _raison = "absent"
        return False
    try:
        dll = ctypes.CDLL(ou)
        dll.nd_abi.restype = ctypes.c_uint32
        dll.nd_abi.argtypes = []
        if dll.nd_abi() != ABI:
            _raison = f"d'une autre version ({dll.nd_abi()} au lieu de {ABI})"
            return False
        dll.nd_sources.restype = ctypes.c_char_p
        dll.nd_sources.argtypes = []
        dll.nd_fils_max.restype = None
        dll.nd_fils_max.argtypes = [ctypes.c_uint32]
        for nom, arguments in _SIGNATURES.items():
            f = getattr(dll, nom)
            f.argtypes = arguments
            f.restype = c_int32
    except (OSError, AttributeError) as e:
        _raison = f"illisible ({e})"
        return False
    _raison = ""
    return dll


def _lib():
    global _dll
    if _dll is None:
        _dll = _charger()
    return _dll


def actif() -> bool:
    """Le noyau répond-il? (Sinon: le code Python de chaque appelant.)"""
    return not _coupe and bool(_lib())


def etat() -> str:
    """« Rust », ou pourquoi le calcul se fait en Python."""
    return "Rust" if actif() else f"Python — noyau {_raison or 'coupé'}"


def empreinte() -> str:
    """L'empreinte des sources dont sort la bibliothèque chargée."""
    return _lib().nd_sources().decode('ascii') if _lib() else ""


def fils_max(n: int) -> None:
    """Au plus `n` fils (0: autant que de cœurs)."""
    if _lib():
        _lib().nd_fils_max(max(0, int(n)))


@contextmanager
def coupe():
    """Le temps du bloc, tout se calcule en Python (les tests comparent)."""
    global _coupe
    _coupe += 1
    try:
        yield
    finally:
        _coupe -= 1


def _verifier(code: int, nom: str) -> int:
    global _dll, _raison
    if code < 0:
        faute = ("arguments refusés" if code == -1 else
                 "arrêt sur une faute interne")
        if code != -1:
            # ce calcul-ci échoue; les suivants se font en Python
            _dll, _raison = False, f"écarté après une faute ({nom})"
        raise ErreurNoyau(f"{nom}: {faute}")
    return code


def _lu(a, genre, forme=None):
    """`a` en tableau contigu de ce genre, copié seulement s'il le faut."""
    t = np.ascontiguousarray(a, dtype=genre)
    if forme is not None and t.shape != forme:
        raise ValueError(f"forme {t.shape} au lieu de {forme}")
    return t


def _ecrit(a, genre, forme):
    """`a`, modifié sur place par le noyau: il doit déjà convenir."""
    if not (isinstance(a, np.ndarray) and a.dtype == genre
            and a.shape == forme and a.flags.c_contiguous
            and a.flags.writeable):
        raise ValueError("tableau à modifier sur place: genre, forme ou "
                         "rangement impossibles")
    return a


# ───────────────────────── la matière ─────────────────────────

def outil(forme, R: float):
    """L'outil du noyau pour une forme de `sim_cycles.forme_outil`, ou None
    si le noyau ne la connaît pas."""
    import math
    genre = GENRES.get(forme.get('forme', 'plate'))
    if genre is None or not math.isfinite(R):
        return None
    from src.core.enlevement import demi_angle
    return Outil(genre, 0, float(R), math.tan(demi_angle(forme)),
                 max(0.0, float(forme.get('pointe') or 0.0) / 2.0),
                 float(forme.get('hauteur', 1.0)))


def enlever(brut, x, y, z, coupe_, rangs, outils) -> None:
    """Passe les outils le long des sommets: le segment (i - 1, i) si
    `coupe_[i]`, avec `outils[rangs[i]]`, sur la carte de `brut`
    (enlevement.Brut)."""
    n, h, b, *t, table = _matiere(brut, x, y, z, coupe_, rangs, outils)
    _verifier(_lib().nd_enlever(
        h.ctypes.data, byref(b), t[0].ctypes.data, t[1].ctypes.data, n,
        *(a.ctypes.data for a in t[2:]), len(outils), table),
        "enlèvement de matière")


def _matiere(brut, x, y, z, coupe_, rangs, outils):
    n = len(x)
    ny, nx = brut.h.shape
    h = _ecrit(brut.h, np.float64, (ny, nx))
    b = Brut(ny, nx, brut.x0, brut.y0, brut.pas, brut.z_bas, brut.z_haut,
             (brut.SEGMENT_COURT * brut.pas) ** 2, brut.PHASES,
             brut.RAYON_TAMPON_FIN)
    return (n, h, b, _lu(brut.xc, np.float64, (nx,)),
            _lu(brut.yc, np.float64, (ny,)),
            *(_lu(a, np.float64, (n,)) for a in (x, y, z)),
            _lu(coupe_, np.uint8, (n,)), _lu(rangs, np.int32, (n,)),
            (Outil * max(1, len(outils)))(*outils))


def broche(brut, x, y, z, coupe_, rangs, outils, depasse, cylindres,
           pas: float, tolerance: float, premier: bool) -> np.ndarray:
    """`enlever`, la broche vérifiée en chemin: (n, cylindres, 4), la
    pénétration la plus forte de chaque sommet (0: aucune) et le point (x,
    y, z) du premier contact (collisions._matiere_python)."""
    n, h, b, *t, table = _matiere(brut, x, y, z, coupe_, rangs, outils)
    cylindres = _lu(cylindres, np.float64, (len(cylindres), 2))
    depasse = _lu(depasse, np.float64, (n,))
    contacts = np.zeros((n, len(cylindres), 4))
    suivi = Suivi(float(pas), float(tolerance), int(bool(premier)),
                  len(cylindres))
    _verifier(_lib().nd_broche(
        h.ctypes.data, byref(b), t[0].ctypes.data, t[1].ctypes.data, n,
        *(a.ctypes.data for a in t[2:]), len(outils), table,
        depasse.ctypes.data, byref(suivi), cylindres.ctypes.data,
        contacts.ctypes.data), "collisions de la broche")
    return contacts


# ───────────────────────── les cartes ─────────────────────────

def carte_piece(T, grille, fond: float) -> np.ndarray:
    T = _lu(T, np.float64)
    if T.ndim != 3 or T.shape[1:] != (3, 3):
        raise ValueError("triangles: (N, 3, 3) attendu")
    H = np.empty((grille.ny, grille.nx))
    xc = _lu(grille.xc, np.float64, (grille.nx,))
    yc = _lu(grille.yc, np.float64, (grille.ny,))
    _verifier(_lib().nd_carte_piece(
        T.ctypes.data, len(T), grille.ny, grille.nx, grille.x0, grille.y0,
        grille.pas, xc.ctypes.data, yc.ctypes.data, float(fond),
        H.ctypes.data), "carte de la pièce")
    return H


def dilater(H, rangees, colonnes: int = None) -> np.ndarray:
    """Le maximum de H sous un outil décrit par rangées [(dy, gauche,
    largeur)]: sortie[j, i] = max des H[j + dy, i - gauche … + largeur[."""
    H = _lu(H, np.float64)
    ny, nx = H.shape
    colonnes = nx if colonnes is None else int(colonnes)
    r = _lu(np.asarray(rangees, dtype=np.int64).reshape(-1, 3), np.int64)
    sortie = np.empty((ny, colonnes))
    _verifier(_lib().nd_dilater(
        H.ctypes.data, ny, nx, r.ctypes.data, len(r), sortie.ctypes.data,
        colonnes), "maxima de l'outil")
    return sortie


def distance(permis):
    """La distance de chaque case à la plus proche case interdite (en
    cases), ou None s'il n'y en a aucune."""
    permis = _lu(permis, bool)
    ny, nx = permis.shape
    sortie = np.empty((ny, nx))
    code = _verifier(_lib().nd_distance(
        permis.ctypes.data, ny, nx, sortie.ctypes.data), "distance")
    return None if code else sortie


def proche(masque, rayon: float) -> np.ndarray:
    """Les cases à `rayon` au plus (en cases) d'une case de `masque`."""
    masque = _lu(masque, bool)
    ny, nx = masque.shape
    sortie = np.empty((ny, nx), dtype=bool)
    _verifier(_lib().nd_proche(masque.ctypes.data, ny, nx, float(rayon),
                               sortie.ctypes.data), "cases proches")
    return sortie


def anneaux(champ, masque, grille, niveaux, tolerance=None) -> list:
    """Les courbes de niveau de `champ`, coupées au masque et simplifiées
    (`tolerance`; None: telles quelles): par niveau, ses polylignes."""
    champ = _lu(champ, np.float64, (grille.ny, grille.nx))
    masque = _lu(masque, bool, (grille.ny, grille.nx))
    niveaux = _lu(np.atleast_1d(niveaux), np.float64)
    xc = _lu(grille.xc, np.float64, (grille.nx,))
    yc = _lu(grille.yc, np.float64, (grille.ny,))
    plan = Plan(grille.ny, grille.nx, grille.x0, grille.y0, grille.pas,
                -1.0 if tolerance is None else max(0.0, float(tolerance)))
    compte, resultat = np.zeros(2, dtype=np.int64), c_void_p()
    _verifier(_lib().nd_anneaux(
        champ.ctypes.data, masque.ctypes.data, byref(plan), xc.ctypes.data,
        yc.ctypes.data, niveaux.ctypes.data, len(niveaux),
        compte.ctypes.data, byref(resultat)), "anneaux")
    points = np.empty((int(compte[0]), 2))
    fins, rangs = (np.empty(int(compte[1]), dtype=np.int64) for _ in range(2))
    _verifier(_lib().nd_anneaux_lire(
        resultat, points.ctypes.data, fins.ctypes.data, rangs.ctypes.data),
        "anneaux")
    sortie = [[] for _ in range(len(niveaux))]
    debut = 0
    for fin, rang in zip(fins.tolist(), rangs.tolist()):
        sortie[rang].append(points[debut:fin])
        debut = fin
    return sortie


def simplifier(points, tolerance: float) -> np.ndarray:
    """Douglas-Peucker d'une polyligne (N, 2)."""
    points = np.array(points, dtype=np.float64, order='C')
    if points.ndim != 2 or points.shape[1] != 2:
        raise ValueError("polyligne: (N, 2) attendu")
    reste = c_int64()
    _verifier(_lib().nd_simplifier(points.ctypes.data, len(points),
                                   float(tolerance), byref(reste)),
              "simplification")
    return points[:reste.value]


# ───────────────────────── le squelette ─────────────────────────

def amincir(m, tours: int) -> bool:
    """Au plus `tours` tours d'amincissement de l'image `m` (booléens, sur
    place). Vrai s'il en reste à faire."""
    m = _ecrit(m, np.bool_, m.shape)
    h, w = m.shape
    return bool(_verifier(_lib().nd_amincir(m.ctypes.data, h, w, int(tours)),
                          "amincissement"))


def retirer_escaliers(m) -> None:
    m = _ecrit(m, np.bool_, m.shape)
    h, w = m.shape
    _verifier(_lib().nd_retirer_escaliers(m.ctypes.data, h, w), "escaliers")


# ───────────────────────── les surfaces STEP ─────────────────────────

#: le degré le plus haut que le noyau évalue
DEGRE_MAX = 15


class Surface:
    """Une surface B-spline, rangée une fois pour toutes ses évaluations."""

    def __init__(self, pu, pv, poles, poids, u, v):
        nu, nv = len(poles), len(poles[0])
        if not (1 <= pu <= DEGRE_MAX and 1 <= pv <= DEGRE_MAX
                and nu > pu and nv > pv):
            raise ValueError("B-spline hors du noyau")
        # (gardés ici: la structure n'en tient que les adresses)
        self._tableaux = (_lu(poles, np.float64, (nu, nv, 3)),
                          _lu(poids, np.float64, (nu, nv)),
                          _lu(u, np.float64, (nu + pu + 1,)),
                          _lu(v, np.float64, (nv + pv + 1,)))
        self._c = Bspline(pu, pv, nu, nv,
                          *(a.ctypes.data for a in self._tableaux))

    @staticmethod
    def possible(pu, pv) -> bool:
        return 1 <= pu <= DEGRE_MAX and 1 <= pv <= DEGRE_MAX

    def points(self, uv) -> np.ndarray:
        uv = _lu(uv, np.float64, (len(uv), 2))
        sortie = np.empty((len(uv), 3))
        _verifier(_lib().nd_bspline(byref(self._c), uv.ctypes.data, len(uv),
                                    sortie.ctypes.data), "surface B-spline")
        return sortie

    def grille(self, us, vs) -> np.ndarray:
        """Les points de chaque u avec chaque v (v change le plus vite)."""
        us, vs = _lu(us, np.float64, (len(us),)), _lu(vs, np.float64,
                                                      (len(vs),))
        sortie = np.empty((len(us) * len(vs), 3))
        _verifier(_lib().nd_bspline_grille(
            byref(self._c), us.ctypes.data, len(us), vs.ctypes.data, len(vs),
            sortie.ctypes.data), "surface B-spline")
        return sortie

    def affiner(self, points, uv, bornes, h: float, tours: int) -> np.ndarray:
        """Les (u, v) des `points`, cherchés depuis les départs `uv`."""
        p = _lu(points, np.float64, (len(points), 3))
        uv = np.array(uv, dtype=np.float64, order='C')
        if uv.shape != (len(p), 2):
            raise ValueError("un départ (u, v) par point")
        b = _lu(bornes, np.float64, (4,))
        _verifier(_lib().nd_affiner(
            byref(self._c), p.ctypes.data, len(p), b.ctypes.data, float(h),
            int(tours), uv.ctypes.data), "projection sur une surface")
        return uv


def proches(points, grille) -> np.ndarray:
    """Pour chaque point, le rang du plus proche point de la grille."""
    p = _lu(points, np.float64, (len(points), 3))
    g = _lu(grille, np.float64, (len(grille), 3))
    rangs = np.empty(len(p), dtype=np.int64)
    _verifier(_lib().nd_proches(p.ctypes.data, len(p), g.ctypes.data, len(g),
                                rangs.ctypes.data), "points proches")
    return rangs


def rayons_libres(triangles, points, direction, depart: float) -> np.ndarray:
    """Le rayon de chaque point vers `direction` (unitaire) sort-il sans
    toucher un triangle au-delà de `depart`?"""
    triangles = _lu(triangles, np.float64)
    points = _lu(points, np.float64)
    if triangles.ndim != 3 or triangles.shape[1:] != (3, 3) \
            or points.ndim != 2 or points.shape[1] != 3:
        raise ValueError("(N, 3, 3) triangles et (M, 3) points attendus")
    direction = _lu(direction, np.float64, (3,))
    sortie = np.empty(len(points), dtype=bool)
    _verifier(_lib().nd_rayons_libres(
        triangles.ctypes.data, len(triangles), points.ctypes.data,
        len(points), direction.ctypes.data, float(depart),
        sortie.ctypes.data), "rayons")
    return sortie


def dedans(triangles, points, rayon) -> np.ndarray:
    """Chaque point est-il dans le solide? (parité des traversées)"""
    t = _lu(triangles, np.float64, (len(triangles), 3, 3))
    p = _lu(points, np.float64, (len(points), 3))
    d = _lu(rayon, np.float64, (3,))
    sortie = np.empty(len(p), dtype=np.uint8)
    _verifier(_lib().nd_dedans(
        t.ctypes.data, len(t), p.ctypes.data, len(p), d.ctypes.data,
        sortie.ctypes.data), "côté de la matière")
    return sortie.astype(bool)


# ───────────────────────── les parcours ─────────────────────────

class Lecteur:
    """La lecture d'une séquence, reprise là où elle s'était arrêtée."""

    #: sommets par appel: la barre d'état avance, Annuler agit
    PAR_APPEL = 65536

    def __init__(self, lignes, place: int):
        self.octets = '\n'.join(lignes).encode('utf-8', 'surrogatepass')
        self.etat = Etat(feed=-1)
        #: les lignes « Feed … » comprises: [(octets, avance ou NaN)]
        self.feeds = []
        n = max(64, min(self.PAR_APPEL, int(place) + 64))
        self._x, self._y, self._z, self._f = (np.empty(n) for _ in range(4))
        self._k = np.empty(n, dtype=np.uint8)

    def ligne(self) -> str:
        """La ligne que le noyau laisse à Python; la lecture reprendra
        après elle."""
        a = self.etat.ou
        b = self.octets.find(b'\n', a)
        b = len(self.octets) if b < 0 else b
        self.etat.ou = b + 1
        self.etat.lignes += 1
        return self.octets[a:b].decode('utf-8', 'surrogatepass')

    def avancer(self):
        """(code, x, y, z, k, avance): les sommets jusqu'à la prochaine
        ligne à lire en Python, au tableau plein ou à la fin."""
        textes = b''.join(t for t, _a in self.feeds)
        table = (Feed * max(1, len(self.feeds)))()
        debut = 0
        for case, (t, avance) in zip(table, self.feeds):
            case.debut, case.longueur, case.avance = debut, len(t), avance
            debut += len(t)
        code = _verifier(_lib().nd_sequence(
            ctypes.cast(ctypes.c_char_p(self.octets), c_void_p),
            len(self.octets), byref(self.etat), table, len(self.feeds),
            ctypes.cast(ctypes.c_char_p(textes), c_void_p), len(textes),
            self._x.ctypes.data, self._y.ctypes.data, self._z.ctypes.data,
            self._k.ctypes.data, self._f.ctypes.data, len(self._x)),
            "lecture d'une séquence")
        n = self.etat.ecrits
        return (code, self._x[:n].tolist(), self._y[:n].tolist(),
                self._z[:n].tolist(), self._k[:n].tolist(),
                self._f[:n].tolist())


def parcours(lignes, max_sommets: int, tolerance: float):
    """Le parcours de `sim3d.parcours_3d`: (x, y, z, k, mouvements, arcs,
    pas, longueur), ou None si une ligne n'est pas de la forme simple."""
    octets = '\n'.join(lignes).encode('utf-8', 'surrogatepass')
    texte = ctypes.cast(ctypes.c_char_p(octets), c_void_p)
    bilan = Bilan()
    if _verifier(_lib().nd_compter(texte, len(octets), byref(bilan)),
                 "lecture d'un parcours"):
        return None
    n = bilan.mouvements
    pas = 1 if n <= max_sommets else -(-n // int(max_sommets))
    place = n + 2 + (64 * bilan.arcs if pas == 1 else 0)
    x, y, z = (np.empty(place) for _ in range(3))
    k = np.empty(place, dtype=np.uint8)
    _verifier(_lib().nd_parcours(
        texte, len(octets), pas, int(max_sommets) * 3, float(tolerance),
        x.ctypes.data, y.ctypes.data, z.ctypes.data, k.ctypes.data, place,
        byref(bilan)), "lecture d'un parcours")
    m = bilan.ecrits
    return (x[:m], y[:m], z[:m], k[:m], bilan.mouvements, bilan.arcs, pas,
            bilan.longueur)


def _texte(texte: str, erreurs: str = 'surrogatepass'):
    octets = texte.encode('utf-8', erreurs)
    return octets, ctypes.cast(ctypes.c_char_p(octets), c_void_p)


def trace(texte: str, max_segments: int):
    """Le tracé en plan d'une séquence: ([(x1, y1, x2, y2, coupe)],
    (zmin, zmax), mouvements), ou None si elle se lit en Python."""
    octets, ou = _texte(texte)
    # (une ligne de mouvement fait au moins huit lettres)
    place = min(int(max_segments), len(octets) // 8 + 1)
    s = np.empty((place, 5))
    t = Trace()
    if _verifier(_lib().nd_trace(ou, len(octets), s.ctypes.data, place,
                                 byref(t)), "tracé d'une séquence"):
        return None
    s = s[:t.segments]
    segments = list(zip(*(s[:, k].tolist() for k in range(4)),
                        (s[:, 4] != 0).tolist()))
    z = (t.z_bas, t.z_haut) if t.z_bas <= t.z_haut else (None, None)
    return segments, z, t.mouvements


def bornes(texte: str):
    """(xmin, xmax, ymin, ymax, zmin) des cotes d'un texte (infinies sans
    cote), ou None s'il se lit en Python."""
    octets, ou = _texte(texte)
    b = np.empty(5)
    if _verifier(_lib().nd_bornes(ou, len(octets), b.ctypes.data),
                 "bornes d'un bloc"):
        return None
    return b.tolist()


def epurer(texte: str):
    """Le code (en octets) sans ses commentaires ni ses blancs en trop, ou
    None s'il se lit en Python."""
    octets, ou = _texte(texte, 'replace')
    sortie = np.empty(max(1, len(octets)), dtype=np.uint8)
    n = c_int64()
    if _verifier(_lib().nd_epurer(ou, len(octets), sortie.ctypes.data,
                                  byref(n)), "code sans commentaires"):
        return None
    return sortie[:n.value].tobytes()


def niveaux(texte: str):
    """Les Z différents des lignes de coupe d'un texte, triés; None si une
    ligne se lit en Python."""
    octets, ou = _texte(texte)
    place, trouves = 4096, c_int64()
    while True:
        sortie = np.empty(place)
        code = _verifier(_lib().nd_niveaux(
            ou, len(octets), sortie.ctypes.data, place, byref(trouves)),
            "niveaux Z")
        if code != PLEIN:
            return sortie[:trouves.value].tolist() if code == FAIT else None
        place = trouves.value


# ───────────────────────── l'image de la vue 3D ─────────────────────────

def _triangles(x, y, d, rgb):
    n = len(rgb)
    return (n, *(_lu(a, np.float64, (3, n)) for a in (x, y, d)),
            _lu(rgb, np.uint8, (n, 3)))


def opaques(x, y, d, rgb, largeur, hauteur, couleur, z) -> None:
    n, x, y, d, rgb = _triangles(x, y, d, rgb)
    taille = (largeur * hauteur,)
    _verifier(_lib().nd_opaques(
        x.ctypes.data, y.ctypes.data, d.ctypes.data, rgb.ctypes.data, n,
        largeur, hauteur, _ecrit(couleur, np.uint32, taille).ctypes.data,
        _ecrit(z, np.float32, taille).ctypes.data), "faces opaques")


def transparents(x, y, d, rgb, alpha, largeur, hauteur, couleur, z,
                 devant) -> None:
    n, x, y, d, rgb = _triangles(x, y, d, rgb)
    alpha = _lu(alpha, np.uint8, (n,))
    taille = (largeur * hauteur,)
    _verifier(_lib().nd_transparents(
        x.ctypes.data, y.ctypes.data, d.ctypes.data, rgb.ctypes.data,
        alpha.ctypes.data, n, largeur, hauteur,
        _ecrit(couleur, np.uint32, taille).ctypes.data,
        _lu(z, np.float32, taille).ctypes.data,
        _ecrit(devant, np.float32, taille).ctypes.data), "faces transparentes")


def traits(segments, rgba, epaisseur, lisse, biais, derriere, largeur,
           hauteur, couleur, z, devant=None) -> None:
    """Les `segments` (N, 8): x, y, d en t = 0, dx, dy, dd, t0, t1."""
    s = _lu(segments, np.float64, (len(segments), 8))
    plume = Plume((c_double * 4)(*(float(v) for v in rgba)), float(epaisseur),
                  float(biais), float(derriere), int(bool(lisse)))
    taille = (largeur * hauteur,)
    z = _lu(z, np.float32, taille)
    devant = None if devant is None else _lu(devant, np.float32, taille)
    _verifier(_lib().nd_traits(
        s.ctypes.data, len(s), byref(plume), largeur, hauteur,
        _ecrit(couleur, np.uint32, taille).ctypes.data, z.ctypes.data,
        None if devant is None else devant.ctypes.data), "traits")
