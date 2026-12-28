//! L'image de la vue 3D (src/gui/raster_triangles.py): des triangles dans un
//! tampon de profondeur.
//!
//! La règle de couverture: le centre d'un pixel appartient à un triangle s'il
//! est dans [min, max[ sur sa ligne et sur sa colonne. Deux triangles qui
//! partagent un côté le coupent au même endroit: ni trou, ni pixel compté
//! deux fois.

use crate::fils;
use crate::{garde, ARGUMENTS, FAIT};

/// une aire écran sous laquelle (px²) le plan d'un triangle se calcule mal
const AIRE_FINE: f64 = 2.0;
/// au-delà, un triangle n'est plus une forme, c'est un défaut des données
const ETENDUE_MAX: f64 = 1e12;

/// Un triangle prêt à découper: ses sommets a, b, c par y croissant.
struct Triangle {
    rang: u32,
    l0: i32,
    l1: i32,
    fin: bool,
    xa: f64,
    ya: f64,
    xb: f64,
    yb: f64,
    da: f64,
    pac: f64,
    pab: f64,
    pbc: f64,
    gx: f64,
    gy: f64,
    dmin: f64,
    dmax: f64,
}

fn preparer(rang: usize, x: [f64; 3], y: [f64; 3], d: [f64; 3], largeur: usize,
            hauteur: usize) -> Option<Triangle> {
    let xn = x[0].min(x[1]).min(x[2]);
    let xm = x[0].max(x[1]).max(x[2]);
    let yn = y[0].min(y[1]).min(y[2]);
    let ym = y[0].max(y[1]).max(y[2]);
    // (min et max ignorent les NaN: il faut les chercher)
    if !(x.iter().chain(&y).chain(&d).all(|v| v.is_finite())
        && xm - xn < ETENDUE_MAX && ym - yn < ETENDUE_MAX)
    {
        return None;
    }
    let l0 = (yn - 0.5).ceil().max(0.0);
    let l1 = ((ym - 0.5).ceil() - 1.0).min(hauteur as f64 - 1.0);
    let c0 = (xn - 0.5).ceil().max(0.0);
    let c1 = ((xm - 0.5).ceil() - 1.0).min(largeur as f64 - 1.0);
    if l1 < l0 || c1 < c0 {
        return None;
    }
    let aire = 0.5
        * ((x[1] - x[0]) * (y[2] - y[0]) - (x[2] - x[0]) * (y[1] - y[0])).abs();
    if aire <= 0.0 {
        return None;
    }
    let mut o = [0usize, 1, 2];
    for (u, v) in [(0, 1), (1, 2), (0, 1)] {
        if y[o[v]] < y[o[u]] {
            o.swap(u, v);
        }
    }
    let [a, b, c] = o;
    let (hab, hac) = (y[b] - y[a], y[c] - y[a]);
    let (lab, lac) = (x[b] - x[a], x[c] - x[a]);
    let hbc = y[c] - y[b];
    let det = lab * hac - lac * hab;
    let (dz1, dz2) = (d[b] - d[a], d[c] - d[a]);
    let gx = (dz1 * hac - dz2 * hab) / det;
    let gy = (dz2 * lab - dz1 * lac) / det;
    let sain = gx.is_finite() && gy.is_finite();
    Some(Triangle {
        rang: rang as u32,
        l0: l0 as i32,
        l1: l1 as i32,
        fin: aire < AIRE_FINE || !sain,
        xa: x[a],
        ya: y[a],
        xb: x[b],
        yb: y[b],
        da: d[a],
        pac: lac / hac,
        pab: if hab > 0.0 { lab / hab } else { 0.0 },
        pbc: if hbc > 0.0 { (x[c] - x[b]) / hbc } else { 0.0 },
        gx: if sain { gx } else { 0.0 },
        gy: if sain { gy } else { 0.0 },
        dmin: d[a].min(d[b]).min(d[c]),
        dmax: d[a].max(d[b]).max(d[c]),
    })
}

impl Triangle {
    /// Les pixels de ce triangle sur cette ligne: (premier, après le dernier,
    /// profondeur du premier).
    #[inline]
    fn tranche(&self, ligne: i32, largeur: usize) -> Option<(usize, usize, f64)> {
        let yp = ligne as f64 + 0.5;
        let dy = yp - self.ya;
        let x1 = self.xa + dy * self.pac;
        let x2 = if yp < self.yb {
            self.xa + dy * self.pab
        } else {
            self.xb + (yp - self.yb) * self.pbc
        };
        let a = (x1.min(x2) - 0.5).ceil().max(0.0);
        let b = ((x1.max(x2) - 0.5).ceil() - 1.0).min(largeur as f64 - 1.0);
        if b < a {
            return None;
        }
        let depart = self.da + self.gx * (a + 0.5 - self.xa) + self.gy * dy;
        Some((a as usize, b as usize + 1, depart))
    }

    #[inline]
    fn profondeur(&self, depart: f64, k: usize) -> f32 {
        let p = depart + self.gx * k as f64;
        (if self.fin { p.clamp(self.dmin, self.dmax) } else { p }) as f32
    }
}

/// Les triangles qui touchent l'image, et le travail qu'ils demandent.
///
/// # Safety
/// `x`, `y`, `d`: 3·n (les n premiers sommets, puis les seconds…).
unsafe fn scene(x: *const f64, y: *const f64, d: *const f64, n: usize,
                largeur: usize, hauteur: usize) -> (Vec<Triangle>, usize) {
    let x = std::slice::from_raw_parts(x, 3 * n);
    let y = std::slice::from_raw_parts(y, 3 * n);
    let d = std::slice::from_raw_parts(d, 3 * n);
    let trois = |t: &[f64], i: usize| [t[i], t[i + n], t[i + 2 * n]];
    // la préparation compte autant que les pixels quand les triangles sont
    // petits: répartie, elle aussi
    let mut prets: Vec<Option<Triangle>> = Vec::new();
    prets.resize_with(n, || None);
    let f = fils::combien(n * 40);
    fils::par_bandes(&mut prets, 1, f, |premier, bande| {
        for (k, t) in bande.iter_mut().enumerate() {
            let i = premier + k;
            *t = preparer(i, trois(x, i), trois(y, i), trois(d, i), largeur,
                          hauteur);
        }
    });
    let triangles: Vec<Triangle> = prets.into_iter().flatten().collect();
    let mut travail = 0.0;
    for t in &triangles {
        let lignes = (t.l1 - t.l0 + 1) as f64;
        travail += 20.0 + lignes * 8.0
            + (t.yb - t.ya).abs().max(1.0).min(lignes) * largeur.min(64) as f64 * 0.2;
    }
    (triangles, travail.min(1e15) as usize)
}

/// Par bande d'image, les triangles qui la touchent, dans leur ordre.
struct Rangement {
    hauteur_bande: usize,
    bandes: Vec<Vec<u32>>,
}

fn ranger(triangles: &[Triangle], hauteur: usize) -> Rangement {
    let hauteur_bande = 16;
    let mut bandes = vec![Vec::new(); hauteur.div_ceil(hauteur_bande)];
    for (i, t) in triangles.iter().enumerate() {
        for b in &mut bandes[t.l0 as usize / hauteur_bande
                             ..=t.l1 as usize / hauteur_bande] {
            b.push(i as u32);
        }
    }
    Rangement { hauteur_bande, bandes }
}

impl Rangement {
    /// Les triangles de chaque morceau des lignes [ja, jb[.
    fn sur(&self, ja: usize, jb: usize)
           -> impl Iterator<Item = (usize, usize, &[u32])> {
        let h = self.hauteur_bande;
        (ja / h..jb.div_ceil(h))
            .map(move |b| (ja.max(b * h), jb.min((b + 1) * h), &self.bandes[b][..]))
    }
}

/// Les triangles opaques: le plus proche gagne, pixel par pixel; à égalité,
/// ce qui est déjà dans l'image reste, et le dernier de ces triangles gagne.
///
/// # Safety
/// `x`, `y`, `d`: 3·n; `rgb`: 3·n octets; `couleur`, `z`: largeur·hauteur.
#[no_mangle]
pub unsafe extern "C" fn nd_opaques(
    x: *const f64, y: *const f64, d: *const f64, rgb: *const u8, n: i64,
    largeur: i64, hauteur: i64, couleur: *mut u32, z: *mut f32,
) -> i32 {
    garde(|| {
        if n < 0 || largeur <= 0 || hauteur <= 0 || n > u32::MAX as i64 {
            return ARGUMENTS;
        }
        let (n, l, h) = (n as usize, largeur as usize, hauteur as usize);
        let rgb = std::slice::from_raw_parts(rgb, 3 * n);
        let couleur = std::slice::from_raw_parts_mut(couleur, l * h);
        let z = std::slice::from_raw_parts_mut(z, l * h);
        let (triangles, travail) = scene(x, y, d, n, l, h);
        if triangles.is_empty() {
            return FAIT;
        }
        let rangement = ranger(&triangles, h);
        // ce que ces triangles posent, à part: un pixel déjà là à la même
        // profondeur reste, mais entre eux le dernier l'emporte
        let fils = fils::combien(travail);
        fils::par_bandes2(couleur, z, l, fils, |ja, couleur, z| {
            let jb = ja + z.len() / l;
            let mut avant = vec![0f32; l];
            for (a, b, liste) in rangement.sur(ja, jb) {
                for j in a..b {
                    let ici = (j - ja) * l..(j - ja + 1) * l;
                    let (c, z) = (&mut couleur[ici.clone()], &mut z[ici]);
                    avant.copy_from_slice(z);
                    for &i in liste {
                        let t = &triangles[i as usize];
                        if (j as i32) < t.l0 || j as i32 > t.l1 {
                            continue;
                        }
                        let Some((p, q, depart)) = t.tranche(j as i32, l) else {
                            continue;
                        };
                        let r = 3 * t.rang as usize;
                        let teinte = 0xff00_0000
                            | (rgb[r] as u32) << 16
                            | (rgb[r + 1] as u32) << 8
                            | rgb[r + 2] as u32;
                        for k in 0..q - p {
                            let v = t.profondeur(depart, k);
                            if v <= z[p + k] && v < avant[p + k] {
                                z[p + k] = v;
                                c[p + k] = teinte;
                            }
                        }
                    }
                }
            }
        });
        FAIT
    })
}

/// Les triangles transparents: composés de la plus loin à la plus proche,
/// pixel par pixel; une face derrière une opaque ne compte pas. `devant`: la
/// profondeur de la plus proche.
///
/// # Safety
/// comme `nd_opaques`; `alpha`: n octets; `devant`: largeur·hauteur.
#[no_mangle]
pub unsafe extern "C" fn nd_transparents(
    x: *const f64, y: *const f64, d: *const f64, rgb: *const u8,
    alpha: *const u8, n: i64, largeur: i64, hauteur: i64, couleur: *mut u32,
    z: *const f32, devant: *mut f32,
) -> i32 {
    garde(|| {
        if n < 0 || largeur <= 0 || hauteur <= 0 || largeur > u32::MAX as i64
            || n > u32::MAX as i64
        {
            return ARGUMENTS;
        }
        let (n, l, h) = (n as usize, largeur as usize, hauteur as usize);
        let rgb = std::slice::from_raw_parts(rgb, 3 * n);
        let alpha = std::slice::from_raw_parts(alpha, n);
        let couleur = std::slice::from_raw_parts_mut(couleur, l * h);
        let z = std::slice::from_raw_parts(z, l * h);
        let devant = std::slice::from_raw_parts_mut(devant, l * h);
        let (triangles, travail) = scene(x, y, d, n, l, h);
        if triangles.is_empty() {
            return FAIT;
        }
        let rangement = ranger(&triangles, h);
        let fils = fils::combien(travail.saturating_mul(4));
        fils::par_bandes2(couleur, devant, l, fils, |ja, couleur, devant| {
            let jb = ja + devant.len() / l;
            // les couches d'une ligne: (pixel, la plus loin d'abord, rang)
            let mut couches: Vec<(u64, u32)> = Vec::new();
            for (a, b, liste) in rangement.sur(ja, jb) {
                for j in a..b {
                    let ici = (j - ja) * l..(j - ja + 1) * l;
                    let fond = &z[j * l..(j + 1) * l];
                    let (c, devant) =
                        (&mut couleur[ici.clone()], &mut devant[ici]);
                    couches.clear();
                    for &i in liste {
                        let t = &triangles[i as usize];
                        if (j as i32) < t.l0 || j as i32 > t.l1 {
                            continue;
                        }
                        let Some((p, q, depart)) = t.tranche(j as i32, l) else {
                            continue;
                        };
                        for k in 0..q - p {
                            let v = t.profondeur(depart, k);
                            if v < fond[p + k] {
                                if v < devant[p + k] {
                                    devant[p + k] = v;
                                }
                                let cle = ((p + k) as u64) << 32;
                                couches.push((cle | loin_dabord(v) as u64, t.rang));
                            }
                        }
                    }
                    couches.sort_unstable();
                    composer(c, &couches, rgb, alpha);
                }
            }
        });
        FAIT
    })
}

/// Un entier d'autant plus petit que la profondeur est grande.
#[inline]
fn loin_dabord(v: f32) -> u32 {
    let b = v.to_bits();
    // l'ordre des flottants dans celui des entiers sans signe…
    let croissant = if b >> 31 == 1 { !b } else { b | 0x8000_0000 };
    !croissant // … puis à l'envers
}

fn composer(ligne: &mut [u32], couches: &[(u64, u32)], rgb: &[u8], alpha: &[u8]) {
    let mut i = 0;
    while i < couches.len() {
        let pixel = (couches[i].0 >> 32) as usize;
        let mut c = ligne[pixel].to_le_bytes().map(|v| v as f32); // B G R A
        while i < couches.len() && (couches[i].0 >> 32) as usize == pixel {
            let t = couches[i].1 as usize;
            let a = alpha[t] as f32 / 255.0;
            let reste = 1.0 - a;
            for (v, s) in c.iter_mut().zip([
                rgb[3 * t + 2] as f32,
                rgb[3 * t + 1] as f32,
                rgb[3 * t] as f32,
                255.0,
            ]) {
                *v = *v * reste + s * a;
            }
            i += 1;
        }
        ligne[pixel] =
            u32::from_le_bytes(c.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8));
    }
}

/// Un segment de trait: (x, y, profondeur) en t = 0, sa pente, et l'intervalle
/// [t0, t1] que l'image montre.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Trait {
    pub x: f64,
    pub y: f64,
    pub d: f64,
    pub dx: f64,
    pub dy: f64,
    pub dd: f64,
    pub t0: f64,
    pub t1: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Plume {
    /// rouge, vert, bleu, alpha, de 0 à 255
    pub rgba: [f64; 4],
    pub epaisseur: f64,
    pub biais: f64,
    /// un trait derrière une face transparente, moins marqué que devant
    pub derriere: f64,
    pub lisse: i64,
}

/// Les traits que les faces opaques ne cachent pas. Un trait qui borde une
/// face a sa profondeur: il est vu si, au biais près, il n'est pas derrière au
/// moins un des pixels voisins. `devant` peut être nul (rien de transparent).
///
/// # Safety
/// `traits`: n; `couleur`, `z` et `devant`: largeur·hauteur.
#[no_mangle]
pub unsafe extern "C" fn nd_traits(
    traits: *const Trait, n: i64, plume: *const Plume, largeur: i64,
    hauteur: i64, couleur: *mut u32, z: *const f32, devant: *const f32,
) -> i32 {
    garde(|| {
        if n < 0 || largeur <= 0 || hauteur <= 0 {
            return ARGUMENTS;
        }
        let (l, h) = (largeur as usize, hauteur as usize);
        let traits = std::slice::from_raw_parts(traits, n as usize);
        let p = &*plume;
        let couleur = std::slice::from_raw_parts_mut(couleur, l * h);
        let z = std::slice::from_raw_parts(z, l * h);
        let devant = (!devant.is_null())
            .then(|| std::slice::from_raw_parts(devant, l * h));
        let demi = (p.epaisseur + 1.0) / 2.0;
        let rayon = demi.ceil() as i64;
        let biais = p.biais as f32;
        // la part de chaque pixel que les traits couvrent, et lesquels
        let mut couvert = vec![0f32; l * h];
        let mut touches: Vec<usize> = Vec::new();
        let mut couvrir = |pixel: usize, part: f32| {
            if part > couvert[pixel] {
                if couvert[pixel] == 0.0 {
                    touches.push(pixel);
                }
                couvert[pixel] = part;
            }
        };
        for t in traits {
            let etapes = (t.dx.abs().max(t.dy.abs()) * (t.t1 - t.t0)).ceil();
            // (coupé à l'image: au plus sa diagonale, à peu près)
            if !(0.0..1e7).contains(&etapes) {
                continue;
            }
            let etapes = etapes as i64 + 1;
            let horizontal = t.dx.abs() >= t.dy.abs();
            for k in 0..etapes {
                let u = t.t0 + (t.t1 - t.t0) * (k as f64 / (etapes - 1).max(1) as f64);
                let (x, y) = (t.x + u * t.dx, t.y + u * t.dy);
                let d = (t.d + u * t.dd) as f32;
                let (ix, iy) = (x.floor(), y.floor());
                if !(ix >= 0.0 && ix < l as f64 && iy >= 0.0 && iy < h as f64) {
                    continue;
                }
                let (ix, iy) = (ix as usize, iy as usize);
                let ici = iy * l + ix;
                let autour = [
                    ici,
                    iy * l + ix.saturating_sub(1),
                    iy * l + (ix + 1).min(l - 1),
                    iy.saturating_sub(1) * l + ix,
                    (iy + 1).min(h - 1) * l + ix,
                ];
                let plus_loin = |z: &[f32]| {
                    autour.iter().fold(f32::NEG_INFINITY, |m, &q| m.max(z[q]))
                };
                if d - biais > plus_loin(z) {
                    continue;
                }
                let force = match devant {
                    Some(v) if d - biais > plus_loin(v) => p.derriere as f32,
                    _ => 1.0,
                };
                if p.lisse == 0 {
                    couvrir(ici, force);
                    continue;
                }
                // selon la distance à l'axe, sur le petit axe
                let mineur = (if horizontal { y } else { x }) - 0.5;
                let base = mineur.floor();
                let reste = mineur - base;
                let limite = if horizontal { h } else { l } as i64;
                for ecart in 1 - rayon..=rayon {
                    let c = (demi - (reste - ecart as f64).abs()).clamp(0.0, 1.0);
                    let m = base as i64 + ecart;
                    if c > 0.0 && m >= 0 && m < limite {
                        let m = m as usize;
                        let pixel = if horizontal { m * l + ix } else { iy * l + m };
                        couvrir(pixel, (c * force as f64) as f32);
                    }
                }
            }
        }
        let a = p.rgba[3] / 255.0;
        let source = [p.rgba[2] * a, p.rgba[1] * a, p.rgba[0] * a, a * 255.0]
            .map(|v| v as f32);
        let a = a as f32;
        for &q in &touches {
            let c = couvert[q];
            let dessous = couleur[q].to_le_bytes();
            couleur[q] = u32::from_le_bytes(std::array::from_fn(|i| {
                let v = dessous[i] as f32 * (1.0 - a * c) + source[i] * c + 0.5;
                v.clamp(0.0, 255.0) as u8
            }));
        }
        FAIT
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_plus_loin_passe_dabord() {
        let v = [f32::MAX, 10.0, 1.5, 0.0, -0.5, -20.0];
        assert!(v.windows(2).all(|p| loin_dabord(p[0]) < loin_dabord(p[1])));
    }
}
