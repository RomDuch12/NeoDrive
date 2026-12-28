//! Le partage du travail entre fils, par bandes de lignes.
//!
//! Une bande n'appartient qu'à un fil: rien à verrouiller, et le résultat ne
//! dépend ni du nombre de fils ni de leur ordre.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

static LIMITE: AtomicUsize = AtomicUsize::new(0);

/// Un fil ne vaut son démarrage qu'à partir de ce travail (à peu près des
/// nanosecondes).
const TRAVAIL_PAR_FIL: usize = 150_000;
/// Des bandes plus nombreuses que les fils: le travail est rarement réparti
/// également (la pièce est au milieu du brut).
const BANDES_PAR_FIL: usize = 4;

pub fn limiter(n: usize) {
    LIMITE.store(n, Ordering::Relaxed);
}

/// Combien de fils pour ce travail (en nanosecondes environ).
pub fn combien(travail: usize) -> usize {
    let limite = LIMITE.load(Ordering::Relaxed);
    let coeurs = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let au_plus = if limite > 0 { limite } else { coeurs };
    (travail / TRAVAIL_PAR_FIL).clamp(1, au_plus.max(1))
}

/// Les bandes de lignes d'un partage: (première ligne, contenu), chacune prise
/// une seule fois.
fn repartir<B: Send>(bandes: Vec<(usize, B)>, fils: usize,
                     f: impl Fn(usize, B) + Sync) {
    let bandes: Vec<Mutex<Option<(usize, B)>>> =
        bandes.into_iter().map(|b| Mutex::new(Some(b))).collect();
    let suivante = AtomicUsize::new(0);
    let tourner = || loop {
        let k = suivante.fetch_add(1, Ordering::Relaxed);
        let Some(case) = bandes.get(k) else { return };
        let prise = case.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((premiere, bande)) = prise {
            f(premiere, bande);
        }
    };
    std::thread::scope(|s| {
        for _ in 1..fils {
            s.spawn(tourner);
        }
        tourner();
    });
}

/// Des bandes de combien de lignes pour ce nombre de fils.
fn hauteur_de_bande(lignes: usize, fils: usize) -> usize {
    lignes.div_ceil(fils * BANDES_PAR_FIL).max(1)
}

/// `f(première ligne, lignes)` sur des bandes de `donnees` (des lignes de
/// `largeur` éléments), réparties entre `fils` fils.
pub fn par_bandes<T, F>(donnees: &mut [T], largeur: usize, fils: usize, f: F)
where
    T: Send,
    F: Fn(usize, &mut [T]) + Sync,
{
    if largeur == 0 || donnees.is_empty() {
        return;
    }
    let lignes = donnees.len() / largeur;
    let fils = fils.min(lignes).max(1);
    if fils == 1 {
        f(0, donnees);
        return;
    }
    let h = hauteur_de_bande(lignes, fils);
    let bandes = donnees.chunks_mut(h * largeur).enumerate();
    repartir(bandes.map(|(k, b)| (k * h, b)).collect(), fils, f);
}

/// `par_bandes` sur deux tableaux de la même forme.
pub fn par_bandes2<A, B, F>(a: &mut [A], b: &mut [B], largeur: usize,
                            fils: usize, f: F)
where
    A: Send,
    B: Send,
    F: Fn(usize, &mut [A], &mut [B]) + Sync,
{
    assert_eq!(a.len(), b.len());
    if largeur == 0 || a.is_empty() {
        return;
    }
    let lignes = a.len() / largeur;
    let fils = fils.min(lignes).max(1);
    if fils == 1 {
        f(0, a, b);
        return;
    }
    let h = hauteur_de_bande(lignes, fils);
    let bandes = a.chunks_mut(h * largeur).zip(b.chunks_mut(h * largeur));
    repartir(bandes.enumerate().map(|(k, p)| (k * h, p)).collect(), fils,
             |premiere, (a, b)| f(premiere, a, b));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_ligne_passe_une_fois() {
        for fils in [1, 2, 7, 16] {
            let mut d = vec![0usize; 103 * 5];
            par_bandes(&mut d, 5, fils, |premiere, bande| {
                for (k, ligne) in bande.chunks_mut(5).enumerate() {
                    for v in ligne {
                        *v += premiere + k + 1;
                    }
                }
            });
            for (j, ligne) in d.chunks(5).enumerate() {
                assert!(ligne.iter().all(|&v| v == j + 1), "ligne {j}");
            }
        }
    }
}
