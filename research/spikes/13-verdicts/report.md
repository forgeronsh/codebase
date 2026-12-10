# Spike 13 : verdicts signés pour ne pas refaire une tâche en CI

> L'écriture du fichier a été refusée à l'agent du spike : il a rendu le rapport en texte, et l'orchestrateur l'a versé ici sans changement de fond.

Mesures du 2026-12-10, sur une machine partagée de 4 cœurs.

- **Charge** : la moyenne allait de 4,6 à 9,3 pendant les runs. Les valeurs absolues sont donc gonflées et bruitées : deux passes d'une même mesure varient jusqu'à ×2. Il faut comparer les ordres de grandeur et les rapports, pas les décimales.
- **Versions** : git 2.43.0, Python 3.13.18, `cryptography` 50.0.1, OpenSSL 3.0.13, strace 6.8, pip 24.0 (pytest 9.2.0, ruff 0.17.6).
- **Transport git** : `file://`, sans latence réseau. Le nombre d'allers-retours compte donc plus que les millisecondes.

## 1. Question posée

La CI peut-elle ne pas refaire une tâche déjà validée sur la machine d'un agent ? Elle calculerait la clé de la tâche, demanderait « ce verdict est-il enregistré, signé et autorisé ? », et sauterait la tâche avant même d'installer les outils.

Sous-questions :

1. Peut-on calculer la clé sans les outils ?
2. Où stocker les verdicts : dans des refs git, ou autrement ?
3. Comment les signer, et selon quelle politique les accepter ?
4. La clé est-elle complète ? C'est le vrai risque.
5. Que devient la clé au commit de merge ?
6. Que donne un parcours CI à froid ?
7. Que garde-t-on de l'existant ?

## 2. Ce qui a été fait

### Q1 : la clé sans outils

`scripts/vkey.py` calcule une clé par projet et par tâche avec git et la bibliothèque standard de Python. Il a tourné sur deux dépôts :

- `/home/user/codebase` : Rust, 3 093 fichiers, 23 crates ;
- `/home/user/linear` : TypeScript, 14 130 fichiers, 18 projets.

Deux modes : l'id de blob git (par `git ls-tree -r`, sans lire aucun fichier) et le sha256 du contenu. Les dépôts d'origine sont superficiels, ce qui fait ignorer `--local` ; les clones sont dans `work/`, et les originaux n'ont pas été touchés.

### Q2 : le stockage

`populate.py` bâtit un remote nu par `git fast-import`, et `store_bench.py` mesure. Cinq stockages comparés :

- **(a)** une ref par clé, `refs/codebase/v/<clé>`, qui pointe sur un blob ;
- **(b)** une seule ref, `refs/codebase/verdicts`, dont l'arbre est partitionné en `ab/<reste>`, avec un commit par verdict ;
- **(c)** des git notes (`refs/notes/codebase`), ancrées sur le sha1 du texte de la clé ;
- **(d)** un fichier JSON servi par un serveur HTTP Python local ;
- **(e)** une variante ajoutée : 256 refs, une par préfixe de 2 caractères hexadécimaux, chacune avec un arbre plat.

Chaque stockage est rempli avec 1 000, 10 000 puis 100 000 verdicts de 443 octets. Mesuré :

- la publication d'un verdict depuis un client neuf (médiane de 5) ;
- 8 éditeurs simultanés ;
- la requête « 50 clés, dont 40 présentes et 10 absentes » depuis un client neuf ;
- la taille sur disque ;
- le coût pour un développeur : `clone`, `fetch` en protocole v2 et v0, `ls-remote` sans motif, `clone --mirror`.

Résultats dans `out/q2-summary.txt` et `out/q2-results.jsonl`. La première passe de (a) a été remplacée après la découverte du piège P1 ; elle est gardée dans `out/q2-results-first-run.jsonl`.

### Q3 : signature et politique

- `verdictlib.py` : le verdict, la signature Ed25519 sur `b"codebase-verdict/1\0"` suivi du JSON canonique, et la politique.
- `test_verdict.py` : 18 cas (`out/q3-refusals.txt`).
- `attack_demo.py` : l'attaque par la politique (`out/q3-attack-policy.txt`).

`ssh-keygen` et `minisign` étant absents, les clés sont synthétiques, créées avec `cryptography`. La signature est recoupée par OpenSSL 3.0.13 (`openssl pkeyutl -verify -rawin`). La signature SSH native de git n'a pas été testée.

### Q4 : complétude de la clé

`adv.py` : un projet synthétique avec 5 tâches adverses et une tâche témoin, et la mesure des parades (`out/q4-adversarial.txt`).

### Q5 : commit de merge

`synrepo.py` et `merge_demo.py` : un dépôt de 3 projets (a ; b, qui dépend de a ; c), 5 scénarios de merge, 2 politiques pour le lockfile (`out/q5-merge.txt`).

### Q6 : parcours CI à froid

`mk_ci_repo.py`, `agent_record.py`, `ci_verify.py` (le `ci-verify` demandé) et `q6_bench.py` : 3 projets Python, 6 tâches (lint par ruff, tests par pytest), outils installés par `pip` (`out/q6.txt`).

## 3. Matrice de capacités

Les cinq stockages, chiffres de `out/q2-summary.txt`. Quand trois valeurs sont données, elles valent pour 1 000, 10 000 et 100 000 verdicts.

| Critère | (a) une ref par clé | (b) une ref, arbre partitionné | (c) git notes | (d) JSON + HTTP | (e) 256 refs par préfixe |
| --- | --- | --- | --- | --- | --- |
| **Concurrence** (8 éditeurs) | **Oui** : 0 réessai aux 3 tailles ; 0,13 / 0,32 / 1,96 s au total | Partiel : 25 / 23 / 28 réessais (8×7/2 = 28 : quadratique) ; 1,8 / 3,4 / 5,4 s | Partiel : 24 / 23 / 21 réessais ; 1,7 / 1,7 / 11,0 s | Oui (verrou du serveur) : 0,03 s | **Oui** observé : 0 réessai, les 8 préfixes étant presque toujours distincts (collision possible) ; 0,25 à 0,66 s |
| **Publier un verdict** | 22 / 89 / 806 ms : croît avec le nombre de verdicts, car `git push` reçoit l'annonce de toutes les refs (P2) | 166 / 217 / 371 ms (fetch, lecture d'arbre, `mktree`, push) | 128 / 129 / 1 433 ms | 1 à 5 ms | 185 / 78 / 188 ms |
| **Coût pour le développeur qui clone** | Nul : `git clone` reçoit 3 refs et 188 Ko, quel que soit le nombre de verdicts. Un `git fetch` ordinaire prend 10 ms en v2, mais **108 ms en v0 à 100 000**. `ls-remote` sans motif : 100 016 lignes, 108 ms. `clone --mirror` télécharge tout (534 ms et 4,6 Mo à 10 000) | Nul : 3 refs, 188 Ko ; `ls-remote` sans motif : 3 lignes | Nul : idem | Nul | Nul ; `ls-remote` sans motif : 258 lignes |
| **Latence de la requête CI** (50 clés, contenu compris) | **86 / 124 / 79 ms**, stable, par `git fetch` de globs de préfixe (P1). Avec `ls-remote` et des motifs : 83 / 214 / 902 ms | 109 ms à 1 000. À 100 000 : 2,7 s avec les blobs, 1,1 s pour les arbres seuls (6,9 Mo), 1,6 s en arbres paresseux (un aller-retour par sous-arbre) | À 100 000 : 3,8 s avec les blobs, 1,2 s pour les arbres seuls (10 Mo) | 0,6 à 3,9 ms ; démarrage du serveur 372 ms à 100 000 | À 100 000 : 2,2 s complet, **0,49 s pour les arbres seuls** (1,7 Mo) |
| **Serveur à faire tourner** | Non : tout remote git convient (comportement des forges non vérifié) | Non | Non | **Oui** : disponibilité, authentification, sauvegarde | Non |
| **Contrôle d'accès** (qui écrit) | Le droit de push du remote. `receive.hideRefs` est inutilisable : il interdit aussi la création (« deny updating a hidden ref »). Un push sans `--force` sur une clé existante est refusé, avec `--force` il est accepté. Protections par motif de ref sur les forges : non vérifié | Idem, une seule ref à protéger | Idem | À écrire (jetons, rôles) | Idem, 256 refs |
| **Suppression et rétention** | `git push --delete` par lot, ou `update-ref -d` côté serveur. Un verdict est un objet supprimable seul ; la place se libère au `gc` (non mesuré) | Un commit retire des chemins, mais l'historique garde tout : il faut une racine orpheline et un push forcé (non mesuré) | Idem (b) | Trivial | Idem (b), par préfixe |
| **Taille serveur à 100 000** | 44,5 Mo, plus 12,2 Mo de `packed-refs` | 106,7 Mo (100 000 commits) | 92,8 Mo | 44,5 Mo | 88,6 Mo |

Non mesuré :

- les objets libres que créent de vrais pushes avant un `gc` ;
- le comportement sur GitHub et GitLab (limites de refs, protections) ;
- la latence d'un vrai réseau.

## 4. Ce qui se normalise bien, ce qui perd de l'information

### Ce qui se normalise bien

« La tâche de clé K est passée » tient en 365 octets de charge utile, 490 avec la signature, indépendamment de l'outil et de l'artefact.

- Vérification mesurée à 147 µs, signature à 53 µs, en Python.
- La plateforme et la toolchain sont déjà dans la clé (DEC-0060). Le verdict les répète dans la charge signée, en défense en profondeur : c'est ce qui permet les refus `platform-mismatch` et `toolchain-mismatch`.

### Ce qui se perd

- **Les sorties et les journaux.** Un hit au sens de DEC-0063 rejoue stdout et stderr et restaure les sorties ; un verdict seul ne le permet pas. Pour lint et test, rien d'utile n'est perdu. Pour un build dont on veut l'artefact, il faut l'`ActionResult` de DEC-0054, qui est un objet distinct.
- **Les échecs.** Seul `pass` est enregistré (DEC-0063, point 6).
- **La preuve d'exécution.** Une clé d'agent autorisée peut signer « pass » sans avoir lancé la tâche. Ni la signature ni la politique ne le détectent.
- **La granularité.** `dep_projects` (DEC-0060) hache tous les fichiers du projet dont on dépend, et le lockfile entier entre dans la clé. Cela invalide inutilement des clés au merge (P6).
- **Les conditions d'exécution.** Tout ce que la tâche lit sans que la clé le contienne : variable d'environnement, fichier hors des entrées, réseau, heure, outil du PATH. Les 5 cas ont été reproduits (Q4).

## 5. Surprises et pièges

### Q1 : la clé se calcule sans outils, avec trois réserves

**Mesures** (3 passes, Python compris, du minimum au maximum) :

| Dépôt | Clés | Ids de blob | sha256 du contenu |
| --- | --- | --- | --- |
| codebase (23 crates × test et clippy) | 46 | 74 à 81 ms, dont 8 ms de `git ls-tree` | 86 à 110 ms |
| linear | 36 | 221 à 274 ms | 264 à 315 ms |

**Depuis un clone frais, sans les fichiers :**

- `git clone --depth=1 --filter=blob:none --no-checkout` : 24 ms pour codebase (384 Ko), 39 ms pour linear (624 Ko). Pour comparaison, le clone complet de linear prend 6,6 s et 965 Mo.
- Les manifestes par `sparse-checkout` : 0,22 s (codebase) et 0,27 s (linear) pour cloner et les récupérer, en 2 à 3 allers-retours. Lus un à un par récupération paresseuse : 0,28 à 0,40 s pour 23 manifestes, un aller-retour chacun.
- La clé complète depuis un clone partiel : 157 ms (codebase), 272 à 369 ms (linear). Elle est identique à celle du clone complet (vérifié).

**Réserves :**

1. Un id de blob est un SHA-1, alors que DEC-0060 fixe le SHA-256 du contenu : passer aux ids de blob demande un nouveau `key_schema`.
2. Le prototype lit les manifestes par expressions régulières ; un vrai binaire embarquera un lecteur par écosystème.
3. La toolchain doit venir du lock.

**Entrées qui manquent pour calculer la clé avant l'installation :**

1. L'identité de toolchain de DEC-0060 (`codebase exec --print-identity`) hache les outils du PATH : elle suppose donc les outils installés, ce qui est incompatible avec « avant d'installer ». Il faut un composant `toolchain_lock` : nom, version et empreinte déclarés.
   - `rust-toolchain.toml` donne `channel = "1.93.0"` : une version, pas le hash d'un binaire.
   - `.prototools` donne les versions de node, bun et moon.
   - Un canal flottant (`stable`) ne peut pas entrer dans la clé.
2. L'identifiant de plateforme (système, architecture, libc), sans outil.
3. La liste des variables hachées, dans la définition de la tâche.
4. Le graphe des projets, tiré des manifestes.
5. La définition des tâches, lue dans le dépôt.
6. Les filtres git et les fins de ligne : l'id de blob est celui du contenu normalisé. Non vérifié sous Windows.
7. Les sous-modules : seul l'id du gitlink est disponible.

### Q2 : le stockage dans des refs fonctionne

(a) est nettement le meilleur en lecture, (e) le plus équilibré à grande échelle.

**P1. `ls-remote` avec des motifs ne filtre pas côté serveur.**

- À 100 000 refs, la trace montre 100 002 refs renvoyées, aucune ligne `ref-prefix`, et 820 ms pour 50 motifs.
- `git fetch` d'une liste de refspecs à glob sur un préfixe de 12 caractères (`+refs/codebase/v/<12 hex>*:…`) prend 79 ms. Il envoie 100 lignes `ref-prefix`, reçoit 126 refs, et rapporte les blobs dans la même commande.
- Une refspec exacte échouerait pour une clé absente, d'où les globs.

**P2. `git push` annonce toutes les refs.**

- La publication en (a) passe de 22 ms à 1 000 refs à 806 ms à 100 000, avec 200 021 lignes de trace.
- `receive.hideRefs` n'est pas un remède, puisqu'il refuse la création.
- Deux remèdes : une rétention qui plafonne le nombre de refs vivantes, ou le repli des refs dans un arbre (e ou b) par une tâche planifiée de confiance.

**P3. Les refs ne pèsent pas sur le développeur en protocole v2.**

- `clone` et `fetch` ne reçoivent que 3 refs.
- En v0, `git fetch` à 100 000 refs prend 108 ms au lieu de 10 ms.
- `clone --mirror` ou une refspec `+refs/*:refs/*` les téléchargent toutes.

**P4. Une seule ref disputée coûte un nombre quadratique de réessais.**

Avec 8 éditeurs : 21 à 28 réessais, pour un maximum de 8×7/2 = 28. Avec 40 agents, ce serait 780 tentatives perdues : c'est un calcul par le modèle K(K−1)/2, pas une mesure à 40.

**Plomberie :**

- `git mktree` exige `--missing` dans un clone partiel.
- `git fetch <oid>` depuis un clone partiel a échoué (« did not send all necessary objects »), sauf avec `-c fetch.negotiationAlgorithm=noop --no-filter` (git 2.43.0, en local).
- `fast-import` n'accepte `N` (notes) que sur un commit : les notes ont donc été écrites par chemins, avec l'éventail que calcule git. Elles sont ancrées sur le sha1 du texte de la clé.

### Q3 : signature et politique fonctionnent, les 18 cas sont conformes

Résultats dans `out/q3-refusals.txt`.

**Acceptés :** un verdict signé par une clé d'agent autorisée, et un verdict signé par la clé de la CI.

**Refusés :**

- un verdict non signé, ou à la signature vide ;
- une clé inconnue, ou un signataire annoncé inconnu ;
- une signature d'agent réétiquetée au nom de la CI (`bad-signature`) ;
- une charge modifiée ;
- une clé d'agent là où seule la CI est acceptée (`signer-not-allowed-for-class`) ;
- le même verdict présenté sous une autre clé (`key-mismatch`) ;
- une autre plateforme, une autre toolchain ;
- un résultat `fail` ;
- un verdict trop ancien (`expired`) ;
- une tâche `release` ou `security`, même signée par la CI (`never-trust-class`) ;
- un JSON sans enveloppe ;
- un schéma futur.

OpenSSL 3.0.13 vérifie la même signature.

**Autre plateforme ou autre toolchain.** Dans le chemin normal, la clé diffère : le verdict est simplement absent, et la tâche est « à exécuter ». Vérifié avec `--platform darwin-arm64` : les 6 clés sur 6 changent. Les refus `platform-mismatch` et `toolchain-mismatch` ne se déclenchent que si un signataire autorisé signe une charge incohérente.

**Piège central : où la CI lit-elle la politique ?**

Une PR ajoute son propre signataire dans `ci/policy.json` et forge un verdict pour une tâche qui échoue (`assert False`).

- Si la CI lit la politique dans la tête de la PR, le verdict est accepté : `validée (agent-mallory…)`.
- Si elle la lit dans `origin/main`, il est refusé : `unknown-signer`.

`ci_verify.py` prend donc l'option `--policy-ref`.

### Q4 : les 5 cas adverses se reproduisent

Dans chaque cas, la clé est la même et la tâche échoue en CI. Chaque parade n'en couvre qu'une partie.

| Cas (absent de la clé) | Environnement strict | Réseau coupé (`unshare -rn`) | Bac à sable (seulement les entrées déclarées) | `strace` (openat, execve, connect) | Reprise sous conditions CI |
| --- | --- | --- | --- | --- | --- |
| Variable d'environnement lue par le test | **Bloque** (échec à l'enregistrement) | Non | Non | Pas vu | Voit la fuite |
| Fichier hors des entrées | Non | Non | **Bloque** (copie : 0,6 ms) | **Détecte** `shared/config.json` | Voit |
| Réseau | Non | **Bloque** | Non | **Détecte** `connect 127.0.0.1:18765` | Voit |
| Heure (expiration à +3 s) | Sans objet | Non | Non | Pas vu (vDSO) | Voit seulement si l'heure a changé |
| Outil du PATH non figé | Non bloqué par le PATH posé, qui contenait déjà l'outil ; ne bloque que si le PATH est réduit à la toolchain du lock | Non | Non | **Détecte** l'exécutable hors toolchain | Voit |
| Témoin (rien de caché) | Sans objet | Sans objet | Sans objet | Aucun faux positif | Pas d'alarme |

- **Surcoût de `strace -f -e trace=openat,execve,connect`** (3 passes, médiane) :
  - ×1,35 à ×2,0 sur un `compileall` de 4 paquets de la bibliothèque standard (212 à 298 ms sans trace) ;
  - ×5,8 à ×12,9 sur un `git grep` de 3 093 fichiers (30 à 38 ms sans trace).

  Linux seulement ; macOS et Windows non vérifiés.
- **Environnement strict.** Une variable déclarée en `hashed` voit sa valeur entrer dans la clé : `flag=1` et « non définie » donnent deux clés différentes. Le cas devient sain.
- **Heure.** Aucune parade ne l'observe (`libfaketime` est absent). Seul `max_age_s` borne l'exposition ; ces tâches sont à marquer « sans confiance ».
- **Reprise par échantillonnage.** Mesuré : la reprise voit les 5 fuites et laisse passer le témoin, mais seulement quand les conditions de la CI diffèrent de celles de l'agent.

  La probabilité de détection, elle, est un **modèle calculé, pas une mesure**. Avec 1 % de verdicts fuyants, 50 verdicts réutilisés par build et 10 % de reprise :
  - 4,9 % des builds attrapent une fuite ;
  - 63 % des séries de 20 builds en attrapent une.

  Une reprise à 100 % annule le gain.
- **Tâches « jamais de confiance »** (`release`, `security`) : refusées même signées par la CI.

### Q5 : le commit de merge

Résultats dans `out/q5-merge.txt`, sur le dépôt de 3 projets.

Une clé de projet reste la même au merge si son projet, ses dépendances, le lock et la toolchain sont identiques à ceux de l'un des deux côtés. Avec le lockfile entier (DEC-0060) :

| Scénario | Effet sur les clés |
| --- | --- |
| main touche c, la branche touche a | a et b gardent la clé de la branche, c prend celle de main : rien à exécuter, si la CI de main a publié ses verdicts |
| main modifie le lock (une dépendance de c) | **a et b changent** ; avec un lock élagué par projet, seul c changerait |
| main modifie `toolchain.lock` | Tout change, sauf ce qui égale main (c), quel que soit l'élagage. C'est voulu |
| Les deux côtés touchent a | a et b sont nouveaux, c est inchangé |
| main ne touche que le README de la racine | Toutes les clés égalent celles de la branche |

### Q6 : le parcours CI à froid

Résultats dans `out/q6.txt` : 3 runs, charge de 4,6, transport local.

- Installer pytest et ruff : 3 855 ms sans cache pip, 3 173 ms avec un cache chaud.
- Exécuter les 6 tâches : 2,0 à 2,6 s.
- **Référence** « clone superficiel, installation et 6 tâches » : 5,5 à 6,1 s (clone 80 ms, installation 3 463 ms, tâches 1 997 ms).

| Scénario | Stockage par refs (a) | Stockage par arbre (b) |
| --- | --- | --- |
| Les 6 tâches validées, aucune installation | **166 à 226 ms** : politique 15, tâches 28, clés 46, verdicts 67, vérification 69 ms | 260 à 523 ms (verdicts : 106 ms) |
| c modifié : 2 tâches à exécuter | 5,3 à 5,5 s | 5,7 à 6,3 s |
| a modifié : a et b, 4 tâches | 5,0 à 6,1 s | 6,2 à 6,9 s |

**Lecture honnête.**

- Quand tout est validé, le gain est d'environ 30×, parce que l'installation est sautée.
- Dès qu'une tâche s'exécute, le gain est presque nul : le script installe les deux outils même pour deux tâches, faute d'installation par tâche.
- Le gain partiel se limite au temps des tâches sautées, environ 1 s par test ici ; il croît avec de vrais tests.
- `ci_verify.py` dépend de Python et de `cryptography`. Un vrai `ci-verify` doit être un binaire statique ; il n'a pas été construit, faute de pouvoir compiler lourdement sur cette machine.

### Autres pièges

- **P5. Le chemin d'écriture contredit DEC-0027.** Cette décision dit que seules les refs de confiance écrivent, et n'est acceptée que côté client. Ici, l'agent écrit sous sa propre clé, et la confiance vient de la signature et de la politique. Les deux peuvent coexister : les agents pour un retour rapide, la CI pour protéger la fusion. DEC-0027 est à compléter.
- **P6. DEC-0060 fige le lockfile entier et tous les fichiers du projet dont on dépend.** Un changement du lock invalide toutes les clés au merge. L'élagage par écosystème, que DEC-0060 reporte, compte surtout pour le merge.
- **P7. Chaque push git écrit des objets libres.** Sans `gc` côté serveur, le coût disque de 100 000 verdicts n'est pas celui du tableau (non mesuré).

## 6. Effort estimé

Estimation **non mesurée**. L'« adaptateur verdict » comprend la clé sans outils, le verdict signé, le stockage git, la politique et `ci-verify`. Le prototype Python fait 962 lignes, scripts de mesure compris.

En jours d'ingénieur, pour une version Rust durcie :

| Brique | Jours |
| --- | --- |
| Clé sans outils : ids de blob, plateforme, `toolchain_lock`, lecteurs des manifestes Cargo et package.json | 4 à 6 |
| Verdict, Ed25519, politique par classe, refus typés | 3 |
| Stockage par refs (a) : publication, requête par globs, rétention | 3 à 4 |
| Variante repliée en arbre (e) | +3 |
| Harnais de complétude : environnement strict, bac à sable, `strace`, reprise échantillonnée | 5 à 8 |
| Action CI et sortie `--json` | 2 |

Total : environ 17 à 24 jours pour un premier niveau, sans macOS ni Windows.

## 7. Verdict

**Réaliste sous conditions.**

Le dispositif mesuré :

- un verdict Ed25519 de 490 octets ;
- stocké dans une ref git par clé ;
- interrogé par un `git fetch` de globs de préfixe, en 79 ms à 100 000 verdicts.

Quand tout est validé, la CI se termine en 0,17 à 0,23 s, contre 5,5 à 6,1 s pour cloner, installer et exécuter.

Les conditions :

- une toolchain lue dans le lock ;
- une politique lue sur la base de confiance ;
- un lock élagué par projet ;
- une clé complétée par l'environnement strict, le bac à sable et la reprise échantillonnée.

Sans elles, le verdict est réutilisé à tort dans les 5 cas adverses.

### Ce qu'on garde de l'existant (Q7)

**De DEC-0060 :**

- l'encodage canonique préfixé par les longueurs (pas de JSON) et le SHA-256 ;
- le `key_schema` versionné, avec son fichier de référence ;
- la liste des composants : plateforme, tâche, commande, toolchain, environnement haché, entrées, dépendances de projet, manifestes, lockfiles, entrées globales, sorties, options ;
- la règle « pas de clé : la tâche s'exécute à chaque fois, avec la raison » ;
- la clé calculée quand la tâche est prête ;
- `codebase explain hash`.

À changer : le composant toolchain (le lock, pas les binaires installés), le lockfile entier (à élaguer), et peut-être le choix entre ids de blob et contenu.

**De DEC-0063 :** la liste de ce qui n'est jamais enregistré (échec, tâche instable, entrée modifiée pendant l'exécution, sorties qui se chevauchent, pas de clé, `cache = false`) ; un hit garde sa place dans le graphe ; aucun échec en cache. Un verdict s'enregistre aux mêmes conditions.

**De DEC-0027 :** les refs de confiance et `[remote] write = "trusted"` pour les classes protégées, à compléter par la signature.

**De DEC-0026 et DEC-0054** (titres et choix lus, pas le détail) : une seule clé, et un `ActionResult` pour les artefacts. Le verdict est un second objet, plus petit, adressé par la même clé. Non vérifié : l'encoder dans le champ `auxiliary_metadata` de l'`ActionResult`.

**De `crates/codebase-cache`** (lecture des en-têtes et de la structure de `key.rs`, `record.rs` et `verify.rs`, sans compiler) :

- `Sum`, `Hasher`, le décodeur de clé et `Digest::of` ;
- `verify.rs`, qui compare deux arbres de sorties (chemin, octets, bit exécutable, lien) en ignorant journaux et dates. C'est le comparateur qu'il faut à la reprise échantillonnée, réutilisable.

**Pas repris :**

- l'identité de toolchain calculée sur les binaires, incompatible avec « avant d'installer » ;
- le cache complet des sorties, inutile au verdict pour les tâches de vérification.

## 8. Modèle proposé

### Le verdict

Un JSON canonique, aux clés triées et sans espace. La signature Ed25519 porte sur `"codebase-verdict/1\0"` suivi de la charge canonique.

```json
{"payload": {"schema":1, "key":"<sha256 hex 64>", "key_schema":1, "task":"crates/x:test",
             "class":"test", "result":"pass", "platform":"linux-x86_64", "toolchain":"<digest du lock>",
             "signer":"ed25519:<32 hex>", "created":1765360000, "runner":"agent|ci", "duration_ms":1234},
 "alg":"ed25519", "sig":"<base64>"}
```

- Le signataire s'écrit `ed25519:` suivi des 32 premiers caractères hexadécimaux du sha256 de la clé publique.
- Les champs inconnus sont ignorés à la lecture, mais signés.
- Aucun verdict d'échec n'est enregistré.
- La clé K détermine déjà tout ce qui fixe le résultat (DEC-0060). Le verdict ajoute qui l'affirme, quand et où.

### Nommage et stockage

- **Nom :** `refs/codebase/v1/<clé hex>`, qui pointe sur un blob contenant l'enveloppe. Le numéro suit `key_schema`.
- **Lecture :** un `git fetch --no-tags` de globs `+refs/codebase/v1/<12 premiers hex>*:…` pour les clés voulues, puis une lecture locale.
- **Écriture :** `git hash-object -w`, puis `git push <oid>:refs/codebase/v1/<clé>` sans `--force`. Une clé déjà écrite garde son premier verdict.
- **Au-delà d'environ 50 000 refs vivantes** (publication au-delà de 0,4 s), une tâche planifiée de confiance replie les verdicts anciens dans un arbre `ab/<reste>` (variante e) et supprime leurs refs.
- **Aucun serveur.**

### Politique de confiance

Elle vit dans `codebase.trust.toml`, **lue sur la base de confiance**, jamais dans la tête d'une PR.

- **`signers`** : nom, clé publique, type (`ci` ou `agent`), `not_after`, et une liste de révocation.
- **`classes`** : par motif de tâche, `accept` (les noms de signataires admis), `max_age`, `never_trust` et `sample_rate`. `never_trust` couvre la release, la sécurité, et les tâches qui dépendent de l'heure, du réseau ou de secrets.
- **Une classe protégée n'accepte que `ci-*`.** Les verdicts d'agent ne servent qu'au retour rapide sur les PR ; la fusion exige un verdict signé par la CI, ou une reprise.

La CI vérifie dans l'ordre : l'enveloppe, la signature, le signataire autorisé pour la classe, la clé, la plateforme, la toolchain, le résultat, l'âge. Tout refus rend la tâche « à exécuter », avec sa raison ; un stockage injoignable aussi.

### Complétude à l'enregistrement

- **Environnement strict** : `env -i` et une liste de variables permises, dont les valeurs sont hachées dans la clé.
- **PATH** réduit à la toolchain du lock.
- **Exécution** dans un répertoire qui ne contient que les entrées déclarées.
- **Réseau coupé**, sauf option déclarée, qui rend la tâche non cachable ou sans confiance.
- **`strace` en audit échantillonné** en CI, sous Linux : fichiers hors des entrées, exécutables hors du lock, connexions.
- **Reprise** d'un pourcentage des verdicts d'agent sous les conditions de la CI, comparée avec le comparateur de `verify.rs`. La moindre différence révoque le signataire pour cette classe.

### Rétention

- 30 jours par défaut (`max_age`), un plafond de refs vivantes et une suppression par lot.
- Rotation des clés d'agent, et révocation par la politique : tous les verdicts d'un signataire révoqué deviennent des refus.
- Non traités : la distribution des clés aux agents, et le stockage des clés privées de la CI.

## Livrables

Dans `/home/user/codebase-spikes/13-verdicts/` :

- **Scripts** : `scripts/`.
- **Sorties** : `out/`.
- **Dépôt synthétique** de 3 projets : `work/ci/src` et `work/merge`.

Les clones lourds, l'environnement Python et les remotes ont été supprimés ; il reste 7,9 Mo.
