//! Les anneaux de l'usinage 3D: les courbes de niveau d'un champ, coupées à
//! un masque, puis simplifiées (`usinage3d._anneaux`).
//!
//! Les lignes sortent comme celles de contourpy (générateur « serial », le
//! repli en Python): même ordre, même sens (le haut à gauche), même premier
//! point. Un niveau ne dépend d'aucun autre: un fil par niveau.

use crate::{fils, garde, ARGUMENTS, FAIT};

type Point = (f64, f64);

/// Le champ et ses axes.
struct Champ<'a> {
    z: &'a [f64],
    ny: usize,
    nx: usize,
    x: &'a [f64],
    y: &'a [f64],
}

/// Les côtés d'une case, en tournant à gauche depuis le bas; le côté k va du
/// coin k au coin k + 1 (coins: bas gauche, bas droit, haut droit, haut
/// gauche).
const BAS: usize = 0;
const DROITE: usize = 1;
const HAUT: usize = 2;
const GAUCHE: usize = 3;

impl Champ<'_> {
    #[inline]
    fn coin(&self, j: usize, i: usize, k: usize) -> usize {
        match k & 3 {
            0 => j * self.nx + i,
            1 => j * self.nx + i + 1,
            2 => (j + 1) * self.nx + i + 1,
            _ => (j + 1) * self.nx + i,
        }
    }

    /// Par où sort la ligne entrée dans cette case par le côté `entree`.
    /// Sur un col, la moyenne des quatre coins décide.
    fn sortie(&self, j: usize, i: usize, coins: u8, entree: usize,
              niveau: f64) -> usize {
        // on entre par un côté qui descend (haut, puis bas, en tournant) et
        // l'on sort par un côté qui monte
        let monte = |k: usize| coins >> k & 1 == 0 && coins >> ((k + 1) & 3) & 1 == 1;
        if coins == 0b0101 || coins == 0b1010 {
            let b = j * self.nx + i;
            let h = b + self.nx;
            let milieu = 0.25 * (self.z[b] + self.z[b + 1] + self.z[h] + self.z[h + 1]);
            return if milieu > niveau { (entree + 1) & 3 } else { (entree + 3) & 3 };
        }
        (0..4).find(|&k| monte(k)).unwrap_or(entree)
    }

    /// Où le niveau coupe ce côté.
    fn point(&self, j: usize, i: usize, cote: usize, niveau: f64) -> Point {
        // du bout au-dessus du niveau vers l'autre: l'arrondi en dépend
        let (mut a, mut b) = (self.coin(j, i, cote), self.coin(j, i, cote + 1));
        if self.z[a] <= niveau {
            std::mem::swap(&mut a, &mut b);
        }
        let (za, zb) = (self.z[a], self.z[b]);
        let f = (zb - niveau) / (zb - za);
        let g = 1.0 - f;
        (self.x[a % self.nx] * f + self.x[b % self.nx] * g,
         self.y[a / self.nx] * f + self.y[b / self.nx] * g)
    }
}

/// Les lignes d'un niveau, à la suite: (points, fin de chacune).
fn lignes(c: &Champ, niveau: f64) -> (Vec<Point>, Vec<usize>) {
    let (my, mx) = (c.ny - 1, c.nx - 1);
    // les cases que le niveau traverse, dans l'ordre du balayage
    let mut cases: Vec<(u32, u32, u8)> = Vec::new();
    let mut haut: Vec<u8> = c.z[..c.nx].iter().map(|z| (*z > niveau) as u8).collect();
    let mut bas = vec![0u8; c.nx];
    for j in 0..my {
        std::mem::swap(&mut haut, &mut bas);
        for (h, z) in haut.iter_mut().zip(&c.z[(j + 1) * c.nx..(j + 2) * c.nx]) {
            *h = (*z > niveau) as u8;
        }
        // des lignes entières d'un seul côté du niveau: le cas courant
        let somme: usize = bas.iter().chain(haut.iter()).map(|v| *v as usize).sum();
        if somme == 0 || somme == 2 * c.nx {
            continue;
        }
        for i in 0..mx {
            let coins = bas[i] | bas[i + 1] << 1 | haut[i + 1] << 2 | haut[i] << 3;
            if coins != 0 && coins != 15 {
                cases.push((j as u32, i as u32, coins));
            }
        }
    }
    // par ligne de cases, où commencent les siennes
    let mut debuts = vec![0usize; my + 1];
    for case in &cases {
        debuts[case.0 as usize + 1] += 1;
    }
    for j in 0..my {
        debuts[j + 1] += debuts[j];
    }
    let rang = |j: usize, i: usize| {
        let r = &cases[debuts[j]..debuts[j + 1]];
        debuts[j] + r.partition_point(|t| (t.1 as usize) < i)
    };
    // les entrées déjà suivies, un bit par côté
    let mut vus = vec![0u8; cases.len()];
    let entree = |coins: u8, k: usize| coins >> k & 1 == 1 && coins >> ((k + 1) & 3) & 1 == 0;
    let mut trouvees: Vec<(usize, Vec<Point>)> = Vec::new();
    let suivre = |vus: &mut [u8], depart: usize, cote: usize| {
        let mut pts = Vec::new();
        let (mut r, mut k) = (depart, cote);
        loop {
            let (j, i, coins) = cases[r];
            let (j, i) = (j as usize, i as usize);
            if vus[r] >> k & 1 == 1 {
                // l'anneau est bouclé: son premier point encore
                pts.push(c.point(j, i, k, niveau));
                return pts;
            }
            vus[r] |= 1 << k;
            pts.push(c.point(j, i, k, niveau));
            let s = c.sortie(j, i, coins, k, niveau);
            let voisine = match s {
                BAS if j > 0 => Some((j - 1, i, HAUT)),
                DROITE if i + 1 < mx => Some((j, i + 1, GAUCHE)),
                HAUT if j + 1 < my => Some((j + 1, i, BAS)),
                GAUCHE if i > 0 => Some((j, i - 1, DROITE)),
                _ => None,
            };
            let Some((j2, i2, k2)) = voisine else {
                pts.push(c.point(j, i, s, niveau));
                return pts;
            };
            (r, k) = (rang(j2, i2), k2);
        }
    };
    // les lignes ouvertes d'abord: elles entrent par un bord du champ
    for (r, &(j, i, coins)) in cases.iter().enumerate() {
        let (j, i) = (j as usize, i as usize);
        for (k, au_bord) in [(BAS, j == 0), (GAUCHE, i == 0),
                             (DROITE, i + 1 == mx), (HAUT, j + 1 == my)] {
            if au_bord && entree(coins, k) {
                trouvees.push((r, suivre(&mut vus, r, k)));
            }
        }
    }
    let ouvertes = trouvees.len();
    for (r, &(_, _, coins)) in cases.iter().enumerate() {
        for k in 0..4 {
            if entree(coins, k) && vus[r] >> k & 1 == 0 {
                trouvees.push((r, suivre(&mut vus, r, k)));
            }
        }
    }
    if ouvertes < trouvees.len() {
        trouvees.sort_by_key(|t| t.0); // (stable: les ouvertes d'abord)
    }
    let mut points = Vec::new();
    let mut fins = Vec::with_capacity(trouvees.len());
    for (_, l) in trouvees {
        points.extend(l);
        fins.push(points.len());
    }
    (points, fins)
}

/// La distance de p au segment [a, b] (celle de GEOS).
#[inline]
fn distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let vers = |q: Point| ((p.0 - q.0) * (p.0 - q.0) + (p.1 - q.1) * (p.1 - q.1)).sqrt();
    if l2 == 0.0 {
        return vers(a);
    }
    let r = ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2;
    if r <= 0.0 {
        return vers(a);
    }
    if r >= 1.0 {
        return vers(b);
    }
    (((a.1 - p.1) * dx - (a.0 - p.0) * dy) / l2).abs() * l2.sqrt()
}

/// Douglas-Peucker: les points gardés sont ajoutés à `sortie`.
fn simplifier(pts: &[Point], tolerance: f64, sortie: &mut Vec<Point>) {
    if pts.len() < 3 {
        sortie.extend_from_slice(pts);
        return;
    }
    let mut garde = vec![false; pts.len()];
    garde[0] = true;
    garde[pts.len() - 1] = true;
    let mut pile = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = pile.pop() {
        if a + 1 >= b {
            continue;
        }
        let (mut loin, mut ou) = (-1.0f64, a);
        for k in a + 1..b {
            let d = distance(pts[k], pts[a], pts[b]);
            if d > loin {
                (loin, ou) = (d, k);
            }
        }
        if loin > tolerance {
            garde[ou] = true;
            pile.push((a, ou));
            pile.push((ou, b));
        }
    }
    sortie.extend(pts.iter().zip(&garde).filter(|t| *t.1).map(|t| *t.0));
}

/// Ce que rend `nd_anneaux`, lu puis libéré par `nd_anneaux_lire`.
pub struct Anneaux {
    points: Vec<Point>,
    fins: Vec<i64>,
    niveaux: Vec<i64>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Plan {
    pub ny: i64,
    pub nx: i64,
    pub x0: f64,
    pub y0: f64,
    pub pas: f64,
    /// négative: aucune simplification
    pub tolerance: f64,
}

/// Les courbes de niveau de `champ`, coupées à ce qui est dans `masque` (des
/// morceaux de deux points au moins), simplifiées. `compte` reçoit le nombre
/// de points et celui de lignes; `resultat`, ce que `nd_anneaux_lire` attend.
///
/// # Safety
/// `champ`, `masque`: ny·nx; `xc`: nx; `yc`: ny; `niveaux`: n; `compte`: 2.
#[no_mangle]
pub unsafe extern "C" fn nd_anneaux(
    champ: *const f64, masque: *const u8, plan: *const Plan, xc: *const f64,
    yc: *const f64, niveaux: *const f64, n: i64, compte: *mut i64,
    resultat: *mut *mut Anneaux,
) -> i32 {
    garde(|| {
        let p = *plan;
        if p.ny < 2 || p.nx < 2 || n < 0 || p.pas <= 0.0 || p.pas.is_nan()
            || p.ny > u32::MAX as i64 || p.nx > u32::MAX as i64
        {
            return ARGUMENTS;
        }
        let (ny, nx) = (p.ny as usize, p.nx as usize);
        let c = Champ {
            z: std::slice::from_raw_parts(champ, ny * nx),
            ny,
            nx,
            x: std::slice::from_raw_parts(xc, nx),
            y: std::slice::from_raw_parts(yc, ny),
        };
        let masque = std::slice::from_raw_parts(masque, ny * nx);
        let niveaux = std::slice::from_raw_parts(niveaux, n as usize);
        let dedans = |q: &Point| {
            let i = (((q.0 - p.x0) / p.pas) as i64).clamp(0, p.nx - 1) as usize;
            let j = (((q.1 - p.y0) / p.pas) as i64).clamp(0, p.ny - 1) as usize;
            masque[j * nx + i] != 0
        };
        let mut faits: Vec<(Vec<Point>, Vec<usize>)> = vec![Default::default(); n as usize];
        let fils = fils::combien(ny * nx * niveaux.len() * 2);
        fils::par_bandes(&mut faits, 1, fils, |premier, bande| {
            for (k, fait) in bande.iter_mut().enumerate() {
                let (points, fins) = lignes(&c, niveaux[premier + k]);
                let mut a = 0;
                for b in fins {
                    for morceau in points[a..b].split(|q| !dedans(q)) {
                        if morceau.len() < 2 {
                            continue;
                        }
                        if p.tolerance < 0.0 {
                            fait.0.extend_from_slice(morceau);
                        } else {
                            simplifier(morceau, p.tolerance, &mut fait.0);
                        }
                        fait.1.push(fait.0.len());
                    }
                    a = b;
                }
            }
        });
        let mut r = Anneaux { points: Vec::new(), fins: Vec::new(), niveaux: Vec::new() };
        for (k, (points, fins)) in faits.into_iter().enumerate() {
            let avant = r.points.len();
            r.points.extend(points);
            r.fins.extend(fins.iter().map(|f| (avant + f) as i64));
            r.niveaux.extend(fins.iter().map(|_| k as i64));
        }
        *compte = r.points.len() as i64;
        *compte.add(1) = r.fins.len() as i64;
        *resultat = Box::into_raw(Box::new(r));
        FAIT
    })
}

/// Copie ce que `nd_anneaux` a trouvé, et le libère.
///
/// # Safety
/// `resultat` vient de `nd_anneaux` et ne sert qu'une fois; `points`: deux
/// flottants par point; `fins` et `niveaux`: une case par ligne.
#[no_mangle]
pub unsafe extern "C" fn nd_anneaux_lire(
    resultat: *mut Anneaux, points: *mut f64, fins: *mut i64, niveaux: *mut i64,
) -> i32 {
    garde(|| {
        if resultat.is_null() {
            return ARGUMENTS;
        }
        let r = Box::from_raw(resultat);
        for (k, q) in r.points.iter().enumerate() {
            *points.add(2 * k) = q.0;
            *points.add(2 * k + 1) = q.1;
        }
        std::ptr::copy_nonoverlapping(r.fins.as_ptr(), fins, r.fins.len());
        std::ptr::copy_nonoverlapping(r.niveaux.as_ptr(), niveaux, r.niveaux.len());
        FAIT
    })
}

/// Douglas-Peucker sur place: `n` points de `points`. Rend dans `reste` le
/// nombre de points gardés, tassés au début.
///
/// # Safety
/// `points`: deux flottants par point.
#[no_mangle]
pub unsafe extern "C" fn nd_simplifier(
    points: *mut f64, n: i64, tolerance: f64, reste: *mut i64,
) -> i32 {
    garde(|| {
        if n < 0 || tolerance.is_nan() {
            return ARGUMENTS;
        }
        let brut = std::slice::from_raw_parts_mut(points, 2 * n as usize);
        let pts: Vec<Point> = brut.chunks_exact(2).map(|p| (p[0], p[1])).collect();
        let mut garde = Vec::with_capacity(pts.len());
        simplifier(&pts, tolerance, &mut garde);
        for (place, p) in brut.chunks_exact_mut(2).zip(&garde) {
            (place[0], place[1]) = *p;
        }
        *reste = garde.len() as i64;
        FAIT
    })
}
