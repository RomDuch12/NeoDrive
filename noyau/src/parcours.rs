//! La lecture des séquences Datron (« $$$ »): les mouvements simples, les
//! arcs. Tout le reste est rendu à Python, à la ligne près
//! (src/core/sim_cycles.py et src/core/sim3d.py).
//!
//! Les sommets sont, au bit près, ceux de Python: mêmes formules, mêmes
//! fonctions de la bibliothèque C, et le `hypot` de `math`, porté ici.

use crate::{garde, ARGUMENTS, FAIT};
use std::f64::consts::PI;

const COUPE: u8 = 1;
const AIR: u8 = 2;
const RAPIDE: u8 = 3;
const DEPART: u8 = 0;

const EPS: f64 = 1e-9;
const MAX_POINTS_ARC: i64 = 64;

// ── les fonctions de `math` ────────────────────────────────────────────

/// `math.hypot` / `math.dist` de CPython (mathmodule.c, `vector_norm`): plus
/// exact que celui de la bibliothèque C, et le dernier bit compte.
fn norme<const N: usize>(mut v: [f64; N]) -> f64 {
    let mut max = 0.0f64;
    for x in v.iter_mut() {
        *x = x.abs();
        if *x > max {
            max = *x;
        }
    }
    if max.is_infinite() {
        return max;
    }
    if v.iter().any(|x| x.is_nan()) {
        return f64::NAN;
    }
    if max < 1e-300 {
        return max;
    }
    // la puissance de deux qui amène max dans [0,5; 1[
    let e = ((max.to_bits() >> 52) & 0x7ff) as i64 - 1022;
    let echelle = f64::from_bits(((1023 - e) as u64) << 52);
    let carre = |a: f64, b: f64| {
        let h = a * b;
        (h, a.mul_add(b, -h))
    };
    let somme = |a: f64, b: f64| {
        let h = a + b;
        (h, (a - h) + b)
    };
    let (mut c, mut f1, mut f2) = (1.0f64, 0.0f64, 0.0f64);
    for x in v {
        let x = x * echelle;
        let (ph, pl) = carre(x, x);
        let (sh, sl) = somme(c, ph);
        c = sh;
        f1 += pl;
        f2 += sl;
    }
    let mut h = (c - 1.0 + (f1 + f2)).sqrt();
    let (ph, pl) = carre(-h, h);
    let (sh, sl) = somme(c, ph);
    c = sh;
    f1 += pl;
    f2 += sl;
    let x = c - 1.0 + (f1 + f2);
    h += x / (2.0 * h);
    h / echelle
}

struct Arc {
    cx: f64,
    cy: f64,
    r: f64,
    a0: f64,
    balayage: f64,
    n: i64,
    depart: f64,
    fin: (f64, f64, f64),
}

impl Arc {
    /// `sim3d._points_arc`
    #[allow(clippy::too_many_arguments)]
    fn neuf(x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64, cx: f64,
            cy: f64, horaire: bool, tolerance: f64) -> Arc {
        let r = norme([x0 - cx, y0 - cy]);
        let mut arc = Arc {
            cx, cy, r, a0: 0.0, balayage: 0.0, n: 1, depart: z0,
            fin: (x1, y1, z1),
        };
        if r < EPS {
            return arc;
        }
        arc.a0 = (y0 - cy).atan2(x0 - cx);
        arc.balayage = (y1 - cy).atan2(x1 - cx) - arc.a0;
        if !(r.is_finite() && arc.balayage.is_finite()) {
            return arc; // « dX=1e999 »: un fichier abîmé
        }
        if horaire {
            if arc.balayage >= -EPS {
                arc.balayage -= 2.0 * PI;
            }
        } else if arc.balayage <= EPS {
            arc.balayage += 2.0 * PI;
        }
        let pas_max = 15.0 * (PI / 180.0);
        let pas = if r > tolerance {
            (2.0 * (1.0 - tolerance / r).clamp(-1.0, 1.0).acos()).min(pas_max)
        } else {
            pas_max
        };
        let n = (arc.balayage.abs() / pas.max(1e-6)).ceil();
        arc.n = (n as i64).clamp(1, MAX_POINTS_ARC);
        arc
    }

    fn point(&self, i: i64) -> (f64, f64, f64) {
        if i == self.n {
            return self.fin;
        }
        let t = i as f64 / self.n as f64;
        let a = self.a0 + self.balayage * t;
        (
            self.cx + self.r * a.cos(),
            self.cy + self.r * a.sin(),
            self.depart + (self.fin.2 - self.depart) * t,
        )
    }
}

// ── une ligne ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mot {
    Ligne,
    Rapide,
    Placement,
    Arc(bool),
}

/// X, Y, Z, dX, dY: donnés ou non.
type Coordonnees = [Option<f64>; 5];

/// `_MOUVEMENT_SIMPLE_RE`: le mot, puis « X= Y= Z= dX= dY= » dans cet ordre,
/// chacun après UN espace, et rien d'autre.
fn mouvement_simple(l: &[u8]) -> Option<(Mot, Coordonnees)> {
    let (mot, mut reste) = if let Some(r) = l.strip_prefix(b"Line") {
        (Mot::Ligne, r)
    } else if let Some(r) = l.strip_prefix(b"Rapid") {
        (Mot::Rapide, r)
    } else if let Some(r) = l.strip_prefix(b"PrePositioning") {
        (Mot::Placement, r)
    } else if let Some(r) = l.strip_prefix(b"Arc CW") {
        (Mot::Arc(true), r)
    } else if let Some(r) = l.strip_prefix(b"Arc CCW") {
        (Mot::Arc(false), r)
    } else {
        return None;
    };
    let mut c: Coordonnees = [None; 5];
    for (k, nom) in [&b" X="[..], b" Y=", b" Z=", b" dX=", b" dY="]
        .iter()
        .enumerate()
    {
        if let Some(r) = reste.strip_prefix(*nom) {
            let (v, apres) = nombre(r)?;
            c[k] = Some(v);
            reste = apres;
        }
    }
    reste.is_empty().then_some((mot, c))
}

/// Un nombre: `[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?`, et ce qui le suit.
fn nombre(l: &[u8]) -> Option<(f64, &[u8])> {
    let chiffres = |mut i: usize| {
        let d = i;
        while l.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        (i, i - d)
    };
    let mut i = usize::from(matches!(l.first(), Some(b'+' | b'-')));
    let (j, entiers) = chiffres(i);
    i = j;
    let mut decimales = 0;
    if l.get(i) == Some(&b'.') {
        let (j, n) = chiffres(i + 1);
        i = j;
        decimales = n;
    }
    if entiers + decimales == 0 {
        return None;
    }
    if matches!(l.get(i), Some(b'e' | b'E')) {
        let signe = usize::from(matches!(l.get(i + 1), Some(b'+' | b'-')));
        let (j, n) = chiffres(i + 1 + signe);
        if n > 0 {
            i = j;
        }
    }
    // (que des caractères ASCII: la conversion ne peut pas échouer)
    let v = std::str::from_utf8(&l[..i]).ok()?.parse().ok()?;
    Some((v, &l[i..]))
}

/// Les lignes d'un texte, avec la position où chacune commence.
struct Lignes<'a> {
    texte: &'a [u8],
    ou: usize,
}

impl<'a> Lignes<'a> {
    fn suivante(&mut self) -> Option<(usize, &'a [u8])> {
        if self.ou >= self.texte.len() {
            return None;
        }
        let debut = self.ou;
        let reste = &self.texte[debut..];
        let n = reste.iter().position(|&c| c == b'\n').unwrap_or(reste.len());
        self.ou = debut + n + 1;
        Some((debut, &reste[..n]))
    }
}

fn commence(l: &[u8], mots: &[&[u8]]) -> bool {
    mots.iter().any(|m| l.starts_with(m))
}

// ── la simulation d'une séquence (sim_cycles) ──────────────────────────

/// L'état de la simulation, lu et rendu.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Etat {
    /// où reprendre dans le texte (octets), et combien de lignes sont passées
    pub ou: i64,
    pub lignes: i64,
    /// la position de l'outil, en coordonnées machine
    pub px: f64,
    pub py: f64,
    pub pz: f64,
    /// le repère: origine, miroir, cosinus et sinus de l'angle
    pub ox: f64,
    pub oy: f64,
    pub oz: f64,
    pub mx: f64,
    pub my: f64,
    pub c: f64,
    pub s: f64,
    /// l'avance en cours, et le rang du dernier « Feed » passé (-1: aucun)
    pub avance: f64,
    pub feed: i64,
    /// combien de sommets encore avant l'arrêt de la simulation
    pub place: i64,
    /// combien de sommets écrits par cet appel
    pub ecrits: i64,
}

/// Une ligne « Feed … » déjà comprise par Python. `avance` NaN: elle ne
/// change rien à l'avance.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Feed {
    pub debut: i64,
    pub longueur: i64,
    pub avance: f64,
}

/// La ligne à `etat.ou` est à Python.
pub const A_PYTHON: i32 = 1;
/// Plus de place dans les tableaux: les vider, et rappeler.
pub const PLEIN: i32 = 2;
/// Le plafond de sommets est atteint: la simulation s'arrête.
pub const TRONQUE: i32 = 3;

/// `Simulation._sequence`, tant que les lignes sont simples.
///
/// # Safety
/// `texte`: n octets; `feeds`: n_feeds, dont les textes sont dans `textes`
/// (n_textes octets); `x`, `y`, `z`, `k`, `f`: `capacite`.
#[no_mangle]
pub unsafe extern "C" fn nd_sequence(
    texte: *const u8, n: i64, etat: *mut Etat, feeds: *const Feed,
    n_feeds: i64, textes: *const u8, n_textes: i64, x: *mut f64, y: *mut f64,
    z: *mut f64, k: *mut u8, f: *mut f64, capacite: i64,
) -> i32 {
    garde(|| {
        if n < 0 || n_feeds < 0 || n_textes < 0 || capacite < MAX_POINTS_ARC {
            return ARGUMENTS;
        }
        let texte = std::slice::from_raw_parts(texte, n as usize);
        let feeds = std::slice::from_raw_parts(feeds, n_feeds as usize);
        let textes = std::slice::from_raw_parts(textes, n_textes as usize);
        let capacite = capacite as usize;
        let x = std::slice::from_raw_parts_mut(x, capacite);
        let y = std::slice::from_raw_parts_mut(y, capacite);
        let z = std::slice::from_raw_parts_mut(z, capacite);
        let k = std::slice::from_raw_parts_mut(k, capacite);
        let f = std::slice::from_raw_parts_mut(f, capacite);
        let mut connus = Vec::with_capacity(feeds.len());
        for e in feeds {
            let (a, b) = (e.debut as usize, (e.debut + e.longueur) as usize);
            let Some(t) = textes.get(a..b) else { return ARGUMENTS };
            connus.push((t, e.avance));
        }
        let e = &mut *etat;
        if e.ou < 0 {
            return ARGUMENTS;
        }
        let mut lignes = Lignes { texte, ou: e.ou as usize };
        let mut ecrits = 0usize;
        // la position ne vit que dans `e`: chaque sortie rend un état exact
        let code = loop {
            let Some((debut, l)) = lignes.suivante() else { break FAIT };
            e.ou = debut as i64;
            if l.is_empty() || l[0] == b'#' {
                e.lignes += 1;
                continue;
            }
            if l.contains(&b'#') {
                break A_PYTHON;
            }
            if l.starts_with(b"Feed") {
                // « Feed value=1500 »: une avance, sans technologie
                if let Some((v, b"")) =
                    l.strip_prefix(b"Feed value=").and_then(nombre)
                {
                    if v > 0.0 {
                        e.avance = v;
                    }
                    e.lignes += 1;
                    continue;
                }
                let Some(rang) = connus.iter().position(|c| c.0 == l) else {
                    break A_PYTHON;
                };
                if !connus[rang].1.is_nan() {
                    e.avance = connus[rang].1;
                }
                e.feed = rang as i64;
                e.lignes += 1;
                continue;
            }
            let Some((mot, c)) = mouvement_simple(l) else {
                if commence(l, &[b"Line", b"Rapid", b"PrePositioning",
                                 b"SafeRapid", b"Arc", b"MoveTo"]) {
                    break A_PYTHON;
                }
                e.lignes += 1;
                continue;
            };
            if ecrits + MAX_POINTS_ARC as usize > capacite {
                break PLEIN;
            }
            // la position, dans le repère courant
            let (dx, dy) = (e.px - e.ox, e.py - e.oy);
            let bx = e.mx * (e.c * dx + e.s * dy);
            let by = e.my * (-e.s * dx + e.c * dy);
            let bz = e.pz - e.oz;
            let (x1, y1) = (c[0].unwrap_or(bx), c[1].unwrap_or(by));
            let z1 = c[2].unwrap_or(bz);
            let arc = if let Mot::Arc(horaire) = mot {
                Some(Arc::neuf(bx, by, bz, x1, y1, z1,
                               bx + c[3].unwrap_or(0.0),
                               by + c[4].unwrap_or(0.0), horaire, 0.02))
            } else {
                None
            };
            let nb = arc.as_ref().map_or(1, |a| a.n);
            let mut tronque = false;
            for i in 1..=nb {
                if e.place <= 0 {
                    tronque = true;
                    break;
                }
                let (qx, qy, qz) = match &arc {
                    Some(a) => a.point(i),
                    None => (x1, y1, z1),
                };
                let genre = if matches!(mot, Mot::Rapide | Mot::Placement) {
                    RAPIDE
                } else if e.pz - e.oz <= 1e-9 || qz <= 1e-9 {
                    COUPE
                } else {
                    AIR
                };
                let (ux, uy) = (e.mx * qx, e.my * qy);
                e.px = e.ox + e.c * ux - e.s * uy;
                e.py = e.oy + e.s * ux + e.c * uy;
                e.pz = e.oz + qz;
                x[ecrits] = e.px;
                y[ecrits] = e.py;
                z[ecrits] = e.pz;
                k[ecrits] = genre;
                f[ecrits] = e.avance;
                ecrits += 1;
                e.place -= 1;
            }
            e.lignes += 1;
            if tronque {
                break TRONQUE;
            }
        };
        if code == FAIT {
            e.ou = n;
        }
        e.ecrits = ecrits as i64;
        code
    })
}

// ── le parcours d'une séquence seule (sim3d) ───────────────────────────

/// Un caractère de mot (`\w`, en ASCII)?
fn de_mot(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Une ligne que `sim3d._MOVE_RE` reconnaît? None: à Python de le dire.
fn est_mouvement(l: &[u8]) -> Option<bool> {
    for m in [&b"Line"[..], b"Rapid", b"PrePositioning"] {
        if let Some(r) = l.strip_prefix(m) {
            return match r.first() {
                None => Some(true),
                Some(c) if !c.is_ascii() => None,
                Some(&c) => Some(!de_mot(c)),
            };
        }
    }
    // « Arc CW … »; toute autre forme se lit en Python
    if l.starts_with(b"Arc CW ") || l.starts_with(b"Arc CCW ") {
        return Some(true);
    }
    if l.starts_with(b"Arc") { None } else { Some(false) }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Bilan {
    pub mouvements: i64,
    pub arcs: i64,
    pub ecrits: i64,
    pub longueur: f64,
}

/// Combien de mouvements (et d'arcs) dans ces lignes. Rend 1 si l'une d'elles
/// n'est pas de la forme simple: tout le parcours se lit alors en Python.
///
/// # Safety
/// `texte`: n octets.
#[no_mangle]
pub unsafe extern "C" fn nd_compter(texte: *const u8, n: i64, bilan: *mut Bilan) -> i32 {
    garde(|| {
        if n < 0 {
            return ARGUMENTS;
        }
        let texte = std::slice::from_raw_parts(texte, n as usize);
        let mut b = Bilan::default();
        let mut lignes = Lignes { texte, ou: 0 };
        while let Some((_, l)) = lignes.suivante() {
            match est_mouvement(l.trim_ascii()) {
                None => return A_PYTHON,
                Some(false) => continue,
                Some(true) => {}
            }
            let Some((mot, _)) = mouvement_simple(l.trim_ascii()) else {
                return A_PYTHON;
            };
            b.mouvements += 1;
            b.arcs += matches!(mot, Mot::Arc(_)) as i64;
        }
        *bilan = b;
        FAIT
    })
}

/// `sim3d.parcours_3d`: les sommets, le genre de chacun, la longueur coupée.
///
/// # Safety
/// `texte`: n octets; `x`, `y`, `z`, `k`: `capacite`.
#[no_mangle]
pub unsafe extern "C" fn nd_parcours(
    texte: *const u8, n: i64, pas: i64, budget: i64, tolerance: f64,
    x: *mut f64, y: *mut f64, z: *mut f64, k: *mut u8, capacite: i64,
    bilan: *mut Bilan,
) -> i32 {
    garde(|| {
        if n < 0 || pas < 1 || capacite < 0 {
            return ARGUMENTS;
        }
        let texte = std::slice::from_raw_parts(texte, n as usize);
        let capacite = capacite as usize;
        let xs = std::slice::from_raw_parts_mut(x, capacite);
        let ys = std::slice::from_raw_parts_mut(y, capacite);
        let zs = std::slice::from_raw_parts_mut(z, capacite);
        let ks = std::slice::from_raw_parts_mut(k, capacite);
        let mut m = 0usize;
        let mut poser = |m: &mut usize, p: (f64, f64, f64), genre: u8| {
            if *m >= capacite {
                return false;
            }
            (xs[*m], ys[*m], zs[*m], ks[*m]) = (p.0, p.1, p.2, genre);
            *m += 1;
            true
        };
        let mut b = Bilan::default();
        let (mut px, mut py, mut pz) = (None, None, None);
        let mut dernier = None;
        let mut rang = 0i64;
        let mut lignes = Lignes { texte, ou: 0 };
        while let Some((_, l)) = lignes.suivante() {
            let Some((mot, c)) = mouvement_simple(l.trim_ascii()) else {
                continue;
            };
            b.mouvements += 1;
            let (nx, ny, nz) = (c[0].or(px), c[1].or(py), c[2].or(pz));
            let rapide = matches!(mot, Mot::Rapide | Mot::Placement);
            let genre = if rapide {
                RAPIDE
            } else if pz.is_some_and(|z| z <= 0.0) || nz.is_some_and(|z| z <= 0.0) {
                COUPE
            } else {
                AIR
            };
            let (Some(x0), Some(y0), Some(z0)) = (px, py, pz) else {
                (px, py, pz) = (nx, ny, nz);
                if let (Some(x1), Some(y1), Some(z1), 0) = (nx, ny, nz, m) {
                    if !poser(&mut m, (x1, y1, z1), DEPART) {
                        return ARGUMENTS;
                    }
                    dernier = Some(DEPART);
                }
                continue;
            };
            // (une position connue le reste)
            let (x1, y1, z1) = (nx.unwrap_or(x0), ny.unwrap_or(y0), nz.unwrap_or(z0));
            rang += 1;
            let garder = pas == 1 || rang % pas == 0
                || dernier.is_some_and(|d| d != genre);
            let mut place = true;
            if let Mot::Arc(horaire) = mot {
                b.arcs += 1;
                let cx = x0 + c[3].unwrap_or(0.0);
                let cy = y0 + c[4].unwrap_or(0.0);
                if genre == COUPE {
                    let r = norme([x0 - cx, y0 - cy]);
                    let a0 = (y0 - cy).atan2(x0 - cx);
                    let mut a = (y1 - cy).atan2(x1 - cx) - a0;
                    if horaire {
                        if a >= -EPS {
                            a -= 2.0 * PI;
                        }
                    } else if a <= EPS {
                        a += 2.0 * PI;
                    }
                    b.longueur += norme([r * a.abs(), z1 - z0]);
                }
                if pas == 1 && (m as i64) < budget {
                    let arc = Arc::neuf(x0, y0, z0, x1, y1, z1, cx, cy, horaire,
                                        tolerance);
                    for i in 1..=arc.n {
                        place &= poser(&mut m, arc.point(i), genre);
                    }
                    dernier = Some(genre);
                } else if garder {
                    place = poser(&mut m, (x1, y1, z1), genre);
                    dernier = Some(genre);
                }
            } else {
                if genre == COUPE {
                    b.longueur += norme([x0 - x1, y0 - y1, z0 - z1]);
                }
                if garder {
                    place = poser(&mut m, (x1, y1, z1), genre);
                    dernier = Some(genre);
                }
            }
            if !place {
                return ARGUMENTS;
            }
            (px, py, pz) = (Some(x1), Some(y1), Some(z1));
        }
        // le dernier sommet est toujours la vraie fin du parcours
        if let (Some(x1), Some(y1), Some(z1)) = (px, py, pz) {
            if m > 0 && (xs[m - 1], ys[m - 1], zs[m - 1]) != (x1, y1, z1) {
                if m >= capacite {
                    return ARGUMENTS;
                }
                (xs[m], ys[m], zs[m], ks[m]) =
                    (x1, y1, z1, dernier.unwrap_or(DEPART));
                m += 1;
            }
        }
        b.ecrits = m as i64;
        *bilan = b;
        FAIT
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_nombres() {
        for (t, v) in [("5", 5.0), ("-5.25", -5.25), (".5", 0.5), ("5.", 5.0),
                       ("+1e-3", 1e-3), ("1.5E+2", 150.0)] {
            assert_eq!(nombre(t.as_bytes()), Some((v, &b""[..])), "{t}");
        }
        assert_eq!(nombre(b"1e"), Some((1.0, &b"e"[..])));
        assert_eq!(nombre(b"-"), None);
        assert_eq!(nombre(b"."), None);
        assert_eq!(nombre(b"nan"), None);
        assert_eq!(nombre(b"inf"), None);
    }

    #[test]
    fn les_lignes_simples_et_les_autres() {
        let (m, c) = mouvement_simple(b"Line X=1 Z=-2.5").unwrap();
        assert_eq!((m, c[0], c[1], c[2]), (Mot::Ligne, Some(1.0), None, Some(-2.5)));
        let (m, c) = mouvement_simple(b"Arc CCW X=1 Y=2 dX=3 dY=4").unwrap();
        assert_eq!((m, c[3], c[4]), (Mot::Arc(false), Some(3.0), Some(4.0)));
        assert!(mouvement_simple(b"Line").is_some());
        for l in [&b"Line Y=1 X=2"[..], b"Line X=a", b"Line  X=1", b"LineX=1",
                  b"Arc X=1 radius=2", b"Line X=1 ", b"Spindle On"] {
            assert!(mouvement_simple(l).is_none(), "{:?}", l);
        }
    }

    #[test]
    fn la_norme() {
        assert_eq!(norme([3.0, 4.0]), 5.0);
        assert_eq!(norme([0.0, 0.0]), 0.0);
        assert_eq!(norme([2.0, 3.0, 6.0]), 7.0);
        assert_eq!(norme([-1e-12, 0.0]), 1e-12);
        assert_eq!(norme([f64::NAN, f64::NEG_INFINITY]), f64::INFINITY);
        assert!(norme([1.0, f64::NAN]).is_nan());
    }
}
