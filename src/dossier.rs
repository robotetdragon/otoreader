//! Le dossier Oto Reader : des fichiers ordinaires, qu'un logiciel comme Nextcloud ou Syncthing porte
//! d'une machine à l'autre, et qu'Obsidian peut ouvrir.
//!
//! - `flux.json` : les flux, leurs dossiers et leur ordre ;
//! - une note Markdown par article à lire plus tard, reconnue à sa ligne `oto-id`, où qu'elle soit rangée ;
//! - `.oto/lus-<machine>.json` : chaque machine n'écrit que le sien, pour ne jamais créer de conflit.

use crate::fusion;
use crate::langue::{tr, Langue};
use crate::modele::{self, Abonnements, Article, Flux};
use crate::note;
use crate::synchro::{Fiche, Fiches};
use crate::texte::Bloc;
use chrono::{Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

const FORMAT: u32 = 1;
const FLUX: &str = "flux.json";
const CACHE: &str = ".oto";
const NOM: &str = "Oto Reader";
/// Assez pour les propriétés d'une note, sans lire tout le texte.
const ENTETE: u64 = 16 * 1024;
const NOTE_MAX: u64 = 5 * 1024 * 1024;
const PROFONDEUR_MAX: usize = 12;

/// Le dossier relié à cette machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lieu {
    pub chemin: PathBuf,
    /// Distingue deux machines qui porteraient le même nom.
    pub marque: String,
}

/// `flux.json`. Les noms des sous-dossiers y sont, pour que des machines de langues différentes s'accordent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Liste {
    format: u32,
    plus_tard: String,
    archives: String,
    flux: Vec<Flux>,
    /// Flux supprimés, avec la date, pour qu'une autre machine ne les ramène pas.
    #[serde(default)]
    supprimes: BTreeMap<String, i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Lus {
    format: u32,
    lus: BTreeMap<String, i64>,
    non_lus: BTreeMap<String, i64>,
    retires: BTreeMap<String, i64>,
}

pub struct Demande<'a> {
    pub lieu: &'a Lieu,
    pub local: &'a Abonnements,
    /// Dernier état commun. Ses articles à lire plus tard avaient tous leur note.
    pub base: Option<&'a Abonnements>,
    pub presents: &'a HashSet<String>,
    /// Articles dont la note est à écrire. Vrai : leur texte ne s'améliorera pas.
    pub articles: &'a [(Article, bool)],
    /// Articles dont le texte complet vient d'arriver, après leur note.
    pub refaire: &'a HashSet<String>,
    /// Adresse vers identifiant, pour une note qui a perdu le sien.
    pub liens: &'a HashMap<String, String>,
    /// Les blocs à lire d'un article.
    pub blocs: &'a dyn Fn(&Article) -> Vec<Bloc>,
    /// À la fermeture : ne pas faire attendre.
    pub presse: bool,
}

pub struct Bilan {
    pub abonnements: Abonnements,
    /// Articles qui n'étaient que dans le dossier.
    pub fiches: Fiches,
    /// Articles sans note pour l'instant : leur texte complet n'est pas arrivé.
    pub attente: BTreeSet<String>,
}

fn noms() -> (&'static str, &'static str) {
    match crate::langue::courante() {
        Langue::Fr => ("À lire plus tard", "Archives"),
        Langue::En => ("Read later", "Archive"),
        Langue::Es => ("Leer más tarde", "Archivo"),
        Langue::De => ("Später lesen", "Archiv"),
    }
}

/// Le dossier à utiliser quand on choisit `d` : lui-même s'il est vide ou déjà à Oto Reader,
/// sinon un sous-dossier, pour ne pas se mélanger aux fichiers des autres.
pub fn prepare(d: &Path) -> std::io::Result<PathBuf> {
    let cache = |e: &std::fs::DirEntry| e.file_name().to_string_lossy().starts_with('.');
    let vide = !std::fs::read_dir(d)?.flatten().any(|e| !cache(&e) && e.file_name() != "desktop.ini");
    let deja = d.join(CACHE).is_dir() || matches!(lit_liste(&d.join(FLUX)), Ok(Some(_)));
    if vide || deja || d.file_name().is_some_and(|n| n == NOM) {
        return Ok(d.into());
    }
    let d = d.join(NOM);
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

pub fn marque(machine: &str) -> String {
    let mut o = [0u8; 2];
    let _ = getrandom::fill(&mut o);
    format!("{machine}-{:02x}{:02x}", o[0], o[1])
}

fn lit_liste(f: &Path) -> Result<Option<Liste>, String> {
    let o = match std::fs::read(f) {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Le fichier flux.json ne se laisse pas lire. Nouvel essai plus tard.".into()),
    };
    // un fichier abîmé n'est jamais remplacé : il contient peut-être encore la liste
    let illisible = |_| "Le fichier flux.json est illisible. Il n’a pas été touché.".to_string();
    let v: serde_json::Value = serde_json::from_slice(&o).map_err(illisible)?;
    if v["format"].as_u64().is_some_and(|f| f > FORMAT as u64) {
        return Err("Une autre machine a une version plus récente. Mets Oto Reader à jour ici.".into());
    }
    serde_json::from_value(v).map(Some).map_err(illisible)
}

/// Un nom de sous-dossier venu d'un fichier ne doit pas mener ailleurs, sur aucun système :
/// Linux accepte « C:\ » comme nom, pas Windows.
fn nom_sur(nom: &str, defaut: &str) -> String {
    let mut c = Path::new(nom).components();
    let simple = matches!((c.next(), c.next()), (Some(Component::Normal(n)), None) if n == nom);
    if simple && !nom.starts_with('.') && !nom.contains(['/', '\\', ':']) { nom.into() } else { defaut.into() }
}

fn json(d: &Path, debut: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.ends_with(".json") && debut(n)))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Les copies que les logiciels de synchro créent quand deux machines écrivent en même temps.
fn est_conflit(nom: &str, base: &str) -> bool {
    nom.strip_prefix(base).is_some_and(|r| r.starts_with(" (") || r.starts_with(".sync-conflict-"))
}

#[derive(Default)]
struct Scan {
    notes: BTreeMap<String, Vec<PathBuf>>,
    /// Une note au moins n'a pas pu être lue : une absence ne prouve rien.
    incomplet: bool,
}

fn parcourt(d: &Path, sauf: Option<&Path>, liens: &HashMap<String, String>, niveau: usize, s: &mut Scan) {
    let Ok(entrees) = std::fs::read_dir(d) else {
        s.incomplet = true;
        return;
    };
    let mut v = vec![];
    for e in entrees {
        match e {
            Ok(e) => v.push(e),
            Err(_) => s.incomplet = true,
        }
    }
    v.sort_by_key(|e| e.file_name());
    for e in v {
        let (chemin, nom) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
        let Ok(t) = e.file_type() else {
            s.incomplet = true;
            continue;
        };
        if nom.starts_with('.') || sauf == Some(chemin.as_path()) {
            continue;
        }
        if t.is_dir() {
            if niveau < PROFONDEUR_MAX {
                parcourt(&chemin, sauf, liens, niveau + 1, s);
            } else {
                s.incomplet = true;
            }
        } else if nom.ends_with(".md.nextcloud") {
            // présente sur le serveur, pas encore téléchargée
            s.incomplet = true;
        } else if nom.ends_with(".md") {
            let mut o = vec![];
            if std::fs::File::open(&chemin).and_then(|f| f.take(ENTETE).read_to_end(&mut o)).is_err() {
                s.incomplet = true;
                continue;
            }
            let p = note::proprietes(&String::from_utf8_lossy(&o)).0;
            let id = p.get("oto-id").filter(|i| !i.is_empty()).or_else(|| p.get("url").and_then(|u| liens.get(u)));
            if let Some(id) = id {
                s.notes.entry(id.clone()).or_default().push(chemin);
            }
        }
    }
}

/// Déplace sans jamais écraser.
fn deplace(f: &Path, vers: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(vers)?;
    let base = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut n = 1;
    loop {
        let c = vers.join(if n == 1 { format!("{base}.md") } else { format!("{base} {n}.md") });
        if !c.exists() {
            return std::fs::rename(f, &c).map(|_| c);
        }
        n += 1;
    }
}

/// Ce qu'une note dit de son article, pour une machine qui ne l'a jamais reçu.
fn fiche(id: &str, chemin: &Path, flux: &[Flux]) -> Option<Fiche> {
    let mut o = vec![];
    std::fs::File::open(chemin).ok()?.take(NOTE_MAX).read_to_end(&mut o).ok()?;
    let t = String::from_utf8_lossy(&o);
    let (p, corps) = note::proprietes(&t);
    let connu = flux.iter().find(|f| id.strip_prefix(f.url.as_str()).is_some_and(|r| r.starts_with('|')));
    let nom = || chemin.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let date = p.get("date").and_then(|d| NaiveDate::parse_from_str(d.get(..10)?, "%Y-%m-%d").ok());
    let date = date.and_then(|d| Local.from_local_datetime(&d.and_hms_opt(12, 0, 0)?).earliest());
    let lien = p.get("url").filter(|u| u.starts_with("http")).cloned();
    let html = note::vers_html(corps);
    Some(Fiche {
        flux: connu.map_or_else(|| id.split('|').next().unwrap_or("").into(), |f| f.url.clone()),
        source: p.get("source").cloned().or_else(|| connu.map(|f| f.titre.clone())).unwrap_or_default(),
        titre: p.get("title").filter(|t| !t.is_empty()).cloned().unwrap_or_else(nom),
        image: crate::texte::premiere_image(&html, lien.as_deref()),
        lien,
        date: date.map_or_else(modele::maintenant, |d| d.timestamp()),
        html: Some(html),
    })
}

fn reunit(tous: &mut BTreeMap<String, i64>, autres: BTreeMap<String, i64>) {
    for (id, t) in autres {
        tous.entry(id).and_modify(|x| *x = (*x).max(t)).or_insert(t);
    }
}

/// Lit le dossier, réunit avec l'état d'ici, et n'écrit que ce qui change.
pub fn synchronise(d: &Demande) -> Result<Bilan, String> {
    let racine = &d.lieu.chemin;
    if !racine.is_dir() {
        return Err("Le dossier Oto Reader est introuvable. Rien n’a été retiré.".into());
    }
    let (cache, f_flux) = (racine.join(CACHE), racine.join(FLUX));
    let mien = format!("lus-{}", d.lieu.marque);
    let f_lus = cache.join(format!("{mien}.json"));
    // déjà relié, mais nos fichiers n'y sont plus : dossier vidé, ou pas encore téléchargé
    if d.base.is_some() && !(f_flux.is_file() && f_lus.is_file()) {
        return Err("Le dossier Oto Reader est incomplet. Rien n’a été retiré. S’il le reste, choisis-le de nouveau.".into());
    }

    let ecrit = |_| "Impossible d’écrire dans le dossier Oto Reader. Nouvel essai plus tard.".to_string();
    let brut = std::fs::read(&f_flux).ok();
    let liste = lit_liste(&f_flux)?;
    let (plus_tard, archives) = noms();
    let plus_tard = liste.as_ref().map_or(plus_tard.into(), |l| nom_sur(&l.plus_tard, plus_tard));
    let archives = liste.as_ref().map_or(archives.into(), |l| nom_sur(&l.archives, archives));
    let (d_notes, d_archives) = (racine.join(&plus_tard), racine.join(&archives));

    let mut distant = Abonnements::default();
    if let Some(l) = &liste {
        distant.flux = l.flux.clone();
        distant.supprimes = l.supprimes.clone();
    }
    // copies en conflit : réunies, puis effacées une fois le résultat écrit
    let mut conflits = vec![];
    for f in json(racine, |n| est_conflit(n, "flux")) {
        if let Ok(Some(l)) = lit_liste(&f) {
            let autre = Abonnements { flux: l.flux, supprimes: l.supprimes, ..Default::default() };
            distant = fusion::fusionne(&autre, &distant, d.base);
            conflits.push(f);
        }
    }
    let mut ancien = None;
    for f in json(&cache, |n| n.starts_with("lus-")) {
        // un fichier illisible ne bloque pas : au pire, des articles restent non lus
        let Some(l) = std::fs::read(&f).ok().and_then(|o| serde_json::from_slice::<Lus>(&o).ok()) else { continue };
        if f == f_lus {
            ancien = Some(l.clone());
        } else if f.file_name().and_then(|n| n.to_str()).is_some_and(|n| est_conflit(n, &mien)) {
            conflits.push(f);
        }
        reunit(&mut distant.lus, l.lus);
        reunit(&mut distant.non_lus, l.non_lus);
        reunit(&mut distant.retires, l.retires);
    }

    let scanne = || {
        let mut s = Scan::default();
        parcourt(racine, Some(&d_archives), d.liens, 0, &mut s);
        s
    };
    let mut scan = scanne();
    let manque = |s: &Scan| d.base.is_some_and(|b| b.sauvegardes.iter().any(|id| !s.notes.contains_key(id)));
    if manque(&scan) && !d.presse {
        // un éditeur ou une synchro remplace parfois un fichier en l'effaçant d'abord
        std::thread::sleep(Duration::from_millis(1500));
        scan = scanne();
    }
    if manque(&scan) && !d_notes.is_dir() && scan.notes.is_empty() {
        return Err("Le dossier Oto Reader est incomplet. Rien n’a été retiré. S’il le reste, choisis-le de nouveau.".into());
    }
    distant.sauvegardes = scan.notes.keys().cloned().collect();
    // notes qui étaient là et n'y sont plus
    for id in d.base.iter().flat_map(|b| &b.sauvegardes).filter(|id| !scan.notes.contains_key(*id)) {
        if scan.incomplet || d.presse {
            distant.sauvegardes.insert(id.clone());
        } else {
            distant.retires.insert(id.clone(), modele::maintenant());
        }
    }

    let mut abonnements = fusion::fusionne(d.local, &distant, d.base);
    fusion::oublie(&mut abonnements, d.presents, modele::maintenant());

    // les notes d'abord : si la suite échoue, rien n'est perdu
    let mut attente = BTreeSet::new();
    let mut rangees: Option<Scan> = None;
    for id in abonnements.sauvegardes.difference(&distant.sauvegardes) {
        let r = rangees.get_or_insert_with(|| {
            let mut s = Scan::default();
            if d_archives.is_dir() {
                parcourt(&d_archives, None, &HashMap::new(), 0, &mut s);
            }
            s
        });
        // gardé de nouveau : sa note revient, avec ses annotations
        if let Some(f) = r.notes.get(id).and_then(|v| v.last()) {
            deplace(f, &d_notes).map_err(ecrit)?;
            continue;
        }
        let Some((a, fini)) = d.articles.iter().find(|(a, _)| a.id == *id) else {
            attente.insert(id.clone());
            continue;
        };
        let b = (d.blocs)(a);
        if a.complet.is_none() && !fini && crate::complet::est_extrait(&b) {
            attente.insert(id.clone());
            continue;
        }
        std::fs::create_dir_all(&d_notes).map_err(ecrit)?;
        note::garde(&d_notes, a, &b).map_err(ecrit)?;
    }
    for (_, chemins) in scan.notes.iter().filter(|(id, _)| !abonnements.sauvegardes.contains(*id)) {
        for f in chemins {
            deplace(f, &d_archives).map_err(ecrit)?;
        }
    }
    // le texte complet remplace l'extrait, sauf dans une note modifiée depuis
    for (a, _) in d.articles.iter().filter(|(a, _)| a.complet.is_some() && d.refaire.contains(&a.id)) {
        let extrait = Article { complet: None, ..a.clone() };
        let avant = note::texte(&extrait, &(d.blocs)(&extrait));
        for f in scan.notes.get(&a.id).into_iter().flatten() {
            if std::fs::read(f).is_ok_and(|o| o == avant.as_bytes()) {
                modele::ecrit_octets(f, note::texte(a, &(d.blocs)(a)).as_bytes()).map_err(ecrit)?;
            }
        }
    }

    let neuve = Liste { format: FORMAT, plus_tard, archives, flux: abonnements.flux.clone(), supprimes: abonnements.supprimes.clone() };
    if liste.as_ref() != Some(&neuve) {
        if std::fs::read(&f_flux).ok() != brut {
            return Err("Le fichier flux.json vient de changer. Nouvel essai plus tard.".into());
        }
        let t = serde_json::to_vec_pretty(&neuve).map_err(|e| e.to_string())?;
        modele::ecrit_octets(&f_flux, &t).map_err(ecrit)?;
    }
    let lus = Lus { format: FORMAT, lus: abonnements.lus.clone(), non_lus: abonnements.non_lus.clone(), retires: abonnements.retires.clone() };
    if ancien.as_ref() != Some(&lus) {
        modele::ecrit(&f_lus, &lus).map_err(ecrit)?;
    }
    for f in conflits {
        let _ = std::fs::remove_file(f);
    }

    let manquants = scan.notes.iter().filter(|(id, _)| abonnements.sauvegardes.contains(*id) && !d.presents.contains(*id));
    let fiches = manquants.filter_map(|(id, v)| Some((id.clone(), fiche(id, v.first()?, &abonnements.flux)?))).collect();
    Ok(Bilan { abonnements, fiches, attente })
}

/// La phrase des réglages quand aucun dossier n'est choisi.
pub fn invite() -> &'static str {
    tr("Tes flux dans un fichier, tes articles à lire plus tard en notes Markdown. Place-le dans Nextcloud ou Syncthing pour le retrouver sur toutes tes machines.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texte;

    fn racine(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oto-dossier-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn article(n: &str) -> Article {
        let long = format!("<p>{}</p>", format!("Texte {n} assez long pour être un article entier. ").repeat(60));
        Article { id: format!("https://ex.fr/f|{n}"), flux: "https://ex.fr/f".into(), source: "Ex".into(), titre: format!("Titre {n}"), lien: Some(format!("https://ex.fr/{n}")), date: 1_797_760_800, html: long, complet: None, image: None }
    }

    /// Une machine et son état, comme la fenêtre les tient.
    struct Machine {
        lieu: Lieu,
        abos: Abonnements,
        commun: Option<Abonnements>,
        articles: Vec<Article>,
        attente: BTreeSet<String>,
        fini: bool,
        refaire: HashSet<String>,
    }

    impl Machine {
        fn neuve(d: &Path, nom: &str) -> Self {
            let flux = vec![Flux { url: "https://ex.fr/f".into(), titre: "Ex".into(), ajoute: 1, dossier: None }];
            Self { lieu: Lieu { chemin: d.into(), marque: nom.into() }, abos: Abonnements { flux, ..Default::default() }, commun: None, articles: vec![], attente: BTreeSet::new(), fini: false, refaire: HashSet::new() }
        }
        fn garde(&mut self, n: &str) -> String {
            let a = article(n);
            let id = a.id.clone();
            self.abos.garde(id.clone());
            if !self.articles.iter().any(|x| x.id == id) {
                self.articles.push(a);
            }
            id
        }
        fn synchro(&mut self) -> Result<(), String> {
            let presents = self.articles.iter().map(|a| a.id.clone()).collect();
            let articles: Vec<_> = self.articles.iter().map(|a| (a.clone(), self.fini)).collect();
            let liens = self.articles.iter().filter_map(|a| Some((a.lien.clone()?, a.id.clone()))).collect();
            let blocs = |a: &Article| texte::blocs(a.complet.as_ref().unwrap_or(&a.html), a.lien.as_deref());
            let b = synchronise(&Demande { lieu: &self.lieu, local: &self.abos, base: self.commun.as_ref(), presents: &presents, articles: &articles, refaire: &self.refaire, liens: &liens, blocs: &blocs, presse: false })?;
            self.articles.extend(b.fiches.iter().map(|(id, f)| f.article(id)));
            self.abos = b.abonnements.clone();
            let mut c = b.abonnements;
            c.sauvegardes.retain(|id| !b.attente.contains(id));
            self.commun = Some(c);
            self.attente = b.attente;
            Ok(())
        }
    }

    fn note_de(d: &Path, n: &str) -> PathBuf {
        d.join("À lire plus tard").join(format!("Titre {n}.md"))
    }

    #[test]
    fn deux_machines() {
        let d = racine("deux");
        let (mut a, mut b) = (Machine::neuve(&d, "a"), Machine::neuve(&d, "b"));
        let un = a.garde("1");
        a.abos.marque_lu("x");
        a.synchro().unwrap();
        assert!(note_de(&d, "1").is_file());
        // b reçoit l'article et son texte, sans l'avoir jamais téléchargé
        b.garde("2");
        b.synchro().unwrap();
        a.synchro().unwrap();
        assert_eq!(a.abos, b.abos);
        assert!(b.abos.lus.contains_key("x") && a.abos.sauvegardes.len() == 2);
        let recu = b.articles.iter().find(|x| x.id == un).unwrap();
        assert_eq!((recu.titre.as_str(), recu.source.as_str(), recu.flux.as_str()), ("Titre 1", "Ex", "https://ex.fr/f"));
        assert!(recu.html.contains("Texte 1 assez long") && recu.complet.is_some());
        // plus rien à changer : aucun fichier n'est réécrit
        let quand = |f: &Path| std::fs::metadata(f).unwrap().modified().unwrap();
        let avant = (quand(&d.join(FLUX)), quand(&d.join(".oto/lus-a.json")));
        a.synchro().unwrap();
        assert_eq!(avant, (quand(&d.join(FLUX)), quand(&d.join(".oto/lus-a.json"))));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn retirer_archive_et_garder_ramene() {
        let d = racine("archive");
        let (mut a, mut b) = (Machine::neuve(&d, "a"), Machine::neuve(&d, "b"));
        let un = a.garde("1");
        a.synchro().unwrap();
        b.synchro().unwrap();
        let f = note_de(&d, "1");
        std::fs::write(&f, std::fs::read_to_string(&f).unwrap() + "\nma remarque\n").unwrap();
        b.abos.retire(&un);
        b.synchro().unwrap();
        assert!(!f.exists() && d.join("Archives/Titre 1.md").is_file());
        a.synchro().unwrap();
        assert!(a.abos.sauvegardes.is_empty());
        a.abos.garde(un.clone());
        a.synchro().unwrap();
        b.synchro().unwrap();
        assert!(std::fs::read_to_string(&f).unwrap().contains("ma remarque"));
        assert!(b.abos.sauvegardes.contains(&un) && a.abos.sauvegardes.contains(&un));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn note_effacee_renommee_ou_deplacee() {
        let d = racine("efface");
        let mut a = Machine::neuve(&d, "a");
        let (un, deux) = (a.garde("1"), a.garde("2"));
        a.synchro().unwrap();
        // rangée ailleurs sous un autre nom, propriétés réécrites par Obsidian
        std::fs::create_dir_all(d.join("Rust")).unwrap();
        let t = std::fs::read_to_string(note_de(&d, "2")).unwrap().replace('"', "").replace('\n', "\r\n");
        std::fs::write(d.join("Rust/Autre nom.md"), t).unwrap();
        std::fs::remove_file(note_de(&d, "2")).unwrap();
        std::fs::remove_file(note_de(&d, "1")).unwrap();
        a.synchro().unwrap();
        assert!(!a.abos.sauvegardes.contains(&un) && a.abos.sauvegardes.contains(&deux));
        assert!(!note_de(&d, "1").exists() && !note_de(&d, "2").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn dossier_vide_ou_absent_ne_retire_rien() {
        let d = racine("absent");
        let mut a = Machine::neuve(&d, "a");
        a.garde("1");
        a.synchro().unwrap();
        // notes pas encore téléchargées
        std::fs::rename(note_de(&d, "1"), d.join("À lire plus tard/Titre 1.md.nextcloud")).unwrap();
        a.synchro().unwrap();
        assert_eq!(a.abos.sauvegardes.len(), 1);
        std::fs::remove_dir_all(d.join("À lire plus tard")).unwrap();
        assert!(a.synchro().is_err());
        std::fs::remove_file(d.join(FLUX)).unwrap();
        assert!(a.synchro().is_err() && !d.join(FLUX).exists());
        std::fs::remove_dir_all(&d).unwrap();
        assert!(a.synchro().is_err() && !d.exists());
        assert_eq!((a.abos.sauvegardes.len(), a.abos.flux.len()), (1, 1));
        // choisi de nouveau : tout est réécrit
        std::fs::create_dir_all(&d).unwrap();
        a.commun = None;
        a.synchro().unwrap();
        assert!(note_de(&d, "1").is_file() && d.join(FLUX).is_file());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn conflits_reunis_et_fichier_abime_garde() {
        let d = racine("conflit");
        let mut a = Machine::neuve(&d, "a");
        a.synchro().unwrap();
        let mut l = lit_liste(&d.join(FLUX)).unwrap().unwrap();
        l.flux.push(Flux { url: "https://b.fr/f".into(), titre: "B".into(), ajoute: 9, dossier: Some("Tech".into()) });
        let copie = d.join("flux (conflicted copy 2026-12-28 120000).json");
        std::fs::write(&copie, serde_json::to_vec(&l).unwrap()).unwrap();
        // un fichier de l'utilisateur au nom voisin n'est pas touché
        std::fs::write(d.join("flux-perso.json"), "{}").unwrap();
        a.synchro().unwrap();
        assert!(a.abos.contient("https://b.fr/f") && !copie.exists() && d.join("flux-perso.json").exists());
        std::fs::write(d.join(FLUX), "{cassé").unwrap();
        assert!(a.synchro().is_err());
        assert_eq!(std::fs::read_to_string(d.join(FLUX)).unwrap(), "{cassé");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn extrait_puis_texte_complet() {
        let d = racine("extrait");
        let mut a = Machine::neuve(&d, "a");
        let un = a.garde("1");
        a.articles[0].html = "<p>Court…</p>".into();
        a.synchro().unwrap();
        // en attente du texte : gardé, mais sans note
        assert!(a.attente.contains(&un) && a.abos.sauvegardes.contains(&un) && !note_de(&d, "1").exists());
        a.fini = true;
        a.synchro().unwrap();
        assert!(std::fs::read_to_string(note_de(&d, "1")).unwrap().contains("Court"));
        a.articles[0].complet = Some(article("1").html);
        a.refaire.insert(un);
        a.synchro().unwrap();
        assert!(std::fs::read_to_string(note_de(&d, "1")).unwrap().contains("Texte 1 assez long"));
        // une note annotée n'est plus remplacée
        std::fs::write(note_de(&d, "1"), "---\noto-id: \"https://ex.fr/f|1\"\n---\nà moi").unwrap();
        a.synchro().unwrap();
        assert!(std::fs::read_to_string(note_de(&d, "1")).unwrap().ends_with("à moi"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn choix_du_dossier() {
        let d = racine("choix");
        assert_eq!(prepare(&d).unwrap(), d);
        std::fs::create_dir_all(d.join(".obsidian")).unwrap();
        assert_eq!(prepare(&d).unwrap(), d);
        std::fs::write(d.join("journal.md"), "x").unwrap();
        assert_eq!(prepare(&d).unwrap(), d.join("Oto Reader"));
        assert_eq!(prepare(&d.join("Oto Reader")).unwrap(), d.join("Oto Reader"));
        assert_eq!(nom_sur("../ailleurs", "x"), "x");
        assert_eq!(nom_sur("C:\\", "x"), "x");
        assert_eq!(nom_sur("a\\b", "x"), "x");
        assert_eq!(nom_sur("Lire", "x"), "Lire");
        std::fs::remove_dir_all(d).unwrap();
    }
}
