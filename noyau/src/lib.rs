//! Le noyau de calcul de NeoDrive.
//!
//! Des fonctions C, appelées par `src/core/noyau.py` (ctypes) sur des
//! tableaux numpy. Python alloue et valide tout (types, tailles,
//! contiguïté); ici on ne fait que calculer, sans verrou de Python: la
//! fenêtre reste vivante.
//!
//! Chaque fonction a son équivalent en Python dans NeoDrive: le repli
//! quand cette bibliothèque manque, et la référence des tests
//! (tests/test_noyau.py).
//!
//! Codes rendus: 0 = fait; positif = un cas dit par la fonction; -1 = des
//! arguments impossibles; -2 = une panique, rattrapée ici.

mod anneaux;
mod broche;
mod cartes;
mod fils;
mod matiere;
mod parcours;
mod raster;
mod squelette;
mod surfaces;
mod texte;

use std::panic::{catch_unwind, AssertUnwindSafe};

/// À relever à CHAQUE changement de signature: `noyau.py` refuse une
/// bibliothèque d'une autre version (une DLL restée d'un ancien build).
pub const ABI: u32 = 4;

pub(crate) const FAIT: i32 = 0;
pub(crate) const ARGUMENTS: i32 = -1;
pub(crate) const PANIQUE: i32 = -2;

/// Aucune panique ne passe la frontière C.
pub(crate) fn garde<F: FnOnce() -> i32>(f: F) -> i32 {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(PANIQUE)
}

#[no_mangle]
pub extern "C" fn nd_abi() -> u32 {
    ABI
}

/// L'empreinte des sources dont sort cette bibliothèque
/// (tools/construire_noyau.py), terminée par un zéro.
#[no_mangle]
pub extern "C" fn nd_sources() -> *const u8 {
    concat!(env!("NOYAU_EMPREINTE"), "\0").as_ptr()
}

/// Le nombre de fils au plus (0: autant que le processeur en a). Pour les
/// tests: le résultat ne dépend jamais du nombre de fils.
#[no_mangle]
pub extern "C" fn nd_fils_max(n: u32) {
    fils::limiter(n as usize);
}
