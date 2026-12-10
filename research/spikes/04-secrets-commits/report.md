# Spike 04 : secrets, commit-msg, hooks

> Rapport rendu en texte par l'agent du spike (l'écriture du fichier lui a été refusée) et versé ici par l'orchestrateur, sans modification de fond.

Date : 2026-12-10. Machine : Linux x86_64, 4 cœurs partagés avec d'autres spikes. La charge mesurée va de 1 à 25 selon le moment, et est notée là où elle compte. Git 2.43.0, Go 1.24.7 (toolchain 1.26 téléchargé par le proxy Go), Node 22.23.5, Rust 1.97.0, Python 3.13.

## 1. Question posée
1. **secrets** : peut-on exposer une intention `secrets` (scope staged / diff / history, baseline, allowlist) derrière laquelle on branche gitleaks, trufflehog, betterleaks, detect-secrets et ripsecrets, avec une sortie normalisée (SARIF + format interne) ? Qu'est-ce qui se perd ?
2. **commit-msg** : commitlint, cocogitto, committed et gitlint rendent-ils le même verdict ? Peut-on traduire une configuration commune (types, scopes, longueurs) vers chacun ? Combien coûterait notre propre vérificateur ?
3. **hooks** : lefthook, pre-commit, husky et « notre dispatcher » peuvent-ils être générés depuis un modèle neutre hook → workflow ? Coexistent-ils avec un hook existent ? Quel est leur coût à vide ? Contexte relu en lecture seule : DEC-0067, DEC-0068, DEC-0069 et `design/17`.

## 2. Ce qui a été fait

### Installation (`install-tools.sh`)
Les versions sont exactes. Les binaires Go affichent `dev` : la version est cell du tag construct.

| Outil | Version | Source |
|---|---|---|
| gitleaks | v8.30.1 (publiée 2026-02-21 d'après l'index du proxy Go) | `go install`, module `github.com/zricethezav/gitleaks/v8` (ancien chemin) |
| trufflehog | v3.100.1 (2026-11-20) | clone du tag + `go build` (`go install` impossible : directives `replace`) |
| betterleaks | v1.10.1 (2026-11-06). Une v2.0.0-rc.18 (2026-12-07) existe, non testée | `go install` |
| detect-secrets | 1.5.0 | PyPI |
| ripsecrets | 0.1.11 | crates.io |
| commitlint + config-conventional | 21.3.0 | npm |
| gitlint | 0.19.1 | PyPI |
| committed | 1.1.12 | crates.io |
| cocogitto (`cog`) | 7.0.0 | crates.io |
| lefthook | 2.3.2 (binaire natif npm). Une 1.13.6 a aussi été compilée, non mesurée | npm / `go install` |
| pre-commit | 4.7.0 | PyPI |
| husky | 9.1.7 | npm |

Un `npm i commitlint-format-json` a été refusé par le contrôle de permissions de la session, non contourné : la sortie machine de commitlint passe par son API Node.

### Fixtures et scripts
- `scripts/make-secrets-fixture.sh` génère `fixtures/repo`, un dépôt de 6 commits. Les secrets sont factices :
  - clé AWS d'example de la doc (`AKIAIOSFODNN7EXAMPLE` + secret d'example) et second clé AKIA inventée ;
  - faux jeton GitHub (`ghp_` + 36 caractères inventés) ;
  - clé PEM générée sure place par `openssl genrsa` ;
  - `.env` avec une clé Stripe d'example de la doc et une URL de base avec mot de passe inventé ;
  - faux jeton Slack.
- Placements :
  - jeton GitHub **dans l'historique seulement** (ajouté puis supprimé) ;
  - clé AWS **en staging seulement** ;
  - jeton Slack modifié mais non indexé ;
  - jeton GitHub encodé en base64 (cas difficile) et jeton coupé en deux (cas impossible) ;
  - appâts à faux positifs : `docs/lock.txt` (sha256, sha512, UUID) et `docs/placeholder.md` (`password = "changeme"`).
- `secrets-proto/` : `truth.py` (vérité terrain par mode) et `normalize.py` (natif → format interne + SARIF 2.1.0, sans jamais écrire le secret, seulement un hash sha256 tronqué).
- `scripts/run-secrets.py` : 4 modes × 5 outils, score contre la vérité, médiane de 5 exécutions.
- `scripts/test-ignores.sh` : baseline, ignore et allowlist.
- `scripts/scale-timing.sh` : temps sure `/home/user/codebase` en lecture seule (307 commits, 3 093 fichiers, 82 Mo, aucun résultat conservé).
- `scripts/make-commit-corpus.py` : 32 messages (12 valides, 20 invalides).
- `commit-proto/` :
  - `commit-rules.toml` (modèle neutre) et `translate.py` (traduction vers chaque outil, `LOSSES.txt` pour les pertes) ;
  - `cc.rs` (prototype de vérificateur) ;
  - `tools/diff-fuzz.mjs` (test différentiel contre commitlint sure 940 messages) ;
  - `tools/commitlint-json.mjs`.
- `scripts/run-commit-corpus.py` produit la matrice des verdicts.
- `hooks-proto/` : `hooks-model.toml`, `gen.py` (modèle neutre → lefthook, pre-commit, husky, dispatchers) et `dispatcher-install.sh` (modes refuse / chain / force).
- `scripts/hooks-coexist.sh`, `hooks-equivalence.sh` et `hooks-timing.py`.
- Sorties dans `out/secrets/`, `out/commit/` et `out/hooks/`.

## 3. Matrices de capacités

### 3.1 secrets
TP = vrais secrets de la fixture retrouvés dans le mode demandé, comptés par fichier:ligne. Temps = médiane de 5 appels, démarrage inclus, charge de 1 à 2.

| Capacité | gitleaks | betterleaks | trufflehog | detect-secrets | ripsecrets |
|---|---|---|---|---|---|
| Répertoire | oui | oui | oui (exclure `.git`, sinon il lit les objects git) | oui | oui |
| Historique | oui | oui | oui (inclut le pseudo-commit `Staged`) | non | non |
| Staged (contenu de l'index) | oui (`git --staged`) | oui | particle : `git file://. --since-commit HEAD` ne rend que le staging, par détournement d'option | particle : lit le working tree, pas l'index (déduit, staging particle non testé) | particle : idem |
| Plage de commits | oui (`--log-opts=BASE..HEAD`) | oui | oui (`--since-commit BASE`), mais ajoute `Staged` à filtrer | non | non |
| JSON natif | oui | oui | oui (JSON lignes) | oui (format baseline) | non (texte) |
| SARIF natif | oui | oui | oui | non | non |
| Redaction | oui (`--redact`) | oui | non : `Raw` en clair dans le JSON ; le SARIF n'a pas le secret | hash sha1 seulement | non : imprime la ligne |
| Baseline | oui (`-b`) | oui | non | oui (`.secrets.baseline`) | non |
| Ignore par empreinte | oui (`.gitleaksignore`) | oui (`.betterleaksignore` ou `.gitleaksignore`) | non | via la baseline | non vérifié |
| Allowlist de config | oui (`[[allowlists]]`) | oui (+ filtres Expr) | particle (`-x` regex de chemins, `--exclude-detectors`) | particle (`--exclude-files/-lines/-secrets`) | particle (`.secretsignore`, non testé) |
| Inline | `gitleaks:allow` | idem + `betterleaks:allow` | `trufflehog:ignore` | `pragma: allowlist secret` | non vérifié |
| Désactiver l'inline | oui (`--ignore-gitleaks-allow`) | oui | oui (`--no-ignore-tag`) | non vérifié | non vérifié |
| Réseau | non | validation opt-in (`--validation`) | **vérification en ligne par défaut** : `--no-verification` obligatoire | plugins de vérification : non vérifié | non |
| Code de sortie si trouvé | 1 | 1 | **0** sauf `--fail` (183) | 0 pour `scan`, 123 pour le hook | 1 |
| Config du dépôt auto-chargée | **oui** (`.gitleaks.toml`) | non (`--unsafe-auto-load-config`) | n/a | n/a | `.secretsignore` |
| Licence (lue) | MIT | MIT | **AGPL-3.0** | non lue | non lue |

Qualité sure la fixture. Les vrais secrets du mode sont : dir 6, history 5, staged 1, range 4.

| Mode | gitleaks | betterleaks | trufflehog | detect-secrets | ripsecrets |
|---|---|---|---|---|---|
| dir | 5/6 (manque l'URL de base) | 6/6 | 5/6 (manque Slack) | 4/6 (manque Stripe et la clé AKIA non-EXAMPLE), **3 faux positifs** (2 hachages de `lock.txt`, `placeholder.md`) | 2/6 |
| history | 4/5 | 5/5 | 5/5 | non | non |
| staged | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 |
| range | 3/4 | 4/4 | 4/4 (après filtrage de `Staged`) | non | non |
| Temps (fixture) | 38 à 41 ms | 85 à 221 ms | 0,96 à 1,03 s | 1,5 s | 69 à 79 ms |

Sure l'ancien dépôt (3 passes, charge ≈ 1,4) :

| Mode | gitleaks | betterleaks | trufflehog | detect-secrets | ripsecrets |
|---|---|---|---|---|---|
| historique | 12,8 à 17,3 s, 0 résultat | 1,8 à 2,6 s, 275 résultats (262 `generic-api-key`, 13 `generic-credential-uri`, surtout dans `tests/`, non triés) | 4,6 à 4,8 s | non | non |
| répertoire | 2,3 à 3,9 s | 0,32 à 0,66 s | 1,5 à 1,7 s | 16,1 s (1 passe) | 1,3 à 1,7 s |

### 3.2 commit-msg
Corpus de 32 messages, verdict attendu d'après le modèle neutre.

| Capacité | commitlint | cocogitto | committed | gitlint | prototype `cc.rs` |
|---|---|---|---|---|---|
| Verdicts conformes (sure 32) | 31 (rate `feat(): x`) | **21** | **23** | 32 (via une regex de titre) | 32 (écrit en voyant le corpus) |
| Fichier / stdin | oui | oui (`--file`) | oui | oui | oui |
| Plage | oui (`--from/--to`) | oui (`cog check`) | oui | oui (`--commits`) | non écrit |
| Sortie machine | non native (API Node utilisée) | non | **oui** (`--format json`) | non listée dans `--help` | oui |
| Code de sortie | 1 | 1 | 1 | **nombre de violations** | 1 |
| Types | oui | oui (ajoutés aux types par défaut, vérifié avec `wip`) | oui | oui | oui |
| Scopes | oui | non | oui | via regex | oui |
| Longueur d'en-tête | oui | non | particle (description seule, tolérance : 72 et 73 passent, 78 échoue) | oui | oui |
| Longueur du corps | oui | non | particle (101 passe, 105 échoue) | oui | oui |
| Casse du sujet | oui | non | non (`feat: Add parser` passe) | via regex | oui |
| Type en majuscules refusé | oui | non | non | oui | oui |
| Escape après `:` | oui | oui | non (`feat:add` passe) | oui | oui |
| Ligne vide avant le corps | oui seulement si on relève la règle (avertissement dans config-conventional, exit 0) | non | oui | oui | oui |
| Multi-scope | oui | oui | non (refusé) | via regex | oui |
| `Merge` / `fixup!` | ignorés par défaut | refusés en message nu | `fixup!` accepté, `Merge` refusé | `Merge` ignoré | ignorés |
| Temps par appel | 320 à 450 ms | ≈ 27 ms | ≈ 2 ms | ≈ 115 ms | ≈ 1,5 ms |

Seulement 18 messages sure 32 reçoivent le même verdict de tous les outils. Entre commitlint, gitlint et le prototype, 31 sure 32 sont identiques.

**Prototype `cc.rs`**
- Il fait **118 lignes** (106 hors commentaries et lignes vides), en Rust avec la seule std. La config est un sous-ensemble de TOML lu à la main (≈ 25 lignes). Avec les crates `toml` + `serde`, la logique retombe vers 90 lignes.
- Règles couvertes : grammaire de l'en-tête, types, scopes (y compris multi-scope et scope vide), sujet vide, point final, casse, longueurs, ligne vide, trim, messages ignorés.
- Biais : il a été écrit après avoir vu les résultats de commitlint sure le corpus.
- Contrôle indépendant : 940 messages combinatoires comparés à commitlint, **926 d'accord (98,5 %)**. Les 14 désaccords sont `feat():` (commitlint accept, `cc` refuse, la spec ne tranche pas) et `revert : …` (commitlint l'ignore).
- Non couvert : footers et trailers (`BREAKING CHANGE`), plage git, messages d'aide, rapport SARIF. C'est de l'intégration, pas de la grammaire.

### 3.3 hooks

| Capacité | lefthook 2.3.2 | pre-commit 4.7.0 | husky 9.1.7 | dispatcher (prototype) |
|---|---|---|---|---|
| Config générée depuis le modèle neutre | oui (`glob`, `{staged_files}`, `{1}`), validée | oui (hooks locaux `language: system`), `files` dérivé du glob par une transformation naïve, validée | particle : un sh par hook, liste via `git diff --cached`, pas de parallélisme | trivial : `sh` de 3 lignes qui appelle `codebase hook run <nom>` |
| Contenu lu | working tree | **stash** des modifications non indexées | working tree | snapshot de l'index (DEC-0067, non prototypé) |
| Hook préexistant | le **renomme en `.old` et ne l'exécute plus** (vérifié) | mode migration : exécute `.legacy` avant. `--overwrite` le **supprime** sans copie | **ignore** `.git/hooks` (`core.hooksPath=.husky/_`) | `refuse` par défaut ; `chain` l'exécute après ; `force` le sauvegarde (`.bak`) sans l'exécuter |
| `pre-push` : stdin | non testé | non testé | non testé | oui, vérifié : stdin lu une fois et rejoué (114 octets reçus) |
| Worktree lié | le hook partagé tourne ; sans config dans le worktree, **passe avec un message** | sans config : **échoue** (exit 1) | non testé | tourne |
| Première exécution | immédiate | **7,9 s** (clone + virtualenv, charge ≈ 6), puis 0,44 s. Avertissement « Stashed changes conflicted with hook auto-fixes… Rolling back » observé | immédiate | immédiate |
| Commit à vide, 2 hooks, 30 appels | **104,5 ms** (p95 124) | **346,7 ms** (p95 388) | **112,5 ms** (p95 124) | **97,6 ms** (p95 112), avec un exécutable Rust vide |
| Référence sans hook | 74,6 ms (p95 88) | | | |

Surcoût net sure la référence : lefthook ≈ +30 ms, husky ≈ +38 ms, dispatcher ≈ +23 ms, pre-commit ≈ +272 ms.

Limites de cette measure :
- elle porte sure deux hooks par commit ;
- lefthook a sauté le pas `pre-commit` (« no matching staged files », commit vide) ;
- le dispatcher appelle un binaire Rust vide, pas le vrai `codebase`, car l'ancien dépôt n'a pas pu être construct (son `rust-toolchain.toml` demande 1.93.0, téléchargement échoué).

## 4. Ce qui se normalise bien, ce qui perd de l'information

**secrets**
- Se normalise bien : règle, fichier, ligne, commit, un identifiant stable, sous la forme `{tool, rule, file, line, commit?, fingerprint, secret_hash?, severity}`.
- gitleaks et betterleaks : le SARIF natif n'a pas d'empreinte fichier/ligne, pas de `level`, et embarque 222 et 466 règles par fichier. L'empreinte `commit:fichier:règle:ligne` n'existe que dans le JSON, donc le JSON est la bonne source.
- trufflehog : le SARIF n'a ni commit ni extrait. Le JSON contient le secret en clair, donc l'adaptateur le lit en mémoire, le hache et ne le persiste jamais.
- detect-secrets : un enregistrement par couple (détecteur, ligne), donc 3 sorties pour une même ligne, pas de commit, un sha1 comme seul identifiant.
- ripsecrets : texte seul, une seule « règle », et il imprime la ligne du secret.
- Les fingerprints ne sont pas comparables d'un outil à l'autre. Baseline et waivers doivent être ceux du contrat. Seuls gitleaks → gitleaks et betterleaks → betterleaks ont été testés.

**commit-msg**
- Types, scopes, longueurs, point final, casse et ligne vide s'experiment une fois dans le modèle neutre.
- Ils se traduisent sans perte vers commitlint, et via une regex de titre vers gitlint.
- committed n'a pas la casse du sujet ni l'escape après `:`, et ses longueurs sont tolérantes. cog ne lit que les types. Les messages d'erreur de gitlint sont génériques.
- Le SARIF n'a pas de sens ici. Le format interne doit porter règle, texte et correctif.

**hooks**
- Se normalise bien : liste de pas, glob, fichiers staged, fichier de message. Le modèle neutre tient en 18 lignes de TOML.
- Se perd :
  - `scope = "staged"` n'a pas la même sémantique partout (working tree, stash, snapshot de l'index) ;
  - le traitement du hook préexistant est inverse d'un outil à l'autre ;
  - la coexistence ne se traduit pas, elle relève de l'installateur.

## 5. Surprises et pièges
1. **Incident `/dev/null`** (≈ 12:10 à 12:22) : le nœud a été supprimé, puis recréé comme fichier régulier. Symptômes :
   - `rustc ... No such file` pendant un `cargo install` ;
   - `gitleaks: open /dev/null` ;
   - `betterleaks: invalid gitfile format: /dev/null`.

   La cause n'est pas établie. L'agent a recréé le nœud et tout re-mesuré après. Une première hypothèse « betterleaks échoue si le dépôt a un remote » était un artefact de cet incident et est retirée.
2. **trufflehog vérifie par défaut contre les API réelles** : il enverrait les valeurs candidates. Tous les appels utilisent `--no-verification`. Il rend 0 même avec des résultats (sauf `--fail`, qui donne 183). Il est sous AGPL-3.0, que DEC-0033 refuse déjà.
3. **trufflehog `git` inclut un pseudo-commit `Staged`**, même en historique et en plage. Son mode `filesystem` lit les objects de `.git` si on ne les exclut pas, et produit des doublons.
4. **gitleaks charge seul `.gitleaks.toml` du dépôt scanné** : un dépôt ou une PR peut s'auto-exclure. Vérifié avec une allowlist sure `.env` : 5 fichiers avec résultats deviennent 4. Betterleaks exige `--unsafe-auto-load-config`. La config doit venir du contrat via `--config`.
5. **Baseline gitleaks/betterleaks** : la redaction doit être identique à la création et à l'usage.
   - Baseline en `--redact`, scan sans : 4 findings restent.
   - `--redact` des deux côtés : 0 reste.
   - Une baseline sans `--redact` contiendrait les secrets en clair.
6. gitleaks **ignore les clés AWS d'example de la doc** (seule la variante inventée sort). ripsecrets signale les deux.
7. gitleaks rate l'URL de base avec mot de passe. betterleaks (`generic-credential-uri`) et trufflehog (`Postgres`) la trouvent. gitleaks et betterleaks décodent le base64 du jeton GitHub. Aucun outil ne trouve le jeton coupé en deux.
8. **detect-secrets** :
   - faux négatif reproducible : si un fichier contient aussi la clé AWS secrète, la clé `AKIA…` n'est pas rapportée, alors que `--string` la signale (cause non vérifiée) ;
   - le jeton Slack inventé (avec majuscules) est vu comme base64 haute entropie ;
   - il met 16 s sure 3 093 fichiers ;
   - ses hachages `lock.txt` sont des faux positifs.
9. **YAML** : `run: true` est un booléen. lefthook exécutait `1` (`sh: 1: 1: not found`). Il faut citer les commands générées.
10. **commitlint** :
    - les règles de ligne vide sont des avertissements (exit 0) dans config-conventional ;
    - `-c` est `--color`, la config se passe par `-g` ;
    - pas de JSON natif.
11. **gitlint** : le code de sortie est le nombre de violations, et B5 (corps de 20 caractères minimum) refuse `Refs: #12` par défaut. **cog** et **committed** exigent un dépôt git même pour vérifier un message. cog accept `Feat:` et n'applique aucune longueur.
12. **Hooks** :
    - lefthook et husky désactivent silencieusement un hook préexistant ;
    - `pre-commit install --overwrite` le supprime ;
    - seul le mode migration de pre-commit le garde ;
    - pre-commit paie 7,9 s au premier lancement, et son stash peut annuler des corrections.
13. **betterleaks sure l'ancien dépôt** : 275 résultats contre 0 pour gitleaks, non triés. Il ne faut donc conclure ni sure la sensibilité ni sure le bruit. Au milieu de l'incident `/dev/null`, une exécution a échoué avec exit 1 sans sortie utile : ce code est le même que « secrets trouvés ». L'adaptateur doit distinguer les deux par le rapport et stderr.

## 6. Effort estimé pour un adaptateur de ce type
Estimations d'ingénieur, non mesurées.
- secrets / gitleaks : 1 à 2 jours.
- secrets / betterleaks : +0,5 jour (même CLI et mêmes formats ; à interdire : `--validation`).
- secrets / trufflehog : 2 jours, pour le pseudo-commit à filtrer, le secret en clair, la vérification réseau à neutraliser et l'absence de baseline. Hors défauts à cause de l'AGPL.
- secrets / detect-secrets et ripsecrets : 1 jour chacun, valeur faible.
- commit-msg / commitlint : 1 jour (API Node pour la sortie machine).
- commit-msg / gitlint : 1 jour.
- commit-msg / committed et cog : 0,5 jour chacun, capacités très partielles à déclarer.
- commit-msg natif : 2 à 4 jours (grammaire, règles, messages d'aide, plage git, tests différentiels).
- hooks / dispatcher : 2 à 3 jours (install, chain, force, uninstall, marqueur, stdin rejoué), hors snapshot de l'index.
- hooks / générateurs : lefthook 1 jour, pre-commit 1 à 2 jours (glob → regex), husky particle.

## 7. Verdicts
- **secrets : réaliste sous conditions.** Un adaptateur gitleaks (betterleaks avec le même CLI) couvre `staged | history | range | dir` avec JSON, redaction, baseline et allowlist. Conditions :
  - normaliser depuis le JSON et non le SARIF ;
  - faire porter baseline, waivers et allowlist par le contrat ;
  - imposer `--config` et `--redact` ;
  - refuser trufflehog dans les défauts.
- **commit-msg : réaliste sous conditions.** Les règles de Conventional Commits tiennent en ≈ 120 lignes (98,5 % d'accord avec commitlint sure 940 messages). Notre vérificateur coûte moins cher à maintainer qu'une traduction vers cocogitto (21/32) ou committed (23/32). commitlint reste un adaptateur valable, au prix de sa sortie machine non native.
- **hooks : réaliste sous conditions.** Le modèle neutre se génère sans perte vers lefthook et pre-commit, partiellement vers husky. Le dispatcher coûte ≈ +23 ms mesurés avec un binaire vide, contre +30 (lefthook), +38 (husky) et +272 (pre-commit). Conditions : `codebase hook run` doit démarrer vite (non mesuré) et `install` doit refuser ou chaîner un hook existent, car trois outils sure quatre en désactivent un en silence.

**Ce que l'intention `secrets` doit exposer**
- `scope: staged | diff (base..head) | history | tree`. Chaque motor déclare ceux qu'il sait faire :
  - gitleaks et betterleaks : les quatre ;
  - trufflehog : pas de staged propre ;
  - detect-secrets et ripsecrets : seulement `tree`.

  Staged signifie le contenu de l'index, pas le working tree.
- `baseline` : fichier de fingerprints de Codebase, avec propriétaire et expiration, jamais le fichier natif.
- `allowlist` : chemins, règles et fingerprints dans le contrat. Inline désactivé par défaut.
- `redact` toujours vrai, `network` toujours faux, `config` toujours explicite.
- Sortie : liste `{rule, file, line, commit?, fingerprint, severity}` + SARIF produit par Codebase, et code de sortie fixé par Codebase (trufflehog rend 0, les autres 1 même en cas d'erreur d'exécution).

**Non vérifié**
- licences de detect-secrets et ripsecrets (non lues) ;
- `.secretsignore` et inline de ripsecrets ;
- plugins de vérification réseau de detect-secrets ;
- staging particle (`git add -p`) pour les outils qui lisent le working tree ;
- baseline d'un motor rejouée par un autre ;
- betterleaks 2.0.0-rc ;
- conform ;
- temps du vrai `codebase hook run` ;
- cause de la disparition de `/dev/null`.
