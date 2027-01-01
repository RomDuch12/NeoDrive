//! Les surfaces d'une pièce STEP (src/io/vecteur/step3d.py): une B-spline
//! évaluée en des milliers de points, un contour ramené sur sa surface, et de
//! quel côté est la matière.
//!
//! Les opérations se font dans l'ordre de la version Python: les deux rendent
//! les mêmes nombres, au bit près.

use crate::fils;
use crate::{garde, ARGUMENTS, FAIT};

/// Degré le plus haut qu'on évalue ici (au-delà: Python).
const DEGRE_MAX: usize = 15;

/// Une surface B-spline: `nu`·`nv` pôles, leurs poids, les deux vecteurs de
/// nœuds (nu + pu + 1 et nv + pv + 1).
#[repr(C)]
pub struct Bspline {
    pu: i64,
    pv: i64,
    nu: i64,
    nv: i64,
    poles: *const f64,
    poids: *const f64,
    u: *const f64,
    v: *const f64,
}

struct Surface<'a> {
    pu: usize,
    pv: usize,
    nv: usize,
    poles: &'a [f64],
    poids: &'a [f64],
    u: &'a [f64],
    v: &'a [f64],
}

type Base = [f64; DEGRE_MAX + 1];

/// `step3d._bases` pour un seul paramètre: l'intervalle, les p + 1 valeurs.
fn bases(p: usize, noeuds: &[f64], u: f64, n: &mut Base) -> usize {
    let dernier = noeuds.len() - p - 2;
    // searchsorted(side='right') - 1 (un NaN se range après tout)
    let k = noeuds.partition_point(|&x| x <= u || u.is_nan());
    let k = k.saturating_sub(1).clamp(p, dernier);
    let (mut gauche, mut droite) = ([0.0; DEGRE_MAX + 1], [0.0; DEGRE_MAX + 1]);
    n[0] = 1.0;
    for j in 1..=p {
        gauche[j] = u - noeuds[k + 1 - j];
        droite[j] = noeuds[k + j] - u;
        let mut sauve = 0.0;
        for r in 0..j {
            let den: f64 = droite[r + 1] + gauche[j - r];
            let tmp = if den.abs() > 1e-14 { n[r] / den } else { 0.0 };
            n[r] = sauve + droite[r + 1] * tmp;
            sauve = gauche[j - r] * tmp;
        }
        n[j] = sauve;
    }
    k
}

impl<'a> Surface<'a> {
    unsafe fn lire(b: &Bspline) -> Option<Surface<'a>> {
        let max = DEGRE_MAX as i64;
        if !(1..=max).contains(&b.pu) || !(1..=max).contains(&b.pv)
            || b.nu <= b.pu || b.nv <= b.pv
        {
            return None;
        }
        let (pu, pv) = (b.pu as usize, b.pv as usize);
        let (nu, nv) = (b.nu as usize, b.nv as usize);
        Some(Surface {
            pu, pv, nv,
            poles: std::slice::from_raw_parts(b.poles, nu * nv * 3),
            poids: std::slice::from_raw_parts(b.poids, nu * nv),
            u: std::slice::from_raw_parts(b.u, nu + pu + 1),
            v: std::slice::from_raw_parts(b.v, nv + pv + 1),
        })
    }

    fn point(&self, u: f64, v: f64) -> [f64; 3] {
        let (mut nu, mut nv) = ([0.0; DEGRE_MAX + 1], [0.0; DEGRE_MAX + 1]);
        let ku = bases(self.pu, self.u, u, &mut nu);
        let kv = bases(self.pv, self.v, v, &mut nv);
        self.somme(ku, &nu, kv, &nv)
    }

    fn somme(&self, ku: usize, nu: &Base, kv: usize, nv: &Base) -> [f64; 3] {
        let mut num = [0.0; 3];
        let mut den = 0.0;
        for i in 0..=self.pu {
            let rang = (ku - self.pu + i) * self.nv + kv - self.pv;
            for j in 0..=self.pv {
                let k = rang + j;
                let w = self.poids[k] * nu[i] * nv[j];
                for (c, n) in num.iter_mut().enumerate() {
                    *n += self.poles[3 * k + c] * w;
                }
                den += w;
            }
        }
        let den = if den == 0.0 { 1.0 } else { den };
        num.map(|n| n / den)
    }

    /// À peu près les nanosecondes d'une évaluation.
    fn cout(&self) -> usize {
        40 + 6 * (self.pu + 1) * (self.pv + 1)
    }
}

/// `step3d._eval_bspline_surface`: les points de la surface aux (u, v).
///
/// # Safety
/// Les tableaux de `b` (voir `Bspline`); `uv`: n·2; `sortie`: n·3.
#[no_mangle]
pub unsafe extern "C" fn nd_bspline(
    b: *const Bspline, uv: *const f64, n: i64, sortie: *mut f64,
) -> i32 {
    garde(|| {
        let Some(s) = Surface::lire(&*b) else { return ARGUMENTS };
        if n < 0 {
            return ARGUMENTS;
        }
        let n = n as usize;
        let uv = std::slice::from_raw_parts(uv, n * 2);
        let sortie = std::slice::from_raw_parts_mut(sortie, n * 3);
        let fils = fils::combien(n.saturating_mul(s.cout()));
        fils::par_bandes(sortie, 3, fils, |premiere, bande| {
            for (k, p) in bande.chunks_exact_mut(3).enumerate() {
                let i = 2 * (premiere + k);
                p.copy_from_slice(&s.point(uv[i], uv[i + 1]));
            }
        });
        FAIT
    })
}

/// `nd_bspline` sur une grille: chaque u de `us` avec chaque v de `vs` (v
/// change le plus vite). Les fonctions de base ne se calculent qu'une fois
/// par ligne et par colonne.
///
/// # Safety
/// Les tableaux de `b`; `us`: n; `vs`: m; `sortie`: n·m·3.
#[no_mangle]
pub unsafe extern "C" fn nd_bspline_grille(
    b: *const Bspline, us: *const f64, n: i64, vs: *const f64, m: i64,
    sortie: *mut f64,
) -> i32 {
    garde(|| {
        let Some(s) = Surface::lire(&*b) else { return ARGUMENTS };
        if n <= 0 || m <= 0 {
            return ARGUMENTS;
        }
        let (n, m) = (n as usize, m as usize);
        let us = std::slice::from_raw_parts(us, n);
        let vs = std::slice::from_raw_parts(vs, m);
        let sortie = std::slice::from_raw_parts_mut(sortie, n * m * 3);
        let colonnes: Vec<(usize, Base)> = vs
            .iter()
            .map(|&v| {
                let mut nv = [0.0; DEGRE_MAX + 1];
                (bases(s.pv, s.v, v, &mut nv), nv)
            })
            .collect();
        let fils = fils::combien((n * m).saturating_mul(s.cout() / 2));
        fils::par_bandes(sortie, m * 3, fils, |premiere, bande| {
            for (k, ligne) in bande.chunks_exact_mut(m * 3).enumerate() {
                let mut nu = [0.0; DEGRE_MAX + 1];
                let ku = bases(s.pu, s.u, us[premiere + k], &mut nu);
                for (p, (kv, nv)) in ligne.chunks_exact_mut(3).zip(&colonnes) {
                    p.copy_from_slice(&s.somme(ku, &nu, *kv, nv));
                }
            }
        });
        FAIT
    })
}

fn carre(a: &[f64], b: &[f64]) -> f64 {
    let (x, y, z) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    x * x + y * y + z * z
}

fn scalaire(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Le rang du point de `grille` le plus proche de `p` (le premier à égalité;
/// comme argmin, un NaN l'emporte).
fn proche(grille: &[f64], p: &[f64]) -> usize {
    let (mut mieux, mut rang) = (f64::INFINITY, 0);
    for (k, g) in grille.chunks_exact(3).enumerate() {
        let d = carre(g, p);
        if d < mieux {
            (mieux, rang) = (d, k);
        } else if d.is_nan() {
            return k;
        }
    }
    rang
}

/// Le départ de `step3d._Grille._brut`: pour chaque point, le rang du plus
/// proche point de la grille.
///
/// # Safety
/// `points`: n·3; `grille`: m·3; `rangs`: n.
#[no_mangle]
pub unsafe extern "C" fn nd_proches(
    points: *const f64, n: i64, grille: *const f64, m: i64, rangs: *mut i64,
) -> i32 {
    garde(|| {
        if n < 0 || m <= 0 {
            return ARGUMENTS;
        }
        let (n, m) = (n as usize, m as usize);
        let points = std::slice::from_raw_parts(points, n * 3);
        let grille = std::slice::from_raw_parts(grille, m * 3);
        let rangs = std::slice::from_raw_parts_mut(rangs, n);
        let fils = fils::combien(n.saturating_mul(m) * 2);
        fils::par_bandes(rangs, 1, fils, |premier, bande| {
            for (k, r) in bande.iter_mut().enumerate() {
                let i = 3 * (premier + k);
                *r = proche(grille, &points[i..i + 3]) as i64;
            }
        });
        FAIT
    })
}

/// Les pas de Newton de `step3d._Grille._brut` sur une B-spline: `uv`, les
/// départs, devient les paramètres des points. `bornes`: u0, u1, v0, v1.
///
/// # Safety
/// Les tableaux de `b`; `points`: n·3; `bornes`: 4; `uv`: n·2.
#[no_mangle]
pub unsafe extern "C" fn nd_affiner(
    b: *const Bspline, points: *const f64, n: i64, bornes: *const f64,
    h: f64, tours: i64, uv: *mut f64,
) -> i32 {
    garde(|| {
        let Some(s) = Surface::lire(&*b) else { return ARGUMENTS };
        if n < 0 || tours < 0 || !(h > 0.0) {
            return ARGUMENTS;
        }
        let n = n as usize;
        let points = std::slice::from_raw_parts(points, n * 3);
        let b = std::slice::from_raw_parts(bornes, 4);
        let uv = std::slice::from_raw_parts_mut(uv, n * 2);
        let fils = fils::combien(
            n.saturating_mul(3 * tours as usize).saturating_mul(s.cout()));
        fils::par_bandes(uv, 2, fils, |premier, bande| {
            for (k, uv) in bande.chunks_exact_mut(2).enumerate() {
                let i = 3 * (premier + k);
                let p = &points[i..i + 3];
                for _ in 0..tours {
                    let (u, v) = (uv[0], uv[1]);
                    (uv[0], uv[1]) = pas(&s, p, u, v, b, h);
                    if uv[0] == u && uv[1] == v {
                        break; // les tours suivants rendraient la même chose
                    }
                }
            }
        });
        FAIT
    })
}

/// Un pas de Newton vers le pied de `p` sur la surface.
fn pas(s: &Surface, p: &[f64], u: f64, v: f64, b: &[f64], h: f64) -> (f64, f64) {
    let q = s.point(u, v);
    let (qu, qv) = (s.point(u + h, v), s.point(u, v + h));
    let su = [0, 1, 2].map(|c| (qu[c] - q[c]) / h);
    let sv = [0, 1, 2].map(|c| (qv[c] - q[c]) / h);
    let r = [0, 1, 2].map(|c| p[c] - q[c]);
    let (a11, a12, a22) = (scalaire(su, su), scalaire(su, sv), scalaire(sv, sv));
    let (b1, b2) = (scalaire(su, r), scalaire(sv, r));
    let det = a11 * a22 - a12 * a12;
    let (mut du, mut dv) = (0.0, 0.0);
    if det.abs() > 1e-18 {
        du = (a22 * b1 - a12 * b2) / det;
        dv = (a11 * b2 - a12 * b1) / det;
    }
    // (max puis min, comme np.clip; un NaN reste un NaN)
    let borner = |x: f64, a: f64, b: f64| {
        let x = if x < a { a } else { x };
        if x > b { b } else { x }
    };
    (borner(u + du, b[0], b[1]), borner(v + dv, b[2], b[3]))
}

fn croix(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `usinage3d.rayons_libres`: le rayon qui part de chaque point vers
/// `direction` (unitaire) sort-il de la pièce sans la toucher au-delà de
/// `depart`?
///
/// # Safety
/// `triangles`: n·9; `points`: m·3; `direction`: 3; `sortie`: m.
#[no_mangle]
pub unsafe extern "C" fn nd_rayons_libres(
    triangles: *const f64, n: i64, points: *const f64, m: i64,
    direction: *const f64, depart: f64, sortie: *mut u8,
) -> i32 {
    garde(|| {
        if n < 0 || m < 0 {
            return ARGUMENTS;
        }
        let (n, m) = (n as usize, m as usize);
        let points = std::slice::from_raw_parts(points, m * 3);
        let d = std::slice::from_raw_parts(direction, 3);
        let d = [d[0], d[1], d[2]];
        let sortie = std::slice::from_raw_parts_mut(sortie, m);
        let facettes = facettes(std::slice::from_raw_parts(triangles, n * 9), d, 1e-12);
        const JEU: f64 = 1e-9;
        let fils = fils::combien(m.saturating_mul(facettes.len()) * 2);
        fils::par_bandes(sortie, 1, fils, |premier, bande| {
            for (k, s) in bande.iter_mut().enumerate() {
                let i = 3 * (premier + k);
                let p = [points[i], points[i + 1], points[i + 2]];
                let touche = facettes.iter().any(|t| {
                    let r = [p[0] - t.v0[0], p[1] - t.v0[1], p[2] - t.v0[2]];
                    let u = t.f * scalaire(r, t.h);
                    if !(-JEU..=1.0 + 2.0 * JEU).contains(&u) {
                        return false;
                    }
                    let q = croix(r, t.e1);
                    let v = t.f * scalaire(q, d);
                    v >= -JEU && u + v <= 1.0 + JEU && t.f * scalaire(t.e2, q) > depart
                });
                *s = !touche as u8;
            }
        });
        FAIT
    })
}

/// Les triangles prêts pour des rayons de direction `d`, sans ceux qui lui
/// sont parallèles.
fn facettes(triangles: &[f64], d: [f64; 3], mince: f64) -> Vec<Facette> {
    triangles
        .chunks_exact(9)
        .filter_map(|v| {
            let v0 = [v[0], v[1], v[2]];
            let e1 = [v[3] - v0[0], v[4] - v0[1], v[5] - v0[2]];
            let e2 = [v[6] - v0[0], v[7] - v0[1], v[8] - v0[2]];
            let h = croix(d, e2);
            let a = scalaire(e1, h);
            (a.abs() > mince).then(|| Facette { v0, e1, e2, h, f: 1.0 / a })
        })
        .collect()
}

struct Facette {
    v0: [f64; 3],
    e1: [f64; 3],
    e2: [f64; 3],
    h: [f64; 3],
    f: f64,
}

/// `step3d.dans_la_matiere`: chaque point est-il dans le solide? (la parité
/// des traversées d'un rayon de direction `rayon`)
///
/// # Safety
/// `triangles`: n·9; `points`: m·3; `rayon`: 3; `sortie`: m.
#[no_mangle]
pub unsafe extern "C" fn nd_dedans(
    triangles: *const f64, n: i64, points: *const f64, m: i64,
    rayon: *const f64, sortie: *mut u8,
) -> i32 {
    garde(|| {
        if n < 0 || m < 0 {
            return ARGUMENTS;
        }
        let (n, m) = (n as usize, m as usize);
        let points = std::slice::from_raw_parts(points, m * 3);
        let d = std::slice::from_raw_parts(rayon, 3);
        let d = [d[0], d[1], d[2]];
        let sortie = std::slice::from_raw_parts_mut(sortie, m);
        let facettes = facettes(std::slice::from_raw_parts(triangles, n * 9), d, 1e-14);
        let fils = fils::combien(m.saturating_mul(facettes.len()) * 5);
        fils::par_bandes(sortie, 1, fils, |premier, bande| {
            for (k, s) in bande.iter_mut().enumerate() {
                let i = 3 * (premier + k);
                let p = [points[i], points[i + 1], points[i + 2]];
                let mut dedans = false;
                for t in &facettes {
                    let r = [p[0] - t.v0[0], p[1] - t.v0[1], p[2] - t.v0[2]];
                    let u = t.f * scalaire(r, t.h);
                    if !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let q = croix(r, t.e1);
                    let v = t.f * scalaire(q, d);
                    if v >= 0.0 && u + v <= 1.0
                        && t.f * scalaire(t.e2, q) > 1e-9
                    {
                        dedans = !dedans;
                    }
                }
                *s = dedans as u8;
            }
        });
        FAIT
    })
}
