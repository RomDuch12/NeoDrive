//! L'enlèvement de matière (src/core/enlevement.py, `Brut.appliquer`).

use crate::fils;
use crate::{garde, ARGUMENTS, FAIT};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

pub const PLAT: i32 = 0;
pub const BOULE: i32 = 1;
pub const CONE: i32 = 2;
pub const TSLOT: i32 = 3;

/// Un outil: sa forme, et ce que Python en a calculé.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Outil {
    pub genre: i32,
    pub reserve: i32,
    pub rayon: f64,
    /// tan(angle / 2) et rayon de la pointe d'un cône
    pub tangente: f64,
    pub pointe: f64,
    /// l'épaisseur du disque d'une fraise en T
    pub hauteur: f64,
}

/// La grille du brut, et les réglages des petits segments.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Brut {
    pub ny: i64,
    pub nx: i64,
    pub x0: f64,
    pub y0: f64,
    pub pas: f64,
    pub z_bas: f64,
    pub z_haut: f64,
    /// carré de la longueur sous laquelle un segment passe en tampons
    pub court2: f64,
    pub phases: i64,
    pub rayon_fin: i64,
}

/// Hauteur de l'outil au-dessus de sa pointe, à `d` de l'axe.
#[inline(always)]
fn profil(o: &Outil, d: f64) -> f64 {
    if d > o.rayon + 1e-9 {
        return f64::INFINITY;
    }
    match o.genre {
        BOULE => o.rayon - (o.rayon * o.rayon - d * d).max(0.0).sqrt(),
        CONE => (d - o.pointe).max(0.0) / o.tangente,
        _ => 0.0,
    }
}

// ── les tampons d'un outil ─────────────────────────────────────────────

/// La hauteur de l'outil sur les cases autour de lui, pour une position dans
/// sa case; par ligne, l'étendue [a, b[ qu'il touche.
struct Tampon {
    h: Vec<f64>,
    etendues: Vec<(u32, u32)>,
}

struct Tampons {
    n: usize,
    phases: usize,
    outil: Outil,
    pas: f64,
    faits: Vec<OnceLock<Tampon>>,
}

impl Tampons {
    fn neuf(o: &Outil, b: &Brut) -> Tampons {
        let n = (o.rayon / b.pas).ceil() as usize + 1;
        let phases = if n as i64 <= b.rayon_fin { b.phases as usize } else { 2 };
        Tampons {
            n,
            phases,
            outil: *o,
            pas: b.pas,
            faits: (0..phases * phases).map(|_| OnceLock::new()).collect(),
        }
    }

    fn poids(&self) -> usize {
        let cote = 2 * self.n + 1;
        self.phases * self.phases * cote * cote * 8
    }

    fn tampon(&self, fx: usize, fy: usize) -> &Tampon {
        self.faits[fx + fy * self.phases].get_or_init(|| {
            let cote = 2 * self.n + 1;
            let mut h = vec![f64::INFINITY; cote * cote];
            let mut etendues = Vec::with_capacity(cote);
            let ph = self.phases as f64;
            let ecart = |k: usize, f: usize| {
                ((k as f64 - self.n as f64 + 0.5) - (f as f64 + 0.5) / ph)
                    * self.pas
            };
            for j in 0..cote {
                let ay = ecart(j, fy);
                let (mut a, mut b) = (cote, 0);
                for i in 0..cote {
                    let d = ecart(i, fx).hypot(ay);
                    let v = if self.outil.genre == PLAT {
                        if d <= self.outil.rayon { 0.0 } else { f64::INFINITY }
                    } else {
                        profil(&self.outil, d)
                    };
                    if v.is_finite() {
                        h[j * cote + i] = v;
                        a = a.min(i);
                        b = i + 1;
                    }
                }
                etendues.push((a.min(b) as u32, b as u32));
            }
            Tampon { h, etendues }
        })
    }
}

type Cle = (i32, [u64; 5], i64, i64);

/// Les tampons servent d'une image à l'autre de la lecture: gardés, dans la
/// limite de ce poids (octets, tous leurs tampons faits).
static GARDES: Mutex<Option<HashMap<Cle, Arc<Tampons>>>> = Mutex::new(None);
const POIDS_GARDE: usize = 128 << 20;
/// Au-delà de ce rayon (cases), pas de tampon: il pèserait des dizaines de Mo,
/// et même un segment court se calcule.
const RAYON_TAMPON_MAX: f64 = 600.0;

fn tampons_de(o: &Outil, b: &Brut) -> Arc<Tampons> {
    let cle: Cle = (
        o.genre,
        [
            o.rayon.to_bits(),
            o.tangente.to_bits(),
            o.pointe.to_bits(),
            o.hauteur.to_bits(),
            b.pas.to_bits(),
        ],
        b.phases,
        b.rayon_fin,
    );
    let mut g = GARDES.lock().unwrap_or_else(|e| e.into_inner());
    let table = g.get_or_insert_with(HashMap::new);
    if let Some(t) = table.get(&cle) {
        return t.clone();
    }
    let t = Arc::new(Tampons::neuf(o, b));
    if table.values().map(|t| t.poids()).sum::<usize>() + t.poids() > POIDS_GARDE {
        table.clear();
    }
    table.insert(cle, t.clone());
    t
}

// ── un segment ─────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct Segment {
    x0: f64,
    y0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
    dx: f64,
    dy: f64,
    l2: f64,
    outil: u32,
    /// les lignes de la grille qu'il peut toucher: [ja, jb[
    ja: i32,
    jb: i32,
}

/// Les lignes [ja, jb[ (de la bande) et la matière de cette bande.
struct Bande<'a> {
    h: &'a mut [f64],
    ja: usize,
    jb: usize,
}

/// Un segment long, sur les cases que l'outil peut toucher.
fn passer_long(bande: &mut Bande, b: &Brut, xc: &[f64], yc: &[f64], s: &Segment,
               o: &Outil) {
    if s.z0.min(s.z1) >= b.z_haut {
        return;
    }
    let r = o.rayon;
    let nx = b.nx as usize;
    let i0 = ((s.x0.min(s.x1) - r - b.x0) / b.pas).floor().max(0.0);
    let i1 = (((s.x0.max(s.x1) + r - b.x0) / b.pas).ceil() + 1.0).min(nx as f64);
    if i0 >= i1 {
        return;
    }
    let (i0, i1) = (i0 as usize, i1 as usize);
    let plat = o.genre == PLAT || o.genre == TSLOT;
    let point = s.l2 < 1e-14;
    // l'étendue de chaque ligne: large d'un rien, le calcul exact tranche
    let large = r + 1e-6;
    let limite = (r + 1e-9) * (r + 1e-9);
    let ja = bande.ja.max(s.ja as usize);
    let jb = bande.jb.min(s.jb as usize);
    let dz = s.z1 - s.z0;
    for j in ja..jb {
        let py = yc[j] - s.y0;
        let (ta, tb) = if point {
            if py.abs() > large {
                continue;
            }
            (0.0, 0.0)
        } else if s.dy.abs() > 1e-12 {
            let (u, v) = ((py - large) / s.dy, (py + large) / s.dy);
            let (u, v) = (u.min(v).max(0.0), u.max(v).min(1.0));
            if u > v {
                continue;
            }
            (u, v)
        } else {
            if py.abs() > large + 1e-9 {
                continue;
            }
            (0.0, 1.0)
        };
        let (xa, xb) = (s.x0 + ta * s.dx, s.x0 + tb * s.dx);
        let a = ((xa.min(xb) - large - b.x0) / b.pas).floor() - 1.0;
        let c = ((xa.max(xb) + large - b.x0) / b.pas).ceil() + 1.0;
        let a = (a.max(0.0) as usize).max(i0);
        let c = (c.max(0.0) as usize).min(i1);
        if a >= c {
            continue;
        }
        let ligne = &mut bande.h[(j - bande.ja) * nx + a..(j - bande.ja) * nx + c];
        let xs = &xc[a..c];
        if point {
            let zc = s.z0.min(s.z1);
            for (h, x) in ligne.iter_mut().zip(xs) {
                let d = (x - s.x0).hypot(py);
                let z = if plat {
                    if d <= r { zc } else { f64::INFINITY }
                } else {
                    zc + profil(o, d)
                };
                poser(h, z, b, o);
            }
        } else if plat && dz != 0.0 {
            for (h, x) in ligne.iter_mut().zip(xs) {
                let px = x - s.x0;
                let proj = (px * s.dx + py * s.dy) / s.l2;
                let t = proj.clamp(0.0, 1.0);
                let (ex, ey) = (px - t * s.dx, py - t * s.dy);
                if ex * ex + ey * ey > limite {
                    continue;
                }
                // la plus basse cote que l'outil atteint au-dessus de la
                // colonne: un bout de l'intervalle à moins de r
                let q = px * px + py * py - r * r;
                let disc = proj * proj - q / s.l2;
                if disc < 0.0 {
                    continue;
                }
                let rac = disc.sqrt();
                let t_bas = if s.z1 < s.z0 { proj + rac } else { proj - rac };
                poser(h, s.z0 + t_bas.clamp(0.0, 1.0) * dz, b, o);
            }
        } else if o.genre == PLAT {
            // le cas de loin le plus fréquent: une fraise plate, à plat
            let z = s.z0.max(b.z_bas);
            for (h, x) in ligne.iter_mut().zip(xs) {
                let px = x - s.x0;
                let t = ((px * s.dx + py * s.dy) / s.l2).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * s.dx, py - t * s.dy);
                let v = if ex * ex + ey * ey <= limite { z } else { f64::INFINITY };
                *h = if v < *h { v } else { *h };
            }
        } else {
            for (h, x) in ligne.iter_mut().zip(xs) {
                let px = x - s.x0;
                let t = ((px * s.dx + py * s.dy) / s.l2).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * s.dx, py - t * s.dy);
                let d2 = ex * ex + ey * ey;
                if d2 > limite {
                    continue;
                }
                poser(h, s.z0 + t * dz + profil(o, d2.sqrt()), b, o);
            }
        }
    }
}

/// Une colonne descend à la surface de l'outil. Une fraise en T ne coupe que
/// son épaisseur: là où la matière monte plus haut, le dessus reste.
#[inline(always)]
fn poser(h: &mut f64, z: f64, b: &Brut, o: &Outil) {
    if o.genre == TSLOT && *h > z + o.hauteur + 1e-9 {
        return;
    }
    let v = z.max(b.z_bas);
    if v < *h {
        *h = v;
    }
}

/// Un segment court: l'outil posé à chaque pas de grille.
fn passer_court(bande: &mut Bande, b: &Brut, s: &Segment, t: &Tampons) {
    let p = b.pas;
    let n = t.n as i64;
    let cote = 2 * t.n + 1;
    let nx = b.nx as usize;
    let nb = ((s.l2.sqrt() / p).ceil() as i64).max(1);
    for q in 1..=nb {
        let f = q as f64 / nb as f64;
        let u = (s.x0 + f * s.dx - b.x0) / p;
        let v = (s.y0 + f * s.dy - b.y0) / p;
        let (ci, cj) = (u.floor(), v.floor());
        let (gi, gj) = (ci as i64 - n, cj as i64 - n);
        // ce que le tampon touche de la bande
        let ja = gj.max(bande.ja as i64);
        let jb = (gj + cote as i64).min(bande.jb as i64);
        if ja >= jb || gi >= nx as i64 || gi + cote as i64 <= 0 {
            continue;
        }
        let fx = (((u - ci) * t.phases as f64) as usize).min(t.phases - 1);
        let fy = (((v - cj) * t.phases as f64) as usize).min(t.phases - 1);
        let tampon = t.tampon(fx, fy);
        let z = if s.l2 != 0.0 { s.z0 + f * (s.z1 - s.z0) } else { s.z0.min(s.z1) };
        let dessous = z < b.z_bas;
        for j in ja..jb {
            let k = (j - gj) as usize;
            let (a, c) = tampon.etendues[k];
            let a = (a as i64).max(-gi);
            let c = (c as i64).min(nx as i64 - gi);
            if a >= c {
                continue;
            }
            let (a, c) = (a as usize, c as usize);
            let src = &tampon.h[k * cote + a..k * cote + c];
            let debut = (j as usize - bande.ja) * nx + (gi + a as i64) as usize;
            let dst = &mut bande.h[debut..debut + src.len()];
            if dessous {
                for (h, t) in dst.iter_mut().zip(src) {
                    let v = (t + z).max(b.z_bas);
                    *h = if v < *h { v } else { *h };
                }
            } else {
                for (h, t) in dst.iter_mut().zip(src) {
                    let v = t + z;
                    *h = if v < *h { v } else { *h };
                }
            }
        }
    }
}

/// Des segments à passer dans l'ordre, d'un coup (réparti entre les fils).
pub struct Lot<'a> {
    b: &'a Brut,
    xc: &'a [f64],
    yc: &'a [f64],
    outils: &'a [Outil],
    tampons: Vec<Option<Arc<Tampons>>>,
    segments: Vec<Segment>,
    travail: f64,
}

impl<'a> Lot<'a> {
    pub fn neuf(b: &'a Brut, xc: &'a [f64], yc: &'a [f64], outils: &'a [Outil])
                -> Lot<'a> {
        let tampons = outils
            .iter()
            .map(|o| (o.rayon / b.pas <= RAYON_TAMPON_MAX).then(|| tampons_de(o, b)))
            .collect();
        Lot { b, xc, yc, outils, tampons, segments: Vec::new(), travail: 0.0 }
    }

    pub fn ajouter(&mut self, de: (f64, f64, f64), a: (f64, f64, f64), outil: u32) {
        let b = self.b;
        let ((x0, y0, z0), (x1, y1, z1)) = (de, a);
        if z1 >= b.z_haut && z0 >= b.z_haut {
            return;
        }
        let (dx, dy) = (x1 - x0, y1 - y0);
        let l2 = dx * dx + dy * dy;
        if !(l2.is_finite() && x0.is_finite() && y0.is_finite()
            && z0.is_finite() && z1.is_finite())
        {
            return;
        }
        let r = self.outils[outil as usize].rayon;
        // (deux cases de plus: le tampon déborde de l'outil)
        let ja = ((y0.min(y1) - r - b.y0) / b.pas).floor() - 2.0;
        let jb = ((y0.max(y1) + r - b.y0) / b.pas).ceil() + 3.0;
        let ja = ja.clamp(0.0, b.ny as f64);
        let jb = jb.clamp(0.0, b.ny as f64);
        if ja >= jb {
            return;
        }
        let large = 2.0 * r / b.pas + 1.0;
        self.travail += 20.0 + large * (large + l2.sqrt() / b.pas);
        self.segments.push(Segment {
            x0, y0, z0, x1, z1, dx, dy, l2,
            outil,
            ja: ja as i32,
            jb: jb as i32,
        });
    }

    /// Enlève la matière des segments ajoutés, et repart de rien.
    pub fn passer(&mut self, h: &mut [f64]) {
        if self.segments.is_empty() {
            return;
        }
        let nx = self.b.nx as usize;
        let fils = fils::combien(self.travail.min(1e15) as usize);
        fils::par_bandes(h, nx, fils, |ja, lignes| {
            let jb = ja + lignes.len() / nx;
            let mut bande = Bande { h: lignes, ja, jb };
            for s in &self.segments {
                if s.jb as usize <= ja || s.ja as usize >= jb {
                    continue;
                }
                let o = &self.outils[s.outil as usize];
                match &self.tampons[s.outil as usize] {
                    Some(t) if s.l2 <= self.b.court2 && o.genre != TSLOT => {
                        passer_court(&mut bande, self.b, s, t)
                    }
                    _ => passer_long(&mut bande, self.b, self.xc, self.yc, s, o),
                }
            }
        });
        self.segments.clear();
        self.travail = 0.0;
    }
}

// ── l'appel ────────────────────────────────────────────────────────────

/// Passe l'outil le long des sommets 0..n: le segment (i-1, i) coupe si
/// `coupe[i]`, avec l'outil `outil[i]`.
///
/// # Safety
/// `h`: ny·nx; `xc`: nx; `yc`: ny; `xs`…`outil`: n; `outils`: n_outils.
#[no_mangle]
pub unsafe extern "C" fn nd_enlever(
    h: *mut f64, brut: *const Brut, xc: *const f64, yc: *const f64, n: i64,
    xs: *const f64, ys: *const f64, zs: *const f64, coupe: *const u8,
    outil: *const i32, n_outils: i64, outils: *const Outil,
) -> i32 {
    garde(|| {
        let b = &*brut;
        if b.nx <= 0 || b.ny <= 0 || !(b.pas > 0.0 && b.pas.is_finite())
            || n < 0 || n_outils <= 0 || !(1..=64).contains(&b.phases)
        {
            return ARGUMENTS;
        }
        let (ny, nx, n) = (b.ny as usize, b.nx as usize, n as usize);
        let h = std::slice::from_raw_parts_mut(h, ny * nx);
        let xc = std::slice::from_raw_parts(xc, nx);
        let yc = std::slice::from_raw_parts(yc, ny);
        let xs = std::slice::from_raw_parts(xs, n);
        let ys = std::slice::from_raw_parts(ys, n);
        let zs = std::slice::from_raw_parts(zs, n);
        let coupe = std::slice::from_raw_parts(coupe, n);
        let outil = std::slice::from_raw_parts(outil, n);
        let outils = std::slice::from_raw_parts(outils, n_outils as usize);
        if outil.iter().any(|&o| o < 0 || o as i64 >= n_outils)
            || !outils.iter().all(|o| o.rayon > 0.0 && o.rayon.is_finite())
        {
            return ARGUMENTS;
        }
        let mut lot = Lot::neuf(b, xc, yc, outils);
        for i in 1..n {
            if coupe[i] != 0 {
                lot.ajouter((xs[i - 1], ys[i - 1], zs[i - 1]),
                            (xs[i], ys[i], zs[i]), outil[i] as u32);
            }
        }
        lot.passer(h);
        FAIT
    })
}
