//! L'amincissement d'une image (src/io/vecteur/trace_image.py): Zhang–Suen,
//! et les coins d'escalier.
//!
//! Les huit voisins d'un pixel tiennent dans un octet: ce qui le garde ou
//! l'enlève se lit dans une table.

use crate::{garde, ARGUMENTS, FAIT};

/// P2..P9 de Zhang–Suen: N, NE, E, SE, S, SO, O, NO.
const VOISINS: [(isize, isize); 8] = [
    (-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1),
];

/// Le pixel de ces voisins part-il à cette sous-passe ?
fn part(v: usize, passe: usize) -> bool {
    let a = |i: usize| v >> (i % 8) & 1 == 1;
    let nombre = v.count_ones();
    let transitions = (0..8).filter(|&i| !a(i) && a(i + 1)).count();
    let (p2, p4, p6, p8) = (a(0), a(2), a(4), a(6));
    (2..=6).contains(&nombre)
        && transitions == 1
        && if passe == 0 {
            !(p2 && p4 && p6) && !(p4 && p6 && p8)
        } else {
            !(p2 && p4 && p8) && !(p2 && p6 && p8)
        }
}

/// Les voisins (deux au moins) se touchent-ils tous sans passer par le pixel ?
fn escalier(v: usize) -> bool {
    if v.count_ones() < 2 {
        return false;
    }
    let mut groupe = 1usize << v.trailing_zeros();
    loop {
        let mut plus = groupe;
        for i in 0..8 {
            if v >> i & 1 == 0 || plus >> i & 1 == 1 {
                continue;
            }
            let touche = (0..8).any(|k| {
                groupe >> k & 1 == 1
                    && (VOISINS[i].0 - VOISINS[k].0).abs() <= 1
                    && (VOISINS[i].1 - VOISINS[k].1).abs() <= 1
            });
            if touche {
                plus |= 1 << i;
            }
        }
        if plus == groupe {
            return groupe == v;
        }
        groupe = plus;
    }
}

fn table(f: impl Fn(usize) -> bool) -> [bool; 256] {
    std::array::from_fn(f)
}

/// L'image bordée d'un pixel de vide, et ses décalages de voisins.
struct Bordee {
    a: Vec<u8>,
    decalages: [isize; 8],
}

impl Bordee {
    fn neuve(m: &[u8], h: usize, w: usize) -> Bordee {
        let l = w + 2;
        let mut a = vec![0u8; l * (h + 2)];
        for y in 0..h {
            for (d, s) in a[(y + 1) * l + 1..].iter_mut().zip(&m[y * w..(y + 1) * w]) {
                *d = (*s != 0) as u8;
            }
        }
        let decalages =
            std::array::from_fn(|i| VOISINS[i].0 * l as isize + VOISINS[i].1);
        Bordee { a, decalages }
    }

    #[inline]
    fn voisins(&self, p: u32) -> usize {
        let mut v = 0usize;
        for (i, d) in self.decalages.iter().enumerate() {
            // (p est un pixel de l'image: ses voisins sont dans la bordure)
            v |= (self.a[(p as isize + d) as usize] as usize) << i;
        }
        v
    }

    fn allumes(&self) -> Vec<u32> {
        (0..self.a.len() as u32).filter(|&p| self.a[p as usize] != 0).collect()
    }

    fn rendre(&self, m: &mut [u8], h: usize, w: usize) {
        let l = w + 2;
        for y in 0..h {
            m[y * w..(y + 1) * w]
                .copy_from_slice(&self.a[(y + 1) * l + 1..(y + 1) * l + 1 + w]);
        }
    }
}

fn image<'a>(m: *mut u8, h: i64, w: i64) -> Option<(&'a mut [u8], usize, usize)> {
    if h <= 0 || w <= 0 || (h + 2).checked_mul(w + 2)? > u32::MAX as i64 {
        return None;
    }
    let (h, w) = (h as usize, w as usize);
    // SAFETY: l'appelant garantit h·w octets
    Some((unsafe { std::slice::from_raw_parts_mut(m, h * w) }, h, w))
}

/// Au plus `tours` tours d'amincissement, sur place. Les candidats d'une
/// sous-passe se trouvent sur l'image du début, puis chacun est revérifié sur
/// l'état COURANT avant de partir. Rend 0 quand plus rien ne bouge, 1 s'il en
/// reste.
///
/// # Safety
/// `m`: h·w octets (0 ou 1).
#[no_mangle]
pub unsafe extern "C" fn nd_amincir(m: *mut u8, h: i64, w: i64, tours: i64) -> i32 {
    garde(|| {
        let Some((m, h, w)) = image(m, h, w) else { return ARGUMENTS };
        let tables = [table(|v| part(v, 0)), table(|v| part(v, 1))];
        let mut b = Bordee::neuve(m, h, w);
        let mut allumes = b.allumes();
        let mut candidats = Vec::new();
        let mut reste = 1;
        for _ in 0..tours {
            let mut change = false;
            for t in &tables {
                candidats.clear();
                candidats.extend(
                    allumes.iter().copied().filter(|&p| t[b.voisins(p)]));
                for &p in &candidats {
                    if t[b.voisins(p)] {
                        b.a[p as usize] = 0;
                        change = true;
                    }
                }
                allumes.retain(|&p| b.a[p as usize] != 0);
            }
            if !change {
                reste = FAIT;
                break;
            }
        }
        b.rendre(m, h, w);
        reste
    })
}

/// Les coins d'escalier qui ne relient rien s'en vont, un par un, dans
/// l'ordre de l'image.
///
/// # Safety
/// `m`: h·w octets (0 ou 1).
#[no_mangle]
pub unsafe extern "C" fn nd_retirer_escaliers(m: *mut u8, h: i64, w: i64) -> i32 {
    garde(|| {
        let Some((m, h, w)) = image(m, h, w) else { return ARGUMENTS };
        let t = table(escalier);
        let mut b = Bordee::neuve(m, h, w);
        for p in b.allumes() {
            if t[b.voisins(p)] {
                b.a[p as usize] = 0;
            }
        }
        b.rendre(m, h, w);
        FAIT
    })
}
