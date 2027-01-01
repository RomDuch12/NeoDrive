//! Les cartes de hauteurs de l'usinage 3D (src/core/usinage3d.py): la pièce
//! vue de dessus, l'outil qui la touche (maxima sur un disque), la distance
//! aux parois.

use crate::fils;
use crate::{garde, ARGUMENTS, FAIT};

// ── la pièce vue de dessus ─────────────────────────────────────────────

/// `usinage3d.carte_piece`: pour chaque case, la plus haute cote des
/// triangles; `fond` là où il n'y a rien.
///
/// # Safety
/// `triangles`: n·9; `xc`: nx; `yc`: ny; `h`: ny·nx.
#[no_mangle]
pub unsafe extern "C" fn nd_carte_piece(
    triangles: *const f64, n: i64, ny: i64, nx: i64, x0: f64, y0: f64,
    pas: f64, xc: *const f64, yc: *const f64, fond: f64, h: *mut f64,
) -> i32 {
    garde(|| {
        if n < 0 || ny <= 0 || nx <= 0 || pas <= 0.0 {
            return ARGUMENTS;
        }
        let (n, ny, nx) = (n as usize, ny as usize, nx as usize);
        let t = std::slice::from_raw_parts(triangles, n * 9);
        let xc = std::slice::from_raw_parts(xc, nx);
        let yc = std::slice::from_raw_parts(yc, ny);
        let h = std::slice::from_raw_parts_mut(h, ny * nx);
        // la première et la dernière ligne que chaque triangle peut toucher
        let ligne = |y: f64| ((y - y0) / pas).clamp(-4.0, ny as f64 + 4.0) as i64;
        let mut travail = 0.0;
        let etendues: Vec<(i64, i64)> = t
            .chunks_exact(9)
            .map(|v| {
                if !v.iter().all(|c| c.is_finite()) {
                    return (i64::MAX, i64::MIN); // d'aucune bande
                }
                let bas = v[1].min(v[4]).min(v[7]);
                let haut = v[1].max(v[4]).max(v[7]);
                let gauche = v[0].min(v[3]).min(v[6]);
                let droite = v[0].max(v[3]).max(v[6]);
                travail += 60.0
                    + 3.0 * ((haut - bas) / pas + 1.0).min(ny as f64)
                        * ((droite - gauche) / pas + 1.0).min(nx as f64);
                (ligne(bas) - 2, ligne(haut) + 2)
            })
            .collect();
        let fils = fils::combien(travail.min(1e15) as usize);
        fils::par_bandes(h, nx, fils, |ja, bande| {
            let jb = ja + bande.len() / nx;
            bande.fill(f64::NEG_INFINITY);
            for (v, &(bas, haut)) in t.chunks_exact(9).zip(&etendues) {
                if haut < ja as i64 || bas >= jb as i64 {
                    // (un triangle hors de la grille se range à son bord,
                    // où il ne contient aucun centre)
                    continue;
                }
                remplir(bande, ja, jb, v, ny, nx, x0, y0, pas, xc, yc);
                for (p, q) in [(0, 3), (3, 6), (6, 0)] {
                    arete(bande, ja, jb, &v[p..p + 3], &v[q..q + 3],
                          (ny, nx), (x0, y0, pas));
                }
            }
            for z in bande.iter_mut() {
                *z = if z.is_finite() { z.max(fond) } else { fond };
            }
        });
        FAIT
    })
}

/// Les cases dont le CENTRE tombe dans le triangle: sa cote à cet endroit.
#[allow(clippy::too_many_arguments)]
fn remplir(bande: &mut [f64], ja: usize, jb: usize, v: &[f64], ny: usize,
           nx: usize, x0: f64, y0: f64, pas: f64, xc: &[f64], yc: &[f64]) {
    let (a, b, c) = (&v[0..3], &v[3..6], &v[6..9]);
    let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if det.abs() < 1e-14 {
        return; // vu de dessus: un trait
    }
    let borne = |v: f64, n: usize| v.clamp(0.0, (n - 1) as f64) as usize;
    let xmin = a[0].min(b[0]).min(c[0]);
    let xmax = a[0].max(b[0]).max(c[0]);
    let ymin = a[1].min(b[1]).min(c[1]);
    let ymax = a[1].max(b[1]).max(c[1]);
    let i0 = borne(((xmin - x0) / pas - 0.5).floor(), nx);
    let i1 = borne(((xmax - x0) / pas - 0.5).ceil(), nx);
    let j0 = borne(((ymin - y0) / pas - 0.5).floor(), ny).max(ja);
    let j1 = borne(((ymax - y0) / pas - 0.5).ceil(), ny).min(jb - 1);
    let (pa, qa) = (b[1] - c[1], c[0] - b[0]);
    let (pb, qb) = (c[1] - a[1], a[0] - c[0]);
    for j in j0..=j1 {
        if j < ja || j >= jb {
            continue;
        }
        let y = yc[j] - c[1];
        let ligne = &mut bande[(j - ja) * nx + i0..=(j - ja) * nx + i1];
        for (h, x) in ligne.iter_mut().zip(&xc[i0..=i1]) {
            let x = x - c[0];
            let la = (pa * x + qa * y) / det;
            let lb = (pb * x + qb * y) / det;
            let lc = 1.0 - la - lb;
            if la >= -1e-9 && lb >= -1e-9 && lc >= -1e-9 {
                let z = la * a[2] + lb * b[2] + lc * c[2];
                if z > *h {
                    *h = z;
                }
            }
        }
    }
}

/// Une arête, échantillonnée tous les demi-pas: une paroi verticale marque
/// sa crête, un petit triangle entre deux centres n'est pas perdu.
fn arete(bande: &mut [f64], ja: usize, jb: usize, a: &[f64], b: &[f64],
         (ny, nx): (usize, usize), (x0, y0, pas): (f64, f64, f64)) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let longueur = (dx * dx + dy * dy).sqrt();
    let n = (longueur / (0.5 * pas)).ceil().clamp(1.0, 4000.0) as usize;
    let (x1, y1) = (x0 + nx as f64 * pas, y0 + ny as f64 * pas);
    let pas_t = 1.0 / n as f64;
    for k in 0..=n {
        let t = if k == n { 1.0 } else { k as f64 * pas_t };
        let y = a[1] * (1.0 - t) + b[1] * t;
        if !(y >= y0 && y < y1) {
            continue;
        }
        let j = (((y - y0) / pas) as usize).min(ny - 1);
        if j < ja || j >= jb {
            continue;
        }
        let x = a[0] * (1.0 - t) + b[0] * t;
        if !(x >= x0 && x < x1) {
            continue;
        }
        let i = (((x - x0) / pas) as usize).min(nx - 1);
        let z = a[2] * (1.0 - t) + b[2] * t;
        let h = &mut bande[(j - ja) * nx + i];
        if z > *h {
            *h = z;
        }
    }
}

// ── les maxima sur un disque ───────────────────────────────────────────

/// Une rangée de l'outil: la ligne à `dy` de la sienne, et là les cases
/// i - gauche … i - gauche + largeur - 1 (hors de la grille: rien).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Rangee {
    pub dy: i64,
    pub gauche: i64,
    pub largeur: i64,
}

/// Le maximum de `h` sous chaque position de l'outil, décrit rangée par
/// rangée: `sortie[j, i]` = max des h[j + dy, i - gauche … + largeur[.
///
/// Les maxima glissants d'une ligne viennent d'une table des maxima sur 2^k
/// cases: une fenêtre en est le maximum de deux. Rien d'une taille de carte
/// n'est gardé (en Python, une carte par largeur: des Go au pas fin).
///
/// # Safety
/// `h`: ny·nx; `rangees`: n; `sortie`: ny·nx_sortie.
#[no_mangle]
pub unsafe extern "C" fn nd_dilater(
    h: *const f64, ny: i64, nx: i64, rangees: *const Rangee, n: i64,
    sortie: *mut f64, nx_sortie: i64,
) -> i32 {
    garde(|| {
        if ny <= 0 || nx <= 0 || n < 0 || nx_sortie <= 0 || nx_sortie > nx {
            return ARGUMENTS;
        }
        let (ny, nx, nxs) = (ny as usize, nx as usize, nx_sortie as usize);
        let h = std::slice::from_raw_parts(h, ny * nx);
        let rangees = std::slice::from_raw_parts(rangees, n as usize);
        let sortie = std::slice::from_raw_parts_mut(sortie, ny * nxs);
        if rangees.iter().any(|r| r.largeur <= 0 || r.gauche < 0
                              || r.gauche >= r.largeur)
        {
            return ARGUMENTS;
        }
        // les fenêtres différentes, de la moins large à la plus large
        let mut fenetres: Vec<(usize, usize)> = rangees
            .iter()
            .map(|r| (r.largeur as usize, r.gauche as usize))
            .collect();
        fenetres.sort_unstable();
        fenetres.dedup();
        let marge = fenetres.iter().map(|f| f.0).max().unwrap_or(1);
        // par fenêtre, les dy qui s'en servent
        let usages: Vec<Vec<i64>> = fenetres
            .iter()
            .map(|&(l, g)| {
                rangees
                    .iter()
                    .filter(|r| (r.largeur as usize, r.gauche as usize) == (l, g))
                    .map(|r| r.dy)
                    .collect()
            })
            .collect();
        let dy_min = rangees.iter().map(|r| r.dy).min().unwrap_or(0);
        let dy_max = rangees.iter().map(|r| r.dy).max().unwrap_or(0);
        let travail = ny * nx * (rangees.len() + fenetres.len()) / 2;
        let fils = fils::combien(travail);
        fils::par_bandes(sortie, nxs, fils, |ja, bande| {
            let jb = ja + bande.len() / nxs;
            bande.fill(f64::NEG_INFINITY);
            // la ligne lue, bordée de vide des deux côtés
            let mut table = vec![f64::NEG_INFINITY; nx + 2 * marge];
            let mut maxima = vec![f64::NEG_INFINITY; nxs];
            let premiere = (ja as i64 + dy_min).max(0);
            let derniere = (jb as i64 - 1 + dy_max).min(ny as i64 - 1);
            for lue in premiere..=derniere {
                table[..marge].fill(f64::NEG_INFINITY);
                table[marge + nx..].fill(f64::NEG_INFINITY);
                table[marge..marge + nx]
                    .copy_from_slice(&h[lue as usize * nx..(lue as usize + 1) * nx]);
                let mut portee = 1usize; // table[p] = max des `portee` cases p…
                for (&(largeur, gauche), dys) in fenetres.iter().zip(&usages) {
                    let mut pret = false;
                    for dy in dys {
                        let j = lue - dy;
                        if j < ja as i64 || j >= jb as i64 {
                            continue;
                        }
                        if !pret {
                            while portee * 2 <= largeur {
                                doubler(&mut table, portee);
                                portee *= 2;
                            }
                            let p = marge - gauche;
                            deux_max(&mut maxima, &table[p..],
                                     &table[p + largeur - portee..]);
                            pret = true;
                        }
                        let k = (j as usize - ja) * nxs;
                        monter(&mut bande[k..k + nxs], &maxima);
                    }
                }
            }
        });
        FAIT
    })
}

/// table[p] = max(table[p], table[p + portee]), sur place.
fn doubler(table: &mut [f64], portee: usize) {
    let n = table.len() - portee;
    for p in 0..n {
        let v = table[p + portee];
        if v > table[p] {
            table[p] = v;
        }
    }
}

#[inline]
fn deux_max(sortie: &mut [f64], a: &[f64], b: &[f64]) {
    for ((s, a), b) in sortie.iter_mut().zip(a).zip(b) {
        *s = if *a > *b { *a } else { *b };
    }
}

#[inline]
fn monter(sortie: &mut [f64], m: &[f64]) {
    for (s, m) in sortie.iter_mut().zip(m) {
        *s = if *m > *s { *m } else { *s };
    }
}

// ── la distance aux parois ─────────────────────────────────────────────

const LOIN: i64 = i64::MAX;
/// Aucune source dans la colonne.
const VIDE: u32 = u32::MAX / 2;

/// Le long des colonnes, la distance (en cases) de chaque case à la source la
/// plus proche, ou `VIDE`. (Un seul fil: la mémoire la limite, pas le calcul.)
fn verticales(cases: &[u8], nx: usize, source: impl Fn(u8) -> bool) -> Vec<u32> {
    let ny = cases.len() / nx;
    let un_de_plus = |d: u32| (d + 1).min(VIDE);
    let mut g = vec![0u32; ny * nx];
    for (j, p) in cases.chunks(nx).enumerate() {
        let (avant, ici) = g.split_at_mut(j * nx);
        let ici = ici[..nx].iter_mut().zip(p);
        if j == 0 {
            ici.for_each(|(v, p)| *v = if source(*p) { 0 } else { VIDE });
        } else {
            for ((v, p), d) in ici.zip(&avant[(j - 1) * nx..]) {
                *v = if source(*p) { 0 } else { un_de_plus(*d) };
            }
        }
    }
    for j in (0..ny - 1).rev() {
        let (ici, apres) = g.split_at_mut((j + 1) * nx);
        for (v, d) in ici[j * nx..].iter_mut().zip(&apres[..nx]) {
            *v = (*v).min(un_de_plus(*d));
        }
    }
    g
}

/// Les cases à `rayon` au plus (en cases, d'un centre à l'autre) d'une case de
/// `masque`.
///
/// # Safety
/// `masque` et `sortie`: ny·nx.
#[no_mangle]
pub unsafe extern "C" fn nd_proche(
    masque: *const u8, ny: i64, nx: i64, rayon: f64, sortie: *mut u8,
) -> i32 {
    garde(|| {
        if ny <= 0 || nx <= 0 || rayon.is_nan() {
            return ARGUMENTS;
        }
        let (ny, nx) = (ny as usize, nx as usize);
        let masque = std::slice::from_raw_parts(masque, ny * nx);
        let sortie = std::slice::from_raw_parts_mut(sortie, ny * nx);
        if rayon < 0.0 || !masque.iter().any(|m| *m != 0) {
            sortie.fill(0);
            return FAIT;
        }
        let g = verticales(masque, nx, |m| m != 0);
        // à g lignes de là, la source porte sur `demi[g]` cases de chaque côté
        let cote = ny.max(nx) as i64;
        let porte = |d2: i64| (d2 as f64).sqrt() <= rayon;
        let mut demi: Vec<i64> = Vec::new();
        let mut w = (rayon.floor() as i64).min(cote);
        for d in 0..=cote {
            while w >= 0 && !porte(w * w + d * d) {
                w -= 1;
            }
            if w < 0 {
                break;
            }
            demi.push(w);
        }
        fils::par_bandes(sortie, nx, fils::combien(ny * nx * 3), |ja, bande| {
            for (r, ligne) in bande.chunks_mut(nx).enumerate() {
                let g = &g[(ja + r) * nx..(ja + r + 1) * nx];
                let mut jusque = -1i64;
                for (i, (v, d)) in ligne.iter_mut().zip(g).enumerate() {
                    if let Some(w) = demi.get(*d as usize) {
                        jusque = jusque.max(i as i64 + w);
                    }
                    *v = (i as i64 <= jusque) as u8;
                }
                let mut depuis = nx as i64;
                for (i, (v, d)) in ligne.iter_mut().zip(g).enumerate().rev() {
                    if let Some(w) = demi.get(*d as usize) {
                        depuis = depuis.min(i as i64 - w);
                    }
                    *v |= (i as i64 >= depuis) as u8;
                }
            }
        });
        FAIT
    })
}

/// La distance euclidienne exacte de chaque case à la plus proche case
/// interdite (`permis` = 0), en cases. Rend 1, sans rien écrire, s'il n'y a
/// aucune case interdite.
///
/// # Safety
/// `permis` et `sortie`: ny·nx.
#[no_mangle]
pub unsafe extern "C" fn nd_distance(
    permis: *const u8, ny: i64, nx: i64, sortie: *mut f64,
) -> i32 {
    garde(|| {
        if ny <= 0 || nx <= 0 {
            return ARGUMENTS;
        }
        let (ny, nx) = (ny as usize, nx as usize);
        let permis = std::slice::from_raw_parts(permis, ny * nx);
        let sortie = std::slice::from_raw_parts_mut(sortie, ny * nx);
        if !permis.contains(&0) {
            return 1;
        }
        let g = verticales(permis, nx, |p| p == 0);
        // puis le long des lignes, l'enveloppe basse des paraboles
        // (Meijster, Roerdink et Hesselink), en entiers: exacte
        let fils = fils::combien(ny * nx * 8);
        fils::par_bandes(sortie, nx, fils, |ja, bande| {
            let mut sommets = vec![(0i64, 0i64, 0i64); nx]; // (u, g², début)
            for (k, ligne) in bande.chunks_mut(nx).enumerate() {
                let g = &g[(ja + k) * nx..(ja + k + 1) * nx];
                let mut n = 0usize;
                for (u, &gu) in g.iter().enumerate() {
                    if gu >= VIDE {
                        continue;
                    }
                    let (u, g2) = (u as i64, gu as i64 * gu as i64);
                    let mut debut = 0;
                    while n > 0 {
                        let (s, gs, ds) = sommets[n - 1];
                        // la première case où u est strictement plus près
                        debut = (u * u - s * s + g2 - gs)
                            .div_euclid(2 * (u - s)) + 1;
                        if debut <= ds {
                            n -= 1;
                            debut = 0;
                        } else {
                            break;
                        }
                    }
                    if debut < nx as i64 {
                        sommets[n] = (u, g2, debut.max(0));
                        n += 1;
                    }
                }
                let mut fin = nx as i64;
                debug_assert!(n > 0 && fin < LOIN);
                for &(s, gs, debut) in sommets[..n].iter().rev() {
                    for i in debut..fin {
                        let d2 = (i - s) * (i - s) + gs;
                        ligne[i as usize] = (d2 as f64).sqrt();
                    }
                    fin = debut;
                }
            }
        });
        FAIT
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un petit générateur, sans dépendance.
    struct Hasard(u64);
    impl Hasard {
        fn suivant(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    #[test]
    fn la_distance_est_exacte() {
        let mut h = Hasard(42);
        for essai in 0..60 {
            let ny = 1 + (h.suivant() % 23) as usize;
            let nx = 1 + (h.suivant() % 23) as usize;
            let rare = 2 + essai % 12;
            let mut p: Vec<u8> = (0..ny * nx)
                .map(|_| (h.suivant() % rare as u64 != 0) as u8)
                .collect();
            p[(h.suivant() as usize) % (ny * nx)] = 0;
            let mut d = vec![0.0; ny * nx];
            let code = unsafe {
                nd_distance(p.as_ptr(), ny as i64, nx as i64, d.as_mut_ptr())
            };
            assert_eq!(code, FAIT);
            for j in 0..ny as i64 {
                for i in 0..nx as i64 {
                    let mut mieux = i64::MAX;
                    for v in 0..ny as i64 {
                        for u in 0..nx as i64 {
                            if p[(v * nx as i64 + u) as usize] == 0 {
                                mieux = mieux.min((u - i).pow(2) + (v - j).pow(2));
                            }
                        }
                    }
                    let vu = d[(j * nx as i64 + i) as usize];
                    assert_eq!(vu, (mieux as f64).sqrt(), "{ny}x{nx} ({j},{i})");
                }
            }
        }
    }

    #[test]
    fn sans_paroi_la_distance_le_dit() {
        let p = [1u8; 6];
        let mut d = [7.0f64; 6];
        assert_eq!(unsafe { nd_distance(p.as_ptr(), 2, 3, d.as_mut_ptr()) }, 1);
        assert_eq!(d, [7.0; 6]);
    }

    #[test]
    fn le_maximum_glissant_est_exact() {
        let mut h = Hasard(7);
        for _ in 0..80 {
            let ny = 1 + (h.suivant() % 14) as usize;
            let nx = 2 + (h.suivant() % 30) as usize;
            let carte: Vec<f64> =
                (0..ny * nx).map(|_| (h.suivant() % 1000) as f64).collect();
            let rangees: Vec<Rangee> = (0..1 + h.suivant() % 9)
                .map(|_| {
                    let largeur = 1 + (h.suivant() % 40) as i64;
                    Rangee {
                        dy: (h.suivant() % 21) as i64 - 10,
                        gauche: (h.suivant() % largeur as u64) as i64,
                        largeur,
                    }
                })
                .collect();
            let nxs = nx - (h.suivant() % 2) as usize;
            let mut s = vec![0.0; ny * nxs];
            let code = unsafe {
                nd_dilater(carte.as_ptr(), ny as i64, nx as i64, rangees.as_ptr(),
                           rangees.len() as i64, s.as_mut_ptr(), nxs as i64)
            };
            assert_eq!(code, FAIT);
            for j in 0..ny as i64 {
                for i in 0..nxs as i64 {
                    let mut m = f64::NEG_INFINITY;
                    for r in &rangees {
                        for k in 0..r.largeur {
                            let (v, u) = (j + r.dy, i - r.gauche + k);
                            if v >= 0 && v < ny as i64 && u >= 0 && u < nx as i64 {
                                m = m.max(carte[(v * nx as i64 + u) as usize]);
                            }
                        }
                    }
                    assert_eq!(s[(j * nxs as i64 + i) as usize], m);
                }
            }
        }
    }
}
