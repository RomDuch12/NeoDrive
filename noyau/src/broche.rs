//! La broche dans la matière (src/core/collisions.py, `_matiere_python`).
//!
//! Le parcours point par point: l'outil enlève jusqu'au point, puis chaque
//! cylindre de la broche est comparé à ce qu'il RESTE sous lui.

use crate::matiere::{Brut, Lot, Outil};
use crate::{garde, ARGUMENTS, FAIT};

/// Le plus haut de la matière par carreaux de CARREAU × CARREAU cases: la
/// broche couvre cent mille cases, et presque aucune ne peut la toucher.
/// La matière ne fait que descendre: une borne ancienne reste une borne.
const CARREAU: usize = 16;

struct Carreaux {
    ny: usize,
    nx: usize,
    large: usize,
    haut: Vec<f64>,
}

/// Un cylindre: sa hauteur au-dessus de l'écrou, et pour chaque ligne de son
/// disque la demi-largeur en cases (`demi[|dj|]`).
struct Cylindre {
    z0: f64,
    n: i64,
    demi: Vec<i64>,
}

impl Cylindre {
    fn neuf(rayon_cases: f64, z0: f64) -> Cylindre {
        let n = rayon_cases.ceil() as i64;
        let r2 = rayon_cases * rayon_cases + 1e-9;
        let demi = (0..=n)
            .map(|dj| {
                let mut d = n;
                while d >= 0 && (dj * dj + d * d) as f64 > r2 {
                    d -= 1;
                }
                d
            })
            .collect();
        Cylindre { z0, n, demi }
    }
}

impl Carreaux {
    fn neuf(ny: usize, nx: usize) -> Carreaux {
        let large = nx.div_ceil(CARREAU);
        Carreaux { ny, nx, large,
                   haut: vec![f64::INFINITY; large * ny.div_ceil(CARREAU)] }
    }

    /// La plus haute matière sous le disque centré sur la case (ci, cj), si
    /// elle dépasse `seuil`; sinon `seuil`.
    fn sous(&mut self, h: &[f64], c: &Cylindre, ci: i64, cj: i64, seuil: f64) -> f64 {
        let (nx, ny) = (self.nx as i64, self.ny as i64);
        let (ia, ib) = ((ci - c.n).max(0), (ci + c.n + 1).min(nx));
        let (ja, jb) = ((cj - c.n).max(0), (cj + c.n + 1).min(ny));
        let mut mieux = seuil;
        if ia >= ib || ja >= jb {
            return mieux;
        }
        let k = CARREAU as i64;
        for tj in ja / k..=(jb - 1) / k {
            for ti in ia / k..=(ib - 1) / k {
                let ou = tj as usize * self.large + ti as usize;
                if self.haut[ou] <= mieux {
                    continue;
                }
                let (i0, i1) = (ti * k, ((ti + 1) * k).min(nx));
                let (j0, j1) = (tj * k, ((tj + 1) * k).min(ny));
                let mut haut = f64::NEG_INFINITY;
                for j in j0..j1 {
                    let l = (j * nx) as usize;
                    for v in &h[l + i0 as usize..l + i1 as usize] {
                        if *v > haut {
                            haut = *v;
                        }
                    }
                }
                self.haut[ou] = haut;
                if haut <= mieux {
                    continue;
                }
                for j in j0.max(ja)..j1.min(jb) {
                    let d = c.demi[(j - cj).unsigned_abs() as usize];
                    let (a, b) = (i0.max(ci - d), i1.min(ci + d + 1));
                    if d < 0 || a >= b {
                        continue;
                    }
                    let l = (j * nx) as usize;
                    for v in &h[l + a as usize..l + b as usize] {
                        if *v > mieux {
                            mieux = *v;
                        }
                    }
                }
            }
        }
        mieux
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Suivi {
    /// entre deux points vérifiés d'un segment (mm)
    pub pas: f64,
    pub tolerance: f64,
    /// le sommet 0 se vérifie aussi (le début du parcours)
    pub premier: i64,
    pub n_cylindres: i64,
}

/// Passe l'outil le long des sommets 0..n comme `nd_enlever`, et vérifie la
/// broche en chemin. `depasse[i]`: la longueur de l'outil du sommet i hors de
/// la pince; `cylindres`: (rayon, hauteur) de chacun. `contacts`: par sommet
/// et par cylindre (pénétration la plus forte, x, y, z du premier contact),
/// mis à zéro par l'appelant.
///
/// # Safety
/// `h`: ny·nx; `xc`: nx; `yc`: ny; `xs`…`outil`, `depasse`: n; `outils`:
/// n_outils; `cylindres`: 2·n_cylindres; `contacts`: 4·n·n_cylindres.
#[no_mangle]
pub unsafe extern "C" fn nd_broche(
    h: *mut f64, brut: *const Brut, xc: *const f64, yc: *const f64, n: i64,
    xs: *const f64, ys: *const f64, zs: *const f64, coupe: *const u8,
    outil: *const i32, n_outils: i64, outils: *const Outil,
    depasse: *const f64, suivi: *const Suivi, cylindres: *const f64,
    contacts: *mut f64,
) -> i32 {
    garde(|| {
        let (b, suivi) = (&*brut, &*suivi);
        if b.nx <= 0 || b.ny <= 0 || !(b.pas > 0.0 && b.pas.is_finite())
            || n <= 0 || n_outils <= 0 || !(1..=64).contains(&b.phases)
            || !(suivi.pas > 0.0) || !(1..=16).contains(&suivi.n_cylindres)
        {
            return ARGUMENTS;
        }
        let (ny, nx, n) = (b.ny as usize, b.nx as usize, n as usize);
        let nc = suivi.n_cylindres as usize;
        let h = std::slice::from_raw_parts_mut(h, ny * nx);
        let xc = std::slice::from_raw_parts(xc, nx);
        let yc = std::slice::from_raw_parts(yc, ny);
        let xs = std::slice::from_raw_parts(xs, n);
        let ys = std::slice::from_raw_parts(ys, n);
        let zs = std::slice::from_raw_parts(zs, n);
        let coupe = std::slice::from_raw_parts(coupe, n);
        let outil = std::slice::from_raw_parts(outil, n);
        let outils = std::slice::from_raw_parts(outils, n_outils as usize);
        let depasse = std::slice::from_raw_parts(depasse, n);
        let cyl = std::slice::from_raw_parts(cylindres, 2 * nc);
        let contacts = std::slice::from_raw_parts_mut(contacts, 4 * n * nc);
        if outil.iter().any(|&o| o < 0 || o as i64 >= n_outils)
            || !outils.iter().all(|o| o.rayon > 0.0 && o.rayon.is_finite())
            || !cyl.chunks(2).all(|c| c[0] > 0.0 && c[0] / b.pas < 1e5
                                  && c[1].is_finite())
        {
            return ARGUMENTS;
        }
        let cylindres: Vec<Cylindre> = cyl
            .chunks(2)
            .map(|c| Cylindre::neuf(c[0] / b.pas, c[1]))
            .collect();
        let plus_bas = cylindres.iter().map(|c| c.z0).fold(f64::INFINITY, f64::min);
        let plafond = b.z_haut - suivi.tolerance;
        let mut carreaux = Carreaux::neuf(ny, nx);
        let mut lot = Lot::neuf(b, xc, yc, outils);
        let mut verifier = |h: &[f64], i: usize, p: (f64, f64, f64)| {
            if !(p.0.is_finite() && p.1.is_finite() && p.2.is_finite()) {
                return;
            }
            let ci = ((p.0 - b.x0) / b.pas).floor() as i64;
            let cj = ((p.1 - b.y0) / b.pas).floor() as i64;
            for (k, c) in cylindres.iter().enumerate() {
                let bas = p.2 + depasse[i] + c.z0;
                if !(bas < plafond) {
                    continue;
                }
                let seuil = bas + suivi.tolerance;
                let haut = carreaux.sous(h, c, ci, cj, seuil);
                if haut > seuil {
                    let s = &mut contacts[4 * (i * nc + k)..4 * (i * nc + k) + 4];
                    if s[0] == 0.0 {
                        (s[1], s[2], s[3]) = p;
                    }
                    s[0] = s[0].max(haut - bas);
                }
            }
        };
        if suivi.premier != 0 {
            verifier(h, 0, (xs[0], ys[0], zs[0]));
        }
        for i in 1..n {
            let de = (xs[i - 1], ys[i - 1], zs[i - 1]);
            let a = (xs[i], ys[i], zs[i]);
            if !(de.2.min(a.2) + depasse[i] + plus_bas < plafond) {
                // la broche reste au-dessus du brut: rien à regarder
                if coupe[i] != 0 {
                    lot.ajouter(de, a, outil[i] as u32);
                }
                continue;
            }
            let (dx, dy, dz) = (a.0 - de.0, a.1 - de.1, a.2 - de.2);
            let morceaux = (dx.hypot(dy) / suivi.pas - 1e-9).ceil().max(1.0);
            let morceaux = if morceaux.is_finite() { morceaux as i64 } else { 1 };
            let mut avant = de;
            for q in 1..=morceaux {
                let f = q as f64 / morceaux as f64;
                let p = if q == morceaux {
                    a
                } else {
                    (de.0 + f * dx, de.1 + f * dy, de.2 + f * dz)
                };
                if coupe[i] != 0 {
                    lot.ajouter(avant, p, outil[i] as u32);
                }
                lot.passer(h);
                verifier(h, i, p);
                avant = p;
            }
        }
        lot.passer(h);
        FAIT
    })
}
