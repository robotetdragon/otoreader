---
title: Microsoft Store
date: 2026-12-27
tags: [oto-reader, publication, signature]
icon: LiStore
sources: [src/systeme.rs, src/maj.rs, src/modele.rs, packaging/build-msix.ps1, packaging/msix/AppxManifest.xml, .github/workflows/fabrique.yml]
---

# Microsoft Store

État au 27 décembre 2026 : le code compile, ses tests passent et le paquet se construit sur GitHub, avec une identité provisoire. Il n'a **pas encore été installé ni ouvert**. Rien n'est publié.

Il reste à savoir si le nom « Oto Reader » est accepté.

## Pourquoi

Windows bloque Oto Reader, qui n'est pas signé. Dans le Store, Microsoft [signe lui-même les paquets MSIX](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements), gratuitement. Un MSI, lui, devrait déjà être signé.

Le Contrôle intelligent des applications [accepte une signature reconnue](https://learn.microsoft.com/en-us/windows/apps/develop/smart-app-control/overview). La version du Store devrait donc s'ouvrir ; à confirmer par un essai.

Le MSI et le zip de GitHub resteraient bloqués : seule la version du Store est signée.

## Le nom, à régler d'abord

> [!WARNING]
> Le Store vend déjà **[OtoReader](https://apps.microsoft.com/detail/9n3rz0ggtkhc)**, une liseuse de livres électroniques de l'éditeur Michael's Crossing.

Le [règlement du Store](https://learn.microsoft.com/en-us/windows/apps/publish/store-policies) (10.1.1) demande un nom unique et interdit celui d'une autre appli. « Oto Reader » n'en diffère que par une espace, pour une autre appli de lecture. Même si le nom était accepté, la confusion resterait.

Choix du 27 décembre : tenter quand même « Oto Reader ». S'il est refusé, prendre un autre nom, au moins dans le Store. La recherche n'a pas montré d'« Oto Player », mais un nom peut être réservé sans être visible. Seul Partner Center donne la réponse sûre.

## Ce qui change dans l'appli

| Sujet | Aujourd'hui | Dans le Store | À faire |
|---|---|---|---|
| Mise à jour | par GitHub | par le Store | Écrit : `systeme::dans_un_paquet` coupe `maj::possible()` et masque le réglage. Sans cela, l'appli proposerait le MSI |
| Version | 0.5.0 | le premier nombre [ne peut pas être 0](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements) | Écrit : 1.0.0 |
| Données `%APPDATA%\DotReader` | gardées à la désinstallation | nouveaux fichiers [dans un dossier privé](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes), **effacés à la désinstallation** | Prévenir l'utilisateur ; voir plus bas |
| Mots de passe | trousseau de Windows | sans changement attendu | À essayer |
| Google Drive | retour par `127.0.0.1` | sans changement attendu | À essayer |
| Droits administrateur | demandés | pas demandés | Rien |
| Linux | archive GitHub | sans changement | Rien |

### Les données

Au premier lancement, la version du Store devrait lire les flux de la version actuelle. Elle enregistrera ensuite dans son propre dossier. Les deux versions n'évolueraient donc plus ensemble.

À la désinstallation, les flux, les réglages et les copies de sécurité rangées à l'endroit par défaut seraient perdus. Restent la synchronisation, l'export OPML ou un dossier de copies choisi ailleurs, par exemple dans Documents.

Windows permet de garder le vrai dossier, mais avec une [autorisation spéciale](https://learn.microsoft.com/en-us/windows/msix/desktop/flexible-virtualization) que je déconseille pour une première demande.

## Ce que demande le Store

- **Un compte développeur**, [gratuit](https://learn.microsoft.com/en-us/windows/apps/publish/partner-center/open-a-developer-account), avec pièce d'identité et selfie. « Particulier » convient à un projet sans lien avec une activité professionnelle, « Entreprise » dans l'autre cas. On ne peut pas changer ensuite.
- **Une politique de confidentialité** en ligne, exigée pour ce type d'appli (10.5.1). Une base est prête dans le dossier voisin `signpath/`, à compléter.
- **Une justification** de l'autorisation `runFullTrust`, nécessaire à toute appli de bureau classique.
- **Une fiche** : description, captures, catégorie, classification par âge.

Oto Reader n'utilise pas de moteur de navigateur : il dessine lui-même les articles. La règle sur les navigateurs (10.2.1) ne semble donc pas le viser.

## Étapes

- [ ] **Par toi** : ouvrir le compte sur <https://storedeveloper.microsoft.com>, puis « New product », « MSIX or PWA app », taper « Oto Reader » et « Check availability ». La réservation dure trois mois.
- [x] Couper la mise à jour intégrée dans le paquet, passer en 1.0.0.
- [x] Créer les logos de 44, 50 et 150 pixels.
- [x] Écrire `packaging/build-msix.ps1` et l'ajouter à la fabrication GitHub. Le paquet, non signé, se télécharge dans la page de la fabrication, sous `microsoft-store`. Il n'est pas joint aux versions publiées.
- [x] Envoyer le code sur la branche `microsoft-store` et vérifier que la [fabrication](https://github.com/robotetdragon/otoreader/actions/runs/52126162068) est verte.
- [ ] Compléter le [manifeste](../packaging/msix/AppxManifest.xml) avec l'identité donnée par Partner Center.
- [ ] Passer le contrôle Windows App Certification Kit, puis essayer sur un PC où le Contrôle intelligent est actif.
- [ ] Publier la politique de confidentialité, remplir la fiche, envoyer.

## Texte pour `runFullTrust`

> This is a classic Win32 desktop RSS reader written in Rust and packaged as MSIX. It needs runFullTrust because it runs as a regular desktop process: it draws its own window with OpenGL, stores sync credentials in Windows Credential Manager, and saves exports to folders chosen by the user. It never requests administrator rights and installs no service or driver.

## Et Oto Player

Plus difficile : sa bibliothèque se charge dans l'Explorateur, ce que [MSIX n'accepte pas tel quel](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-prepare), et il dépend de yt-dlp. À étudier après Oto Reader.

Related: [Publication](publication.md), [Mise à jour en un clic](mise-a-jour.md), [Copies de sécurité](copies-de-securite.md)
