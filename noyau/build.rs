//! L'empreinte des sources, donnée par tools/construire_noyau.py, entre dans
//! la bibliothèque: NeoDrive et ses tests savent d'où elle sort.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=NEODRIVE_NOYAU_SOURCES");
    let e = std::env::var("NEODRIVE_NOYAU_SOURCES").unwrap_or_default();
    let e = if e.is_empty() { "inconnue".to_string() } else { e };
    println!("cargo:rustc-env=NOYAU_EMPREINTE={e}");
}
