# Spike 05 : intention `deps`

> Rapport rendu en texte par l'agent du spike (l'écriture du fichier lui a été refusée) et versé ici par l'orchestrateur, sans modification de fond.

Measures du 2026-12-10, VM Linux 4 cœurs, Node 22.23.5 (système) et 24.24.0 (Renovate), Go 1.24.7, cargo 1.97.0, Docker 29.9.3, réseau via proxy d'egress filtrant. Temps mesurés une seule fois (ordres de grandeur).

## 1. Question posée
L'intention `deps` s'orchestre-t-elle au-dessus de Renovate, Dependabot, ncu, cargo-outdated et osv-scanner, sans forge ni jeton ? Peut-on obtenir des « propositions de mise à jour » `{ecosystem, package, file, from, to, kind, group?, security?}` et un « plan » ? L'intention se coupe-t-elle en « détecter » (local) et « livrer » (forge) ?

## 2. Ce qui a été fait
- Fixture : `package.json` + `package-lock.json` (lodash 4.17.15, express 4.17.1, axios 0.21.1, minimist 1.2.5 ; dev typescript 4.9.5, prettier 2.8.8, vitest 0.34.6), `Cargo.toml` + `Cargo.lock` (serde =1.0.150, anyhow =1.0.60, regex =1.5.4), workflow GitHub Actions (`actions/checkout@v3.0.0`, `actions/setup-node@v3.0.0`), `renovate.json` (config:recommended + groupe `tooling` pour typescript et prettier).
- Renovate 45.25.3. Doc officielle plateforme « Local », page de 45.25.3, modifiée le 2026-12-09 : expérimentale, dry-run `lookup` par défaut, les autres `dryRun` retombent sure `lookup`, pas de presets `local>`. Commande : `node renovate.js --platform=local --report-type=file --report-path=out/renovate-report.json`, `LOG_FORMAT=json`, `LOG_LEVEL=debug`. 11,0 s, cache vide.
- Dependabot CLI v1.98.0 (`go install`, via proxy.golang.org) : `dependabot update <eco> example/deps-fixture --local . --proxy-cert /root/.ccr/ca-bundle.crt [--dep x…] -o …`. npm 50 s (7 paquets directs), cargo 173 s, github_actions échec en 13 s.
- ncu 23.1.1 `--jsonUpgraded` : 0,48 s (aussi `--target minor` et `--target patch`). cargo-outdated 0.19.0 (la 0.20.0 exige rustc 1.98) : compilation 690 s, puis `--format json --root-deps-only` 1,2 s. `cargo upgrade` non essayé.
- osv-scanner 2.7.1 (compilé via `go install`, 287 s) : `scan source --format json|sarif -L package-lock.json -L Cargo.lock`, 1,6 s.

## 3. Matrice de capacités (observé dans ce spike)
| Capacité | Renovate local | Dependabot CLI | ncu | cargo-outdated | osv-scanner |
|---|---|---|---|---|---|
| Détecter npm sans forge ni jeton | oui | oui (Docker requis) | oui | n/a | n/a |
| Détecter Cargo | oui | oui (lent) | non | oui | n/a |
| Détecter GitHub Actions | non (`skipReason: github-token-required`) | non (EOFError, github.com inaccessible ici) | non | non | non |
| Sortie machine | oui (rapport JSON, logs ndjson) | oui (ndjson, un `create_pull_request` par paquet) | oui | oui | oui (JSON, SARIF) |
| Plusieurs candidates par paquet | oui (express 4.22.3 et 5.3.0 ; axios 0.36.0 et 1.22.0) | non (la plus récente) | un run par `--target` | non | n/a |
| Type major/minor/patch fourni | oui (`updateType`) | non | non | non | n/a |
| Groupement | config oui ; dans le rapport local seulement via `branchName` (`groupName` null) | via `dependabot.yml` (non essayé), ignore `renovate.json` | non | non | non |
| Planification, automerge | config seulement, null dans le rapport local | côté service GitHub, non exposé par le CLI | non | non | non |
| Changelog | non (`changelogUrl` null) | corps de PR de 68 à 100 caractères, sans changelog | non | non | non |
| Info sécurité | non (`vulnerabilityFix` null) | non vérifié | non | non | oui (GHSA/RUSTSEC, plages affectées/corrigées) |
| Contenu des fichiers modifiés | non en local | oui (manifeste + lockfile régénéré) | non vérifié (`-u` non essayé) | non | non |
| Créer la PR | non en local | non (événement émis, rien créé) | non | non | non |
| Temps | 11 s | 50 s npm, 173 s cargo | 0,5 s | 1,2 s | 1,6 s |
| Prérequis | Node >= 24.22.3 | daemon Docker, images ghcr.io, CA du proxy | Node | binaire compilé, rustc récent | binaire Go, accès api.osv.dev |

## 4. Ce qui se normalise bien, ce qui perd de l'information
Bien normalisé : le cœur `{ecosystem, package, file, from, to, kind}`. Sure npm, les cibles de Renovate, ncu et Dependabot sont identiques (Renovate ajoute des candidates). `kind` se recalcule en semver : 0 désaccord avec `updateType` de Renovate sure 12 propositions. `security` = ids OSV dont `from` est affecté et `to` ne l'est plus (comparison semver maison, heuristique non validée hors npm et cargo) : 7 des 10 paquets directs en portent, par example lodash 4.17.15 → 4.18.1 corrige 5 avis, regex 1.5.4 → 1.13.2 corrige GHSA-m5pq-gvj9-9vr8 et RUSTSEC-2022-0013, anyhow corrige RUSTSEC-2026-0190.

Perdu ou non comparable :
- Groupement : propre à la config de chaque outil. Le rapport local de Renovate n'a pas `groupName`, seulement `branchName`. Le groupe `major-tooling` (typescript et prettier) est une déduction (branche partagée par plusieurs paquets), pas un fait de l'outil.
- Candidates multiples : une ligne par cible chez Renovate, une seule chez les autres. Le plan a besoin d'une règle de choix (ici une étape par `(paquet, to)` avec les outils d'accord).
- Divergence de cible : serde 1.0.230 (Renovate, cargo-outdated) contre 1.0.228 (Dependabot). Cause non établie, non investiguée.
- Planification, automerge, changelogs, labels, noms de branche et de PR : absents en local, ce sont des champs de forge.
- `newDigest` de Renovate pour npm est l'intégrité sha512, pas un digest d'image ou de commit. `kind: digest` n'a pas été exercé.
- GitHub Actions : aucune proposition obtenue (blocage réseau). Épinglage par digest et mise à jour d'actions non vérifiés.
- ncu et cargo-outdated ne donnent pas `file` : supposé (`package.json`, `Cargo.toml`). Seul Dependabot liste les fichiers modifiés.

## 5. Surprises et pièges
1. Renovate 45.25.3 exige Node ^24.22.3 ou ^26.13.1 (`engines`). Sure Node 22 : `RegExp.escape is not a function` au chargement. Résolu avec le paquet npm `node@24.24.0`. Un adaptateur doit contrôler la version de Node ou passer par un conteneur.
2. Renovate local : expérimental, `branches` vide dans le rapport, les mises à jour sont dans `packageFiles[manager][].deps[].updates`. Le format du rapport n'est pas documenté comme contrat (non vérifié).
3. Dependabot CLI sans jeton fonctionne, mais :
   - il faut un daemon Docker (démarré à la main puis arrêté) et des images ghcr.io (le pull a fonctionné) ;
   - sans `--proxy-cert`, son proxy interne rejette le certificate du proxy d'egress (`x509: certificate signed by unknown authority`) : la première tentative a tourné 400 s puis a été coupée ;
   - sans `--dep`, il vérifie les 163 paquets du lockfile, transitifs inclus, et n'a pas fini en 400 s ; avec `--dep` sure les 7 directs, 50 s ;
   - sans `dependabot.yml`, ni groupement ni planification ; `renovate.json` est ignoré ;
   - cargo : `EOFError` sure l'accès GitHub (branche, liens de changelog), mais les 3 événements PR sont émis ;
   - le format ndjson est interne au CLI, stabilité non vérifiée.
4. Les releases et dépôts GitHub (`google/osv-scanner`, `dependabot/cli`) sont refusés par le proxy de la session (403). Contournement : `go install` via proxy.golang.org. Un adaptateur doit prévoir plusieurs voies d'installation.
5. cargo-outdated n'est pas « rapide à installer » : 11,5 min de compilation avec `-j2`, et la dernière version exige un rustc plus récent que celui de la machine. À traiter comme dépendance optionnelle.
6. Pins exacts (`=1.0.150`) : cargo-outdated renvoie `compat: "---"`, ce qui est cohérent ; le `from` normalisé est sans le `=`.
7. osv-scanner sort avec le code 1 quand il trouve des vulnérabilités : l'adaptateur doit distinguer résultat et échec. Sorties volumineuses (JSON 560 Ko, SARIF 1,3 Mo, 175 paquets). 16 paquets vulnérables, dont des transitifs (qs, send, vite, esbuild…) sans proposition directe. `osv-scanner fix` non essayé.
8. Les versions « latest » sont cells du registre du 2026-12-10, pas des valeurs stables.

## 6. Effort estimé (estimation, non mesurée)
- Détecteurs simples (ncu, cargo-outdated, osv-scanner) : 1 à 2 jours chacun. Module commun `kind` semver + croisement OSV : 2 à 3 jours, advantage en multi-écosystèmes (ordres de version Maven, PyPI…).
- Renovate : 3 à 5 jours (Node ou conteneur, lecture du rapport, inférence des groupes, mapping des `skipReason`, config éphémère).
- Dependabot CLI : 4 à 6 jours (Docker, images, `--proxy-cert`, `--dep`, ndjson, mapping de `dependabot.yml`, timeouts).
- Provider de forge « livrer » : non exercé, à estimer à part.

## 7. Réflexion détecter / livrer
Oui, l'intention se coupe en deux, et ce spike le soutient.
- Détecter (local, sans jeton, normalisable) produit des `UpdateProposal` et un `UpdatePlan`. Capacités à déclarer par adaptateur : écosystèmes couverts, candidates multiples, `kind` fourni ou recalculé, groupes (`config`, `inferred`, `none`), sécurité (`none`, `via_osv`, `native`), diff de lockfile (Dependabot seul ici), prérequis (docker, node >= 24, réseau registre), besoin de jeton par écosystème (github-actions pour Renovate). Un détecteur de sécurité (osv) se croise avec n'importe quel détecteur de versions.
- Livrer (forge) : branche, PR, groupement effectif, planification, automerge, changelogs, labels. Rien de cela n'existe en local. Le plan doit porter groupe, planification et automerge comme champs facultatifs, interprétés seulement par le provider de livraison. Le patch (contenu des fichiers modifiés) est la junction possible : Dependabot CLI le produit, Renovate local non.
- Capacités de livraison à déclarer : ouvre une PR, applique les groupes, planification, automerge, changelog, besoin de jeton. Pour Renovate et Dependabot comme services sure forge, elles relèvent de la doc officielle et sont NON VÉRIFIÉES ici (aucune forge dans ce spike).

## 8. Verdict
Réaliste sous conditions : la détection normalisée est faisable (champs communs concordants entre 4 outils, sécurité par croisement OSV), à condition que l'adaptateur gère les prérequis d'exécution (Node >= 24.22 pour Renovate 45, Docker pour Dependabot), traite groupement, planification et changelogs comme des champs facultatifs déclarés par capacité, et fasse de « livrer » un provider de forge distinct, non éprouvé ici (GitHub Actions et ouverture de PR non testés).
