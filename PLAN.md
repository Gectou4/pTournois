# pTournois — Plan d'action

> Racine multi-projets en hommage à **phpTournois**. Date du plan : 2026-12-14. Statut : **décisions D0–D6 validées le 2026-12-14**.
> Les chiffres ci-dessous viennent d'inventaires par grep (sous-agents Haiku) : ce sont des **estimations**, pas des mesures exactes.

---

## 0. État des lieux (constats)

### phpTournois (GitHub `Gectou4/phpTournois`) — le vrai socle
- ~140 fichiers `.php`, ~40–50 k lignes. Routage `index.php?page=` → `include/files/<page>.php` (66 modules), 17 blocs, 2 thèmes, 3 langues (fr/en/it).
- **Déjà en mysqli** (classe maison `db/mysql.inc.php`) → le portage PHP 8.5 est **modéré**, pas une réécriture.
- Schéma : `db/g4.php` (SQL généré en PHP avec `${dbprefix}`), migrations `db/up_g4*.php`, installeur interactif `install.php`.
- Bloquants PHP 8 : `get_magic_quotes_gpc()` (`globals.php:42`, fatal), `each()` (~15), `eregi()` (1), `$HTTP_*_VARS` (vendors + `kernel.php:89`), `var`/`$a{0}` (~100, surtout vendors), émulation `register_globals` (`globals.php:86`).
- Sécurité : injections SQL (ex. `include/files/search.php:66-90`), MD5 sans sel (`Member.class.php:135`), auth par cookie usurpable (`Member.class.php:70-76`), IP via `X-Forwarded-For` non validé, XSS peu traité, FCKeditor + connecteurs d'upload anciens.
- Vendors embarqués : PHPMailer ancien, FCKeditor, class.upload, qstat, pjirc. Pas de composer.
- Monstre : `ladder.php` (~10 500 lignes).

### phpT4 (zip) — **ce n'est pas une API**
- C'est une refonte « phpTournois 4.0 » (2005–2007) en **site Smarty 2** avec dispatcher `?page=&op=`, sans aucun endpoint JSON/XML (xajax câblé mais inutilisé).
- Non portable en l'état : ~163 `mysql_*`, `class Error extends Exception` (collision fatale PHP 7+), `__autoload`, fichiers en ISO-8859-1, credentials en dur, ~80 % de code tiers (GeSHi, xajax, Smarty).
- **On ne le porte pas.** On le garde comme **source d'idées métier** :
  - enums de tournoi : type T/C/E (tournoi/championnat/coupe), élimination S/D, statuts C/I/G/P/H/F/T, mode équipe J/E, modes de score ;
  - administrateurs **par tournoi** (`verif_admin_tournois`, table `administre`) ;
  - langue et thème par membre ; sessions en base ; erreurs par exception.

---

## 1. Arborescence cible du monorepo

```
pTournois/
├── PLAN.md
├── compose.yaml            # un seul fichier, profils : legacy | php | rust | go | front
├── .gitattributes          # LF forcé (hôte Windows → entrypoints CRLF = conteneurs cassés)
├── docs/adr/               # décisions d'architecture
├── legacy/phpTournois/     # submodule → Gectou4/phpTournois, branche php85 (cf. décision D1)
├── contract/
│   ├── openapi.yaml        # contrat public commun aux 3 API
│   ├── domain.md           # modèle de domaine, invariants, machine à états
│   ├── db/                 # schéma SQL de référence + migrations
│   ├── vectors/            # vecteurs de test JSON partagés (brackets, seeding, scores)
│   └── conformance/        # tests de contrat agnostiques (Hurl et/ou Schemathesis)
├── tools/legacy-import/    # migration données legacy → nouveau schéma (latin1/UTF-8)
├── api-php/
├── api-rust/
├── api-go/
└── front/
```

Usage cible « clé en main » :
```
docker compose --profile legacy up        # phpTournois PHP 8.5 + MariaDB
docker compose --profile php --profile front up
```

---

## 2. Phases

Légende modèles : **H** = Haiku, **S** = Sonnet, **O** = Opus. `audit` relit chaque diff non trivial.

### Phase 0 — Socle (H, ~0,5 j)
- `git init`, arborescence, `.gitignore`, `.editorconfig`, `.gitattributes` (LF), README racine — **H**.
- `compose.yaml` squelette avec profils — **S**.

### Phase 1 — phpTournois sous PHP 8.5 + Docker (dépend de 0 ; décision D1)
| Étape | Modèle / agent |
|---|---|
| Inventaire exhaustif des bloquants (`each`, `eregi`, `$HTTP_*`, `var`, `{}`, `create_function`…) avec chemin:ligne | H (`grep`) |
| Image `php:8.5-apache` + MariaDB 11, `config.php` généré depuis l'environnement | S |
| Rendu de `db/g4.php` → `.sql` pour `docker-entrypoint-initdb.d` (ou install non interactif) + admin par défaut | S |
| Correctifs mécaniques PHP 8 (each, eregi, `$HTTP_*`, accolades, `var`) | S |
| **`globals.php` et authentification** — voir encadré | O |
| Vendors : PHPMailer via composer ; retrait pjirc et connecteurs FCKeditor/upload (remplacer par textarea + BBCode ou éditeur moderne léger) ; qstat à évaluer | S |
| Encodage : tout en UTF-8 (fichiers + base) | S |
| Smoke tests (parcours : install, login, créer tournoi, inscrire équipe, saisir score) | H (`tests`) |
| Revue de chaque diff | `audit` |

> **⚠ Point de sécurité central.** Retirer `get_magic_quotes_gpc()` supprime le **seul** garde-fou anti-injection (addslashes global). Un portage naïf rend l'appli **plus vulnérable** qu'avant. Deux options (décision D5) :
> - **A** — paramétrer les requêtes (au moins search, login, equipes, joueurs, admin) + `password_hash` avec rehash MD5→Argon2id au login + cookie d'auth signé ;
> - **B** — conserver un addslashes global équivalent et documenter « usage local / LAN uniquement ».
> Recommandation : **A** sur les chemins exposés, **B** en filet de sécurité temporaire.

Hors périmètre phase 1 : réécrire `ladder.php` (on le fait tourner, sans plus).

### Phase 2 — Domaine et contrat (O ; dépend de 1 pour la connaissance métier, pas du code)
- `contract/domain.md` : entités, invariants, **machine à états du tournoi**, arbres **modélisés explicitement** (le legacy les déduit des champs des matchs), seeding, droits (global + par tournoi, repris de phpT4) — **O**.
- **Périmètre v1** (D3 validée) : comptes, joueurs, équipes, jeux/maps, tournois, inscriptions, formats de compétition (ci-dessous), matchs/manches, scores, arbitrage. **Exclus v1** : forum, shoutbox, livre d'or, galerie, download, liens, sponsors.

#### 2.1 Modèle des compétitions : trois axes indépendants (O)
Le legacy mélange tout dans la table `tournois` (type T/C/E, élimination S/D, mode équipe…). On sépare **ce qu'on joue**, **qui joue** et **comment on enchaîne les matchs**.

**a) Profil de discipline (le jeu)** : décrit une rencontre, pas la compétition.
| Paramètre | Exemples |
|---|---|
| Participants par camp | 1 (WC3, SC2), 5 (CS2, Dota 2), N en coop |
| Structure d'une rencontre | duel (A contre B) · **FFA** multi-participants (Trackmania : tout le monde sur la même course) · coop contre le jeu (score/temps) |
| Unité de résultat | manches gagnées (rounds CS2) · games d'une série (BO1/BO3/BO5) · temps · points · classement de course |
| Série | BO1, BO3, BO5, aller-retour, nombre de courses |
| Contenu | map pool, veto/pick-ban (CS2, MOBA), choix de race/faction (WC3/SC2), héros (MOBA) |
| Validation | double saisie des scores, capture d'écran, arbitre |

**b) Mode de participation** : solo · équipe (roster, remplaçants, capitaine) · coop (groupe éphémère).

**c) Format de compétition = suite d'étapes (stages)** avec règles de qualification entre elles (top N, seeding issu de l'étape précédente) :
| Type d'étape | Usage typique |
|---|---|
| Poules (round-robin, simple ou aller-retour) | phases de groupes, championnat |
| Élimination simple / double (winner + loser bracket, grande finale avec ou sans reset) | phases finales |
| Système suisse | CS2 Majors, grands effectifs |
| Manches FFA à points (heats, cumul, éliminations par paliers) | Trackmania, jeux de course, battle royale |
| Ladder (classement continu par défis, Elo/Glicko, inactivité, contestation) | compétition permanente (repris du `ladder.php` legacy) |

Tie-breakers configurables par étape (confrontation directe, différence de manches, Buchholz pour le suisse…).

**Moteur** : chaque type d'étape implémente un même contrat — *générer les rencontres*, *enregistrer un résultat*, *calculer le classement*, *étape terminée ?*, *qualifiés*. Chaque langage l'exprime à sa façon : interface + stratégies en PHP, trait + enum en Rust, interface en Go.

**Préréglages par jeu**, modifiables à la création d'un tournoi (exemples) :
- **CS2** : équipes de 5, suisse BO1/BO3 → élimination simple BO3, veto de maps.
- **Warcraft 3 / StarCraft II** : solo, poules BO3 → double élimination BO3/BO5, choix de race.
- **Trackmania** : solo, manches FFA à points → finale FFA.
- **Dota 2 / MOBA** : équipes de 5, poules BO2 → double élimination BO3, pick/ban.
- **Ladder permanent** : n'importe quel jeu en duel, Elo.

**Livrables** : `contract/formats/<type>.md` (règles, machine à états, cas limites) et une **page de présentation du modèle fonctionnel** (artefact avec schémas : déroulé de chaque format, exemple par jeu) — **O**.

Ordre d'implémentation conseillé : poules → élimination simple → double élimination → suisse → FFA à points → ladder.
- `contract/openapi.yaml` (OpenAPI 3.1, erreurs RFC 9457, pagination par curseur, auth par session cookie + jetons pour clients) — **O**.
- `contract/db/` : schéma de référence partagé (les 3 API sont interchangeables sur la même base) — **O** conçoit, **S** écrit les migrations.
- **Parité entre langages** :
  - `vectors/` : cas JSON **par type d'étape** (arbres de 3 à 64 participants, byes, seeding, avancement winner/loser, classement de poule, appariements suisses, cumul FFA, mise à jour Elo, égalités) — **O** définit, **S** rédige ;
  - `conformance/` : suite Hurl/Schemathesis jouée contre n'importe quelle API — **S**.
- `tools/legacy-import` : import de la base legacy (nettoyage latin1/UTF-8, MD5 conservés en « à rehasher ») — **S**.
- ADR par choix structurant — **O**.

### Phase 3 — API PHP de référence (dépend de 2)
- Stack : **Symfony 8.2 + API Platform 5.1** (D6), Doctrine, PHPStan niveau max, tests PHPUnit, PHP 8.6 (D0). Symfony 8.2 est maintenue jusqu'en juillet 2027 : passer ensuite à la 8.3, puis à la 8.4 LTS.
- Le moteur de formats (§ 2.1) est une couche domaine pure, sans framework, testée contre `vectors/`.
- Modèles : architecture et moteur d'arbres **O** ; ressources/CRUD/tests **S** ; revue `audit` ; runs de tests `tests` (H).

### Phase 4 — API Rust et API Go (en parallèle, dépend de 2 ; idéalement après 3 pour retours sur le contrat)
Une **session + worktree par langage** (chacune aboutit à sa branche/PR). Même contrat, architecture interne propre à chaque langage — **pas un portage d'endpoints**.

**Rust** — « si ça compile, c'est cohérent »
- Workspace cargo : crate `domain` (sans I/O), `bracket` (moteur pur, **compilable en WASM** pour prévisualiser les arbres dans le front), `api` (Axum + tower), `store` (sqlx, requêtes vérifiées à la compilation).
- États du tournoi encodés dans les types (typestate / enums riches), newtypes pour les ID, erreurs `Result` + `thiserror`, pas d'`unwrap` hors tests.
- Spécificités possibles : WebSocket pour scores en direct.
- Modèles : conception des types et du moteur **O** ; handlers/stores **S**.

**Go** — « simple, explicite, concurrent »
- `net/http` standard (routage 1.22+), **sqlc** + pgx, petites interfaces côté consommateur, `context` partout, erreurs enveloppées, binaire unique, image distroless.
- Spécificités possibles : **SSE** pour le direct ; worker concurrent d'interrogation de serveurs de jeux (successeur moderne de qstat).
- Modèles : conception de la concurrence **O** (revue) ; implémentation **S**.

### Phase 5 — Front moderne (dépend de 2 ; branchable sur n'importe quelle API)
- **TypeScript** — recommandation **SvelteKit** (léger, SSR, bon pour un site communautaire), alternative Nuxt (décision D4).
- Client généré depuis `openapi.yaml` ; backend choisi par variable d'environnement (`API_BASE_URL`).
- **Étude de design d'abord** (O) : maquettes publiées en artefacts (thème sombre « esport », arbres interactifs, vue mobile pour saisir un score), puis design system (tokens, composants).
- Implémentation des écrans **S** ; composants d'arbre complexes **O** ; tests e2e Playwright lancés par `tests` (H).

### Phase 6 — Industrialisation (S, en continu)
- CI GitHub Actions : lint + tests par projet, suite `conformance/` contre chaque API dans compose.
- Images publiées, `docs/` d'exploitation, sauvegarde/restauration.

---

## 3. Allocation des modèles et agents

| Type de tâche | Modèle | Agent / mode |
|---|---|---|
| Cartographie, recherche de fichiers, inventaires | Haiku | `recherche`, `grep` |
| Création de dossiers, scaffolding, fichiers de config simples | Haiku | session principale ou sous-agent |
| Lancer les tests, résumer les échecs | Haiku | `tests` |
| Tickets bien spécifiés : correctifs mécaniques, Dockerfiles, CRUD, migrations, écrans | Sonnet | sous-agent ou session dédiée |
| Domaine, contrat OpenAPI, schéma, algorithmes d'arbres, sécurité/auth, étude de design, revues d'architecture par langage | Opus | session principale |
| Relecture de diff | (défini par l'agent) | `audit` (worktree isolé, diff fourni dans le prompt) |

**Sessions séparées** (travail qui aboutit à sa propre branche/PR) :
- Phase 1 → PR sur `Gectou4/phpTournois` (si D1 = branche).
- Phase 3, 4-Rust, 4-Go, 5 → une session chacune, en worktree, **après gel du contrat** (phase 2).
- Les phases 0 et 2 restent dans la session principale (elles fixent le cadre).

---

## 4. Ordre et parallélisme

```
0 ──► 1 ──► 2 ──┬──► 3 (PHP) ──┐
                ├──► 4 Rust ───┤──► 6
                ├──► 4 Go ─────┤
                └──► 5 Front ──┘
```
Le front peut démarrer sur un mock généré depuis `openapi.yaml` (Prism) avant qu'une API soit prête.

---

## 5. Décisions

| # | Sujet | Statut |
|---|---|---|
| D0 | Version PHP | ✅ **PHP 8.5** pour le legacy (`php:8.5-apache`) ; **PHP 8.6** pour l'API PHP (`php:8.6-apache`), décidé le 2026-12-24 |
| D1 | Où vit le portage PHP | ✅ Branche `php85` + PR sur `Gectou4/phpTournois`, inclus ici en submodule |
| D2 | Base des nouvelles API | ✅ PostgreSQL (legacy reste sur MariaDB) |
| D3 | Périmètre v1 | ✅ Cœur tournoi **+ formats multiples** (poules, arbres, suisse, FFA, ladder) et profils par jeu (§ 2.1) |
| D4 | Framework front | ✅ SvelteKit (nouveau pour toi : prévoir un court guide de prise en main dans `front/README.md`) |
| D5 | Sécurité du legacy | ✅ Option A + B en filet ; durcissement à réévaluer pendant l'implémentation (CSRF, CSP, limitation des tentatives de login, sessions) |
| D6 | Framework API PHP | ✅ **Symfony 8.2 + API Platform 5.1** (choix délégué, cf. note) ; dernière version stable plutôt que LTS, décidé le 2026-12-24 |

### Note D6 — Laravel Rust / Laravel Go
Laravel a sorti début décembre 2026 deux **bêtas** : Laravel Rust (sur Axum + Tokio) et Laravel Go (sur `net/http`). **On ne les utilise pas pour les API Rust et Go** :
- l'objectif du projet est que chaque API suive la philosophie de son langage ; ces frameworks transposent au contraire les conventions Laravel en Rust et en Go ;
- elles ont deux semaines, sont en bêta et leur API peut encore changer ;
- Laravel Rust repose de toute façon sur Axum, déjà retenu ici : on garde la brique sans la surcouche.

Piste facultative plus tard : une API « Laravel Rust » expérimentale, branchée sur la même suite `conformance/`, pour comparer.

Pour l'API PHP, **Laravel est un choix tout à fait valable** :
- **Laravel** : plus populaire, plus rapide à démarrer, très bonne expérience de développement ; OpenAPI générée par un paquet tiers (Scramble).
- **Symfony + API Platform** : orienté ressources et contrat, génère l'OpenAPI nativement, typage et architecture plus stricts.

**Choix retenu : Symfony + API Platform**, sans préférence de ta part. Raisons :
- le moteur de formats doit être une couche domaine pure et fortement typée : l'injection de dépendances et le typage strict de Symfony s'y prêtent bien ;
- API Platform contrôle les entrées et sorties d'après des ressources déclarées, ce qui facilite le respect du contrat `openapi.yaml` (la suite `conformance/` reste le juge final) ;
- les trois API restent volontairement d'écoles différentes, ce qui évite la confusion avec Laravel Rust et Laravel Go.
