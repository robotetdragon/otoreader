---
title: Dossier Oto Reader
date: 2026-12-28
tags: [oto-reader, synchro, donnees, obsidian]
icon: LiFolderSync
sources: [src/dossier.rs, src/note.rs, src/app/liaison.rs]
---

# Dossier Oto Reader

Comme un coffre Obsidian : des fichiers ordinaires, dans un dossier au choix. Nextcloud, Syncthing ou un autre logiciel le porte d'une machine à l'autre. Il remplace les connexions de la [synchronisation](synchronisation.md), qui partiront à la version suivante.

```
Oto Reader/
├── flux.json              flux, noms, dossiers, ordre, suppressions datées
├── À lire plus tard/      une note Markdown par article
├── Archives/              notes des articles retirés de la liste
└── .oto/
    └── lus-<machine>.json articles lus, un fichier par machine
```

Le cache des articles, les images et les réglages restent dans le [dossier de données](architecture.md#fichiers-de-données) de chaque machine.

## Choisir le dossier

Réglages, « Dossier ». S'il contient déjà autre chose, un sous-dossier `Oto Reader` y est créé.

1. Une [copie de sécurité](copies-de-securite.md) est faite.
2. Ce qui est sur la machine et ce qui est dans le dossier sont réunis.
3. L'ancienne connexion est retirée de cette machine. Son fichier partagé reste en place.

Si le premier échange échoue, l'ancienne connexion est remise. Sur les autres machines, il suffit de choisir le même dossier.

Les noms des deux sous-dossiers suivent la langue de la première machine. Ils sont notés dans `flux.json` pour que les autres les reprennent.

## Les notes

Même contenu que l'[export en Markdown](export-markdown.md), avec une propriété `oto-id` qui relie la note à son article. Une note peut donc être renommée, annotée ou rangée dans un autre sous-dossier.

| Geste | Effet |
|---|---|
| Garder un article dans Oto Reader | La note est écrite dès que le texte complet est là |
| Le retirer | La note part dans `Archives`, annotations comprises |
| Le garder de nouveau | La note revient d'`Archives` |
| Effacer la note, ou la mettre dans `Archives` | L'article sort de la liste, sur toutes les machines |

Une note modifiée n'est jamais réécrite. Les annotations se lisent dans Obsidian : Oto Reader affiche l'article, pas la note.

Une machine qui n'a jamais reçu l'article reprend le texte de la note, même si le site l'a retiré.

> [!WARNING]
> `flux.json` et `oto-id` contiennent l'adresse du flux. Si elle porte une clé privée, elle y est en clair : à vérifier avant de partager une note.

## Quand

Au démarrage, 3 secondes après un changement, au retour dans l'appli, toutes les minutes, et à la fermeture. Rien n'est réécrit quand rien n'a changé.

## Ce qui protège les données

- **Un fichier de lus par machine** : il change sans arrêt, et deux machines qui écriraient le même créeraient des copies en conflit.
- **`flux.json` en conflit** : les copies de Nextcloud et de Syncthing sont réunies, puis effacées.
- **Dossier absent ou incomplet** : rien n'est retiré, rien n'est recréé, un message le dit. Le choisir de nouveau le remplit.
- **Note absente** : vérifiée une seconde fois après 1,5 seconde. Si une note du dossier est illisible ou pas encore téléchargée, aucune absence ne compte.
- **`flux.json` abîmé, ou d'une version plus récente** : jamais remplacé.

Les règles de réunion sont celles de la [synchronisation](synchronisation.md#règles-de-fusion).

## Limites

- Les images restent des liens vers le site.
- Pas encore essayé avec deux vraies machines reliées par Nextcloud.

Related: [Synchronisation](synchronisation.md), [Export en Markdown](export-markdown.md), [Architecture](architecture.md), [Décisions](decisions.md)
