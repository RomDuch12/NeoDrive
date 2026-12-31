//! La lecture du texte d'un programme: les niveaux d'une séquence, son tracé
//! en plan, ses bornes, le code sans ses commentaires.
//!
//! Chaque fonction rend 1 quand un nombre ou une ligne sort de l'ordinaire:
//! l'appelant relit alors en Python.

use crate::{garde, ARGUMENTS, FAIT};

// ── les niveaux d'une séquence ─────────────────────────────────────────

/// Les blancs de `str.strip()` en ASCII.
fn blanc(c: u8) -> bool {
    matches!(c, b' ' | 9..=13 | 0x1c..=0x1f)
}

/// Une lettre de mot, pour `\b` (un octet hors ASCII en est une).
fn lettre(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// La ligne commence-t-elle par « Line », « Arc CW » ou « Arc CCW »?
fn coupe(ligne: &[u8]) -> bool {
    let reste = if let Some(r) = ligne.strip_prefix(b"Line") {
        r
    } else if let Some(r) = ligne.strip_prefix(b"Arc") {
        let n = r.iter().take_while(|&&c| blanc(c)).count();
        let r = &r[n..];
        match r.strip_prefix(b"CCW").or_else(|| r.strip_prefix(b"CW")) {
            Some(r) if n > 0 => r,
            _ => return false,
        }
    } else {
        return false;
    };
    !reste.first().is_some_and(|&c| lettre(c))
}

/// Le texte du premier « Z = nombre » de la ligne.
fn cote_z(ligne: &[u8]) -> Option<&[u8]> {
    let mut i = 0;
    while let Some(k) = ligne[i..].iter().position(|&c| c == b'Z') {
        let z = i + k;
        i = z + 1;
        if z > 0 && lettre(ligne[z - 1]) {
            continue;
        }
        let passer = |mut j: usize| {
            while j < ligne.len() && blanc(ligne[j]) {
                j += 1;
            }
            j
        };
        let j = passer(z + 1);
        if ligne.get(j) != Some(&b'=') {
            continue;
        }
        let debut = passer(j + 1);
        let chiffres = debut
            + matches!(ligne.get(debut), Some(b'+' | b'-')) as usize;
        let fin = chiffres
            + ligne[chiffres..]
                .iter()
                .take_while(|c| c.is_ascii_digit() || **c == b'.')
                .count();
        if fin > chiffres {
            return Some(&ligne[debut..fin]);
        }
    }
    None
}

/// `simpl_batch.sequence_z_levels`: les Z différents des lignes de coupe,
/// triés. Rend 1 si une ligne est à lire en Python, 2 si `sortie` est trop
/// petite (`trouves` dit alors combien il en faut).
///
/// # Safety
/// `texte`: n octets; `sortie`: place; `trouves`: 1.
#[no_mangle]
pub unsafe extern "C" fn nd_niveaux(
    texte: *const u8, n: i64, sortie: *mut f64, place: i64,
    trouves: *mut i64,
) -> i32 {
    garde(|| {
        if n < 0 || place < 0 {
            return ARGUMENTS;
        }
        let texte = std::slice::from_raw_parts(texte, n as usize);
        let mut z: Vec<f64> = Vec::new();
        for ligne in texte.split(|&c| c == b'\n') {
            let debut = ligne.iter().take_while(|&&c| blanc(c)).count();
            let ligne = &ligne[debut..];
            match ligne.first() {
                Some(b'L' | b'A') => {}
                // (une espace insécable en tête: Python l'enlève)
                Some(&c) if c >= 0x80 => return 1,
                _ => continue,
            }
            if !matches!(ligne, [b'L', b'i', ..] | [b'A', b'r', ..]) {
                continue;
            }
            if !ligne.is_ascii() {
                return 1;
            }
            if !coupe(ligne) {
                continue;
            }
            let Some(t) = cote_z(ligne) else { continue };
            match std::str::from_utf8(t).ok().and_then(|t| t.parse().ok()) {
                Some(v) if z.last() != Some(&v) => z.push(v),
                Some(_) => {}
                None => return 1,
            }
        }
        z.sort_unstable_by(f64::total_cmp);
        z.dedup();
        *trouves = z.len() as i64;
        if z.len() > place as usize {
            return 2;
        }
        std::slice::from_raw_parts_mut(sortie, z.len()).copy_from_slice(&z);
        FAIT
    })
}

// ── le tracé d'une séquence ────────────────────────────────────────────

/// Un déplacement en plan (`simpl_analyzer.parse_sequences`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Segment {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    coupe: f64,
}

#[repr(C)]
pub struct Trace {
    segments: i64,
    mouvements: i64,
    /// (z_haut < z_bas: aucun Z retenu)
    z_bas: f64,
    z_haut: f64,
}

/// Le mot de tête d'un mouvement: (longueur, est-ce une coupe).
fn mouvement(ligne: &[u8]) -> Option<(usize, bool)> {
    for (mot, coupe) in
        [(&b"Line"[..], true), (b"Rapid", false), (b"PrePositioning", false)]
    {
        if ligne.starts_with(mot) {
            let fini = !ligne.get(mot.len()).is_some_and(|&c| lettre(c));
            return fini.then_some((mot.len(), coupe));
        }
    }
    if !ligne.starts_with(b"Arc") || !coupe(ligne) {
        return None;
    }
    let mot = ligne.iter().position(|&c| c == b'W')? + 1;
    Some((mot, true))
}

/// « = nombre » à partir de `i`: (début, fin) du nombre.
fn egal_nombre(t: &[u8], i: usize, signe: bool) -> Option<(usize, usize)> {
    let passer = |mut j: usize| {
        while j < t.len() && blanc(t[j]) {
            j += 1;
        }
        j
    };
    let j = passer(i);
    if t.get(j) != Some(&b'=') {
        return None;
    }
    let debut = passer(j + 1);
    let chiffres =
        debut + (signe && matches!(t.get(debut), Some(b'+' | b'-'))) as usize;
    let n = t[chiffres..]
        .iter()
        .take_while(|c| c.is_ascii_digit() || **c == b'.')
        .count();
    (n > 0).then_some((debut, chiffres + n))
}

fn nombre(t: &[u8]) -> Option<f64> {
    std::str::from_utf8(t).ok()?.parse().ok()
}

/// `simpl_analyzer.parse_sequences` pour le texte d'une séquence: ses
/// déplacements en plan (au plus `place`), et ce qu'elle parcourt.
///
/// # Safety
/// `texte`: n octets; `sortie`: place; `trace`: 1.
#[no_mangle]
pub unsafe extern "C" fn nd_trace(
    texte: *const u8, n: i64, sortie: *mut Segment, place: i64,
    trace: *mut Trace,
) -> i32 {
    garde(|| {
        if n < 0 || place < 0 {
            return ARGUMENTS;
        }
        let texte = std::slice::from_raw_parts(texte, n as usize);
        let sortie = std::slice::from_raw_parts_mut(sortie, place as usize);
        let (mut x, mut y, mut z) = (0.0, 0.0, 100.0);
        let (mut ecrits, mut mouvements) = (0, 0);
        let (mut bas, mut haut) = (f64::INFINITY, f64::NEG_INFINITY);
        for ligne in texte.split(|&c| c == b'\n') {
            let debut = ligne.iter().take_while(|&&c| blanc(c)).count();
            let ligne = &ligne[debut..];
            if !ligne.is_ascii()
                && !matches!(ligne[0], b'#' | b'F' | b'S' | b'T' | b'$')
            {
                return 1; // (sauf un commentaire, une avance, une broche…)
            }
            let Some((mot, coupe)) = mouvement(ligne) else { continue };
            // (un axe écrit deux fois: le dernier, comme en Python)
            let mut cotes = [x, y, z];
            let mut i = mot;
            while i < ligne.len() {
                let c = ligne[i];
                if matches!(c, b'X' | b'Y' | b'Z') && !lettre(ligne[i - 1]) {
                    if let Some((a, b)) = egal_nombre(ligne, i + 1, true) {
                        let Some(v) = nombre(&ligne[a..b]) else { return 1 };
                        cotes[(c - b'X') as usize] = v;
                        i = b;
                        continue;
                    }
                }
                i += 1;
            }
            let [nx, ny, nz] = cotes;
            mouvements += 1;
            if nz <= 0.5 {
                bas = bas.min(nz);
                haut = haut.max(nz);
            }
            if (nx != x || ny != y) && ecrits < sortie.len() {
                let coupe = (coupe && (nz <= 0.0 || z <= 0.0)) as u8 as f64;
                sortie[ecrits] = Segment { x1: x, y1: y, x2: nx, y2: ny, coupe };
                ecrits += 1;
            }
            (x, y, z) = (nx, ny, nz);
        }
        *trace = Trace {
            segments: ecrits as i64, mouvements, z_bas: bas, z_haut: haut,
        };
        FAIT
    })
}

// ── les bornes d'un bloc ───────────────────────────────────────────────

/// `ParameterFormWidget._bornes_du_texte`: xmin, xmax, ymin, ymax, zmin
/// (infinis s'il n'y en a pas).
///
/// # Safety
/// `texte`: n octets; `bornes`: 5.
#[no_mangle]
pub unsafe extern "C" fn nd_bornes(
    texte: *const u8, n: i64, bornes: *mut f64,
) -> i32 {
    garde(|| {
        if n < 0 {
            return ARGUMENTS;
        }
        let t = std::slice::from_raw_parts(texte, n as usize);
        let b = std::slice::from_raw_parts_mut(bornes, 5);
        let mut m = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY,
                     f64::NEG_INFINITY, f64::INFINITY];
        for (i, &c) in t.iter().enumerate() {
            let mot = match c {
                b'X' | b'Y' | b'Z' => 1,
                b'd' if t[i..].starts_with(b"depth") => 5,
                _ => continue,
            };
            if i > 0 && lettre(t[i - 1]) {
                if t[i - 1] >= 0x80 {
                    return 1; // une lettre accentuée, ou un signe?
                }
                continue;
            }
            // un blanc ou un chiffre hors ASCII: Python les reconnaît
            let suite = t[i + mot..]
                .iter()
                .position(|&c| {
                    !(blanc(c) || c.is_ascii_digit()
                      || matches!(c, b'=' | b'.' | b'+' | b'-'))
                })
                .map(|k| t[i + mot + k]);
            if suite.is_some_and(|c| c >= 0x80) {
                return 1;
            }
            let Some((a, f)) = egal_nombre(t, i + mot, mot == 1) else {
                continue;
            };
            let Some(v) = nombre(&t[a..f]) else { return 1 };
            match c {
                b'X' => (m[0], m[1]) = (m[0].min(v), m[1].max(v)),
                b'Y' => (m[2], m[3]) = (m[2].min(v), m[3].max(v)),
                b'Z' if v < 0.0 => m[4] = m[4].min(v),
                b'Z' => {}
                _ => m[4] = m[4].min(-v),
            }
        }
        b.copy_from_slice(&m);
        FAIT
    })
}

// ── le code sans ses commentaires ──────────────────────────────────────

/// Les blancs de `str.split()`.
fn blanc_python(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\x1c'..='\x1f')
}

/// Les fins de ligne de `str.splitlines()`.
fn fin_de_ligne(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c'..='\x1e' | '\u{85}'
             | '\u{2028}' | '\u{2029}')
}

/// `simpl_importer._lignes_executees`: les lignes sans leurs blancs en trop,
/// ni les vides ni les commentaires, séparées par « \n ». `sortie` a la
/// taille du texte; `ecrits`: ce qui en est rempli.
///
/// # Safety
/// `texte`: n octets; `sortie`: n; `ecrits`: 1.
#[no_mangle]
pub unsafe extern "C" fn nd_epurer(
    texte: *const u8, n: i64, sortie: *mut u8, ecrits: *mut i64,
) -> i32 {
    garde(|| {
        if n < 0 {
            return ARGUMENTS;
        }
        let texte = std::slice::from_raw_parts(texte, n as usize);
        let Ok(texte) = std::str::from_utf8(texte) else { return 1 };
        let sortie = std::slice::from_raw_parts_mut(sortie, n as usize);
        let mut k = 0;
        for ligne in texte.split(fin_de_ligne) {
            let mut mots = ligne.split(blanc_python).filter(|m| !m.is_empty());
            let Some(premier) = mots.next() else { continue };
            if premier.starts_with('#') || premier.starts_with("//") {
                continue;
            }
            // (jamais plus long que le texte: chaque séparateur écrit en
            // remplace au moins un)
            let mut poser = |separateur: Option<u8>, mot: &str| {
                if let Some(s) = separateur {
                    sortie[k] = s;
                    k += 1;
                }
                sortie[k..k + mot.len()].copy_from_slice(mot.as_bytes());
                k += mot.len();
            };
            poser(None, premier);
            for mot in mots {
                poser(Some(b' '), mot);
            }
            if k < sortie.len() {
                sortie[k] = b'\n';
                k += 1;
            } else {
                *ecrits = k as i64;
                return FAIT;
            }
        }
        *ecrits = k.saturating_sub((k > 0) as usize) as i64;
        FAIT
    })
}
