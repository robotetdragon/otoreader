//! Téléchargement et lecture des flux, détection du flux d'un site.

use crate::modele::Brut;
use crate::texte;
use reqwest::blocking::Client;
use reqwest::Url;
use std::io::Read;
use std::time::{Duration, Instant};

const TAILLE_MAX: u64 = 15 * 1024 * 1024;
/// Temps laissé à un téléchargement entier : le délai du client ne vaut que pour chaque lecture.
const DUREE_MAX: Duration = Duration::from_secs(60);

pub struct Lu {
    pub titre: String,
    /// Racine du site, annoncée par le flux : « https://ex.fr/ ».
    pub site: Option<String>,
    pub articles: Vec<Brut>,
}

pub fn client() -> Result<Client, String> {
    Client::builder()
        .user_agent(concat!("DotReader/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Connexion impossible à préparer : {e}"))
}

pub struct Page {
    pub url: Url,
    /// Encodage annoncé par le serveur.
    pub charset: Option<String>,
    pub corps: Vec<u8>,
}

pub fn telecharge(c: &Client, url: &str) -> Result<Page, String> {
    demande(c, url, "application/rss+xml, application/atom+xml, application/feed+json, text/html;q=0.8, */*;q=0.5")
}

/// La page d'un article, en texte, avec son adresse finale.
pub fn page(c: &Client, url: &str) -> Result<(String, String), String> {
    let p = demande(c, url, "text/html, application/xhtml+xml;q=0.9, */*;q=0.5")?;
    Ok((p.url.to_string(), decode(&p.corps, p.charset.as_deref())))
}

/// Les octets d'une image, quel que soit son format.
pub fn image(c: &Client, url: &str) -> Option<Vec<u8>> {
    demande(c, url, "image/avif, image/webp, image/png, image/jpeg, image/gif, image/svg+xml, image/*;q=0.5").ok().map(|p| p.corps)
}

/// Encodage du serveur, sinon celui annoncé dans la page, sinon UTF-8.
pub fn decode(corps: &[u8], charset: Option<&str>) -> String {
    let debut = String::from_utf8_lossy(&corps[..corps.len().min(2048)]).to_lowercase();
    let dans_la_page = debut.split_once("charset=").map(|(_, s)| {
        s.trim_start_matches(['"', '\'']).chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect::<String>()
    });
    let e = charset.map(str::to_string).or(dans_la_page).and_then(|n| encoding_rs::Encoding::for_label(n.as_bytes()));
    e.unwrap_or(encoding_rs::UTF_8).decode(corps).0.into_owned()
}

fn demande(c: &Client, url: &str, accepte: &str) -> Result<Page, String> {
    let r = c
        .get(url)
        .header("Accept", accepte)
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                "Le site met trop de temps à répondre.".to_string()
            } else if e.is_connect() {
                "Site injoignable. Vérifie l’adresse et ta connexion.".to_string()
            } else {
                "Le téléchargement a échoué.".to_string()
            }
        })?;
    if !r.status().is_success() {
        return Err(format!("Le site répond par une erreur {}.", r.status().as_u16()));
    }
    let url = r.url().clone();
    let charset = r.headers().get("content-type").and_then(|v| v.to_str().ok()).and_then(|v| {
        let (_, s) = v.split_once("charset=")?;
        Some(s.split(';').next()?.trim().trim_matches('"').to_string())
    });
    let corps = lit_corps(r, Instant::now() + DUREE_MAX)?;
    Ok(Page { url, charset, corps })
}

/// Lit tout, sans dépasser la taille permise ni l'échéance, même si le site envoie au compte-gouttes.
fn lit_corps(mut r: impl Read, fin: Instant) -> Result<Vec<u8>, String> {
    let mut corps = vec![];
    let mut bloc = [0; 32 * 1024];
    loop {
        match r.read(&mut bloc) {
            Ok(0) => return Ok(corps),
            Ok(n) => corps.extend_from_slice(&bloc[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err("Le téléchargement s’est interrompu.".into()),
        }
        if corps.len() as u64 > TAILLE_MAX {
            return Err("Le fichier est trop gros.".into());
        }
        if Instant::now() > fin {
            return Err("Le site met trop de temps à répondre.".into());
        }
    }
}

pub fn analyse(corps: &[u8], base: &str) -> Option<Lu> {
    let f = feed_rs::parser::Builder::new().base_uri(Some(base)).build().parse(corps).ok()?;
    let articles = f
        .entries
        .into_iter()
        .map(|e| {
            let lien = e
                .links
                .iter()
                .find(|l| l.rel.as_deref().map_or(true, |r| r == "alternate"))
                .or(e.links.first())
                .map(|l| l.href.clone())
                .filter(|h| h.starts_with("http://") || h.starts_with("https://"));
            let image = illustration(&e.media);
            let mut html = e.content.and_then(|c| c.body).filter(|b| !b.trim().is_empty()).or(e.summary.map(|s| s.content)).unwrap_or_default();
            if let Some(i) = image.filter(|_| !html.contains("<img")) {
                html.insert_str(0, &texte::balise_image(&i));
            }
            let titre = e.title.map(|t| texte::ligne(&t.content)).filter(|t| !t.is_empty()).unwrap_or_else(|| crate::langue::tr("Sans titre").into());
            let image = texte::premiere_image(&html, lien.as_deref());
            Brut { id: e.id, image, titre, lien, date: e.published.or(e.updated).map(|d| d.timestamp()), html }
        })
        .collect();
    let titre = f.title.map(|t| texte::ligne(&t.content)).unwrap_or_default();
    let site = f.links.iter().filter(|l| l.rel.as_deref().map_or(true, |r| r == "alternate")).find_map(|l| racine(&l.href));
    Some(Lu { titre, site, articles })
}

/// L'image jointe à un article, quand le flux la donne à part du texte.
fn illustration(media: &[feed_rs::model::MediaObject]) -> Option<String> {
    let est_image = |u: &str, t: Option<String>| match t {
        Some(t) => t.starts_with("image"),
        None => {
            let u = u.to_lowercase();
            let u = u.split(['?', '#']).next().unwrap_or("");
            u.contains("/image") || [".jpg", ".jpeg", ".png", ".webp", ".gif", ".avif", ".svg"].iter().any(|x| u.ends_with(x))
        }
    };
    let grande = media.iter().flat_map(|m| &m.content).find_map(|c| {
        let u = c.url.as_ref()?.to_string();
        est_image(&u, c.content_type.as_ref().map(|t| t.to_string())).then_some(u)
    });
    let vignette = media.iter().flat_map(|m| &m.thumbnails).map(|t| t.image.uri.clone()).next();
    grande.or(vignette).filter(|u| u.starts_with("http"))
}

/// « https://ex.fr/blog/ » devient « https://ex.fr/ ».
pub fn racine(url: &str) -> Option<String> {
    let u = Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    Some(format!("{}/", u.origin().ascii_serialization()))
}

/// L'icône d'un site, ou `None` s'il n'en a pas. Erreur si le site est injoignable.
pub fn favicon(c: &Client, site: &str) -> Result<Option<Vec<u8>>, String> {
    let mut v = match page(c, site) {
        Ok((u, html)) => Url::parse(&u).map(|u| icones(&html, &u)).unwrap_or_default(),
        // la page est refusée, mais l'icône ne l'est pas forcément
        Err(e) if e.starts_with("Le site répond") => vec![],
        Err(e) => return Err(e),
    };
    v.truncate(3);
    v.extend(Url::parse(site).and_then(|u| u.join("/favicon.ico")));
    Ok(v.iter().filter_map(|u| image(c, u.as_str())).find(|o| crate::formats::favicon(o).is_some()))
}

/// Les icônes annoncées par une page, les plus nettes d'abord.
fn icones(html: &str, base: &Url) -> Vec<Url> {
    let doc = scraper::Html::parse_document(html);
    let sel = scraper::Selector::parse("link[rel][href]").expect("sélecteur constant");
    let mut v: Vec<(u8, Url)> = doc
        .select(&sel)
        .filter_map(|e| {
            let a = |n| e.value().attr(n).unwrap_or("").to_ascii_lowercase();
            let rel = a("rel");
            let est = |n: &str| rel.split_whitespace().any(|r| r == n);
            let pomme = est("apple-touch-icon") || est("apple-touch-icon-precomposed");
            if !(est("icon") || pomme) {
                return None;
            }
            let u = base.join(e.value().attr("href")?).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
            let cote: Option<u32> = a("sizes").split('x').next().and_then(|n| n.trim().parse().ok());
            let rang = match cote {
                Some(32..=256) if !pomme => 0,
                _ if u.path().ends_with(".svg") => 1,
                _ if pomme => 2,
                None => 3,
                Some(_) => 4,
            };
            Some((rang, u))
        })
        .collect();
    v.sort_by_key(|(r, _)| *r);
    v.into_iter().map(|(_, u)| u).collect()
}

/// Une panne du serveur qui passe souvent en réessayant : YouTube répond ainsi une fois sur deux.
fn passagere(erreur: &str) -> bool {
    ["500", "502", "503", "504"].iter().any(|n| erreur.ends_with(&format!("erreur {n}.")))
}

pub fn lit_flux(c: &Client, url: &str) -> Result<Lu, String> {
    let mut r = telecharge(c, url);
    for s in [1, 2, 3, 4] {
        if !r.as_ref().is_err_and(|e| passagere(e)) {
            break;
        }
        std::thread::sleep(Duration::from_secs(s));
        r = telecharge(c, url);
    }
    let p = r?;
    analyse(&p.corps, p.url.as_str()).ok_or_else(|| "Cette adresse ne contient pas de flux lisible.".into())
}

/// Complète ce que l'utilisateur a collé : « linuxfr.org » devient « https://linuxfr.org/ ».
pub fn normalise(saisie: &str) -> Result<Url, String> {
    let s = saisie.trim();
    let s = s.strip_prefix("feed:").map(|r| r.trim_start_matches("//")).unwrap_or(s);
    let complet = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let u = Url::parse(&complet).map_err(|_| "Cette adresse n’est pas valide.".to_string())?;
    let hote = u.host_str().unwrap_or("");
    if !matches!(u.scheme(), "http" | "https") || !(hote.contains('.') || hote == "localhost") {
        return Err("Colle une adresse complète, par exemple linuxfr.org.".into());
    }
    Ok(u)
}

/// Les flux annoncés dans l'en-tête d'une page, ceux des commentaires en dernier.
pub fn annonces(html: &str, base: &Url) -> Vec<Url> {
    let doc = scraper::Html::parse_document(html);
    let sel = scraper::Selector::parse("link[href][type]").expect("sélecteur constant");
    let mut v: Vec<(bool, Url)> = doc
        .select(&sel)
        .filter(|e| {
            let a = |n| e.value().attr(n).unwrap_or("").to_ascii_lowercase();
            let t = a("type");
            a("rel").split_whitespace().any(|r| r == "alternate") && (t.contains("rss") || t.contains("atom") || t.contains("feed+json"))
        })
        .filter_map(|e| {
            let u = base.join(e.value().attr("href")?).ok()?;
            let titre = e.value().attr("title").unwrap_or("").to_lowercase();
            let com = titre.contains("comment") || u.path().contains("comment");
            matches!(u.scheme(), "http" | "https").then_some((com, u))
        })
        .collect();
    v.sort_by_key(|(com, _)| *com);
    v.into_iter().map(|(_, u)| u).collect()
}

pub fn nomme(mut l: Lu, u: &Url) -> Lu {
    if l.titre.is_empty() {
        l.titre = u.host_str().unwrap_or("Flux").trim_start_matches("www.").to_string();
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corps_borne_en_taille_et_en_temps() {
        let plus_tard = Instant::now() + Duration::from_secs(60);
        assert_eq!(lit_corps(&b"bonjour"[..], plus_tard).unwrap(), b"bonjour");
        assert!(lit_corps(std::io::repeat(1), plus_tard).unwrap_err().contains("trop gros"));
        assert!(lit_corps(std::io::repeat(1), Instant::now()).unwrap_err().contains("trop de temps"));
    }

    #[test]
    fn adresses() {
        assert_eq!(normalise(" linuxfr.org ").unwrap().as_str(), "https://linuxfr.org/");
        assert_eq!(normalise("feed://ex.fr/rss").unwrap().as_str(), "https://ex.fr/rss");
        assert!(normalise("bonjour").is_err());
        assert!(normalise("file:///c:/x").is_err());
        assert!(normalise("").is_err());
    }

    #[test]
    fn encodages() {
        assert_eq!(decode("é".as_bytes(), None), "é");
        assert_eq!(decode(b"\xe9", Some("iso-8859-1")), "é");
        assert!(decode(b"<meta charset=\"windows-1252\">\xe9", None).ends_with('é'));
    }

    #[test]
    fn image_jointe() {
        let rss = r#"<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel><title>E</title><link>https://ex.fr</link><description/>
            <item><title>A</title><guid>1</guid><description>txt</description><media:thumbnail url="https://ex.fr/v.jpg"/><media:content url="https://ex.fr/g.jpg?a=1&amp;b=2" type="image/jpeg" medium="image"/></item>
            <item><title>B</title><guid>2</guid><description>&lt;img src="x.png"&gt;</description><enclosure url="https://ex.fr/e.jpg" type="image/jpeg" length="1"/></item>
            <item><title>C</title><guid>3</guid><description>son</description><enclosure url="https://ex.fr/e.mp3" type="audio/mpeg" length="1"/></item></channel></rss>"#;
        let l = analyse(rss.as_bytes(), "https://ex.fr/feed").unwrap();
        assert_eq!(l.articles[0].html, "<img src=\"https://ex.fr/g.jpg?a=1&amp;b=2\">txt");
        assert_eq!(l.articles[1].html, "<img src=\"x.png\">");
        assert_eq!(l.articles[2].html, "son");
    }

    #[test]
    fn icones_dans_la_page() {
        let h = r##"<head><link rel="mask-icon" href="/m.svg"><link rel="shortcut icon" href="/f.ico"><link rel="icon" sizes="16x16" href="/16.png">
            <link rel="apple-touch-icon" href="/a.png"><link rel="icon" href="data:image/png;base64,AA"><link rel="icon" sizes="32x32" href="//cdn.fr/32.png"><link rel="icon" sizes="any" href="s.svg"></head>"##;
        let v = icones(h, &Url::parse("https://ex.fr/").unwrap());
        let v: Vec<_> = v.iter().map(|u| u.as_str()).collect();
        assert_eq!(v, ["https://cdn.fr/32.png", "https://ex.fr/s.svg", "https://ex.fr/a.png", "https://ex.fr/f.ico", "https://ex.fr/16.png"]);
        assert_eq!(racine("http://ex.fr:81/blog/?a=1").as_deref(), Some("http://ex.fr:81/"));
        assert_eq!(racine("/blog"), None);
    }

    #[test]
    fn reessaie_les_pannes_du_serveur() {
        assert!(passagere("Le site répond par une erreur 503."));
        assert!(!passagere("Le site répond par une erreur 404."));
        assert!(!passagere("Site injoignable. Vérifie l’adresse et ta connexion."));
    }

    #[test]
    fn annonces_dans_la_page() {
        let h = r#"<head><link rel="alternate" type="application/rss+xml" title="Comments Feed" href="/comments/feed/">
            <link rel="alternate" type="application/rss+xml" title="Ex" href="/feed/"><link rel="stylesheet" type="text/css" href="a.css"></head>"#;
        let v = annonces(h, &Url::parse("https://ex.fr/blog/").unwrap());
        assert_eq!(v.iter().map(|u| u.as_str()).collect::<Vec<_>>(), ["https://ex.fr/feed/", "https://ex.fr/comments/feed/"]);
    }

    #[test]
    fn rss_et_atom() {
        let rss = r#"<rss version="2.0"><channel><title>Ex</title><link>https://ex.fr</link><description/>
            <item><title>A &amp;amp; B</title><link>https://ex.fr/1</link><guid>g1</guid><pubDate>Sat, 19 Dec 2026 12:37:00 +0000</pubDate><description>&lt;p&gt;Salut&lt;/p&gt;</description></item></channel></rss>"#;
        let l = analyse(rss.as_bytes(), "https://ex.fr/feed").unwrap();
        assert_eq!((l.titre.as_str(), l.articles.len()), ("Ex", 1));
        assert_eq!(l.site.as_deref(), Some("https://ex.fr/"));
        let a = &l.articles[0];
        assert_eq!((a.id.as_str(), a.titre.as_str(), a.lien.as_deref()), ("g1", "A & B", Some("https://ex.fr/1")));
        assert_eq!(a.date, Some(1797683820));
        assert!(a.html.contains("Salut"));
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>At</title><id>x</id><updated>2026-12-19T10:00:00Z</updated>
            <entry><id>e1</id><title>E</title><updated>2026-12-19T10:00:00Z</updated><link href="https://ex.fr/e"/><content type="html">&lt;p&gt;C&lt;/p&gt;</content></entry></feed>"#;
        assert_eq!(analyse(atom.as_bytes(), "https://ex.fr/a").unwrap().articles[0].lien.as_deref(), Some("https://ex.fr/e"));
        assert!(analyse(b"<html><body>non</body></html>", "https://ex.fr").is_none());
    }
}
