# Modèle de domaine

> Statut : **validé le 2026-12-24**. Précisé le même jour avec la première API. L'[OpenAPI](openapi.yaml), le [schéma SQL](db/README.md), les [vecteurs](vectors/README.md) et l'import en découlent.

Ce document fixe le vocabulaire, les invariants, les états et les droits communs aux trois API. Les règles propres à chaque type d'étape sont dans [formats/](formats/README.md).

Les explications sont en français ; les identifiants (`tournament`, `best_of`…) sont en anglais et repris tels quels dans l'OpenAPI, le schéma et les vecteurs.

## 1. Vue d'ensemble

```
Game ──< GameMap                         Account ─0..1─ Player ──< TeamMember >── Team
  │                                                       │                        │
  └──< Preset                                             └────────┬───────────────┘
                                                                   │ (l'un, l'autre ou un groupe coop)
Tournament ──< Entry (participant, roster figé) ───────────────────┘
    │
    └──< Stage ──< StageEntry (Entry + seed dans l'étape)
           └──< Group ──< Match ──< MatchSlot (source, Entry, score)
                             ├──< MatchGame (manche ou course) ──< GameResult (par slot)
                             └──< ScoreReport
```

Trois axes indépendants décrivent une compétition :

| Axe | Question | Porté par |
|---|---|---|
| Règles de rencontre (`ruleset`) | Que joue-t-on, et comment gagne-t-on ? | `Tournament.ruleset`, copié d'un `Preset` |
| Participation (`participation`) | Qui joue : solo, équipe, coop ? | `Tournament.participation` |
| Format | Comment s'enchaînent les rencontres ? | la suite ordonnée des `Stage` |

## 2. Entités

### 2.1 Personnes et équipes

- **Account** : identifiants de connexion, courriel, langue, rôle global, état (`active`, `suspended`). L'empreinte du mot de passe porte son algorithme (`argon2id`, `bcrypt`, `legacy_md5`) ([ADR 0007](../docs/adr/0007-import-legacy.md)).
- **Player** : identité de jeu publique (pseudo, pays, identifiants de jeu). Un compte a au plus un joueur. Un joueur peut exister sans compte (import, invité).
- **Team** : nom, tag, pays, propriétaire.
- **TeamMember** : lien joueur–équipe, éventuellement limité à un jeu, avec un rôle : `captain`, `member`, `substitute`, et un indicateur `active`. Une équipe active a exactement un propriétaire (`owner`), qui est un joueur.
- **TeamInvitation** : proposition d'entrer dans une équipe, avec un rôle et un jeu facultatif. Un joueur qui a un compte ne devient membre qu'en l'acceptant ; un joueur sans compte est ajouté directement. Être membre vaut accord pour figurer dans les rosters de l'équipe.

### 2.2 Catalogue

- **Game** : nom, sigle, et la liste facultative de ses choix (`options` : races, factions, héros).
- **GameMap** : carte ou circuit d'un jeu.
- **Preset** : modèle de tournoi (ruleset, participation et étapes). Modifier un preset ne change aucun tournoi existant.

### 2.3 Tournoi et participants

- **Tournament** : nom, `slug` unique, jeu, ruleset, participation, capacité, mode d'inscription (`open`, `approval`, `invite`), fenêtre de check-in facultative, état.
- **Entry** : un participant **dans un tournoi**. Il désigne un joueur, une équipe ou un groupe coop. Son nom affiché et son roster sont **figés** au démarrage : un changement ultérieur dans l'équipe ne réécrit pas l'histoire. Seul un organisateur peut encore modifier le roster, tant que le participant joue. Une réinscription après un retrait garde le même identifiant ; une inscription refusée ne se refait pas.
- **EntryMember** : joueur du roster, titulaire ou remplaçant.

Le legacy stocke dans `participe.equipe` un identifiant de joueur *ou* d'équipe selon `modeequipe`. `Entry` remplace cette ambiguïté.

### 2.4 Structure de la compétition

- **Stage** : une étape, avec son type, sa configuration et sa règle de qualification vers la suivante.
- **Group** : une poule, une partie d'arbre (`winners`, `losers`, `final`) ou l'unique groupe d'une étape suisse, FFA ou ladder.
- **Match** : une rencontre de **2 à N places**, avec groupe, tour et position.
- **MatchSlot** : une place. Elle connaît sa **source** (§ 4.3), le participant une fois connu, puis son score et son résultat.
- **MatchGame** : une manche, une course ou une partie d'une série, avec sa carte et le résultat de chaque place.
- **ScoreReport** : le score déclaré par un participant.

## 3. Règles de rencontre (`ruleset`)

| Champ | Valeurs | Sens |
|---|---|---|
| `structure` | `duel`, `ffa`, `score_attack` | duel à 2 places ; tous contre tous ; coop contre le jeu |
| `roster_size` | 1..n | joueurs par camp |
| `substitutes` | 0..n | remplaçants autorisés |
| `best_of` | 1..n | nombre maximal de manches (valeur par défaut, modifiable par étape et par tour) |
| `decision` | `games`, `aggregate`, `games_then_aggregate` | voir ci-dessous |
| `result_unit` | `score`, `time`, `placement` | unité d'une manche ; un temps s'exprime en millisecondes entières et le plus petit gagne |
| `map_pool`, `veto` | cartes ; suite d'actions, effacée si une place de la rencontre change de participant | ex. `ban_a, ban_b, pick_a, pick_b, ban_a, ban_b, decider` |
| `option_kind` | `none`, `race`, `hero` | choix enregistré par manche ; le draft lui-même n'est pas simulé en v1 |
| `confirmation` | `opponent`, `referee` | qui valide un score (§ 5.4) |
| `evidence_required` | booléen | capture exigée avec le score |

Vainqueur d'un duel selon `decision` :

| Valeur | Règle | Legacy |
|---|---|---|
| `games` | le plus de manches gagnées | `modematchscore = R` |
| `aggregate` | la plus grande somme des scores (aller-retour) | `F` |
| `games_then_aggregate` | manches gagnées, puis somme des scores | `RF` |

- Avec `games` et `best_of` **impair**, la série s'arrête dès qu'un camp atteint `(best_of + 1) / 2` manches. Une manche ne peut alors pas être nulle.
- Avec `best_of` **pair** (BO2), toutes les manches sont jouées et le nul est possible.
- Avec `aggregate` et `games_then_aggregate`, toutes les manches sont jouées.
- Un nul n'est accepté que si l'étape l'autorise. En élimination, un résultat nul est refusé : il faut une manche décisive. Avec `aggregate` et `games_then_aggregate`, on ajoute des manches au-delà de `best_of` tant que l'égalité persiste, et seulement dans ce cas.

## 4. Invariants

### 4.1 Généraux

1. Un identifiant est un UUID v7 ; une date est en UTC ; un score, un temps ou une cote est un entier.
2. Le moteur de formats est **pur** : ni horloge, ni base, ni hasard. Un tirage au sort est fait avant l'appel et passé en entrée sous forme de seeds.
3. À entrées égales, les trois moteurs rendent **le même résultat, dans le même ordre**. Toute égalité est tranchée par le seed, unique dans l'étape.

### 4.2 Tournoi et participants

4. Un joueur figure dans **au plus un** roster non retiré par tournoi.
5. Le nombre de participants acceptés ne dépasse pas la capacité ; les suivants passent en liste d'attente.
6. Un roster a au moins `roster_size` titulaires au démarrage.
7. Le ruleset, la participation et les étapes ne changent plus une fois le tournoi démarré. Une étape encore `pending` reste réglable.

### 4.3 Rencontres

8. Chaque place a une **source explicite**, jamais déduite de sa position :

   | Source | Sens |
   |---|---|
   | `seed(n)` | n-ième seed de l'étape |
   | `winner(match)` | vainqueur d'une autre rencontre |
   | `loser(match)` | perdant d'une autre rencontre |
   | `entry` | participant placé directement (suisse, FFA, ladder) |
   | `empty` | place définitivement vide (bye) |

9. Le graphe des sources est sans cycle et chaque issue (`winner`, `loser`) alimente au plus une place.
10. Un participant n'occupe qu'une place par rencontre.
11. Un résultat est cohérent avec ses manches : le score du match est **calculé**, jamais saisi seul.
12. Une rencontre `completed` a une issue : `played`, `forfeit`, `double_forfeit` ou `bye`.

## 5. Machines à états

### 5.1 Tournoi

```
draft ──► registration_open ◄──► registration_closed ──► in_progress ──► completed
  │              │                       │                    │
  └──────────────┴───────────────────────┴────────────────────┴──► cancelled
```

| Transition | Conditions |
|---|---|
| `draft → registration_open` | au moins une étape, configuration valide |
| `registration_open ↔ registration_closed` | réouverture permise tant que rien n'a démarré ; un ladder ouvert accepte aussi des inscriptions en `in_progress` ([ladder.md](formats/ladder.md#inscription)) |
| `registration_closed → in_progress` | effectif suffisant pour la première étape, check-in clos ; fige les rosters et génère l'étape 1 |
| `in_progress → completed` | dernière étape terminée ; fige le classement final |
| `* → cancelled` | motif obligatoire ; définitif |

Correspondance avec le legacy, où l'état mélange tournoi et étape :

| `tournois.status` | Tournoi | Étape |
|---|---|---|
| `C` (valeur par défaut du schéma) | `draft` | – |
| `I` inscriptions | `registration_open` | – |
| `G` génération des poules | `registration_closed` | poules `pending` |
| `P` poules | `in_progress` | poules `running` |
| `H` génération des finales | `in_progress` (type T) ou `registration_closed` (type E) | arbre `pending` |
| `F` finales | `in_progress` | arbre `running` |
| `T` terminé | `completed` | toutes `completed` |

### 5.2 Étape

```
pending ──(seeds + génération)──► ready ──(1re rencontre lancée)──► running ──► completed
   ▲                                │                                  ▲            │
   └──────────(annuler)─────────────┘                                  └─(rouvrir)──┘
```

- Rouvrir une étape n'est possible que si la suivante est encore `pending` ou `ready` ; une étape suivante `ready` revient à `pending`.
- Une étape ladder ne se termine que par **clôture explicite** d'un organisateur.

### 5.3 Participant

```
pending ──► accepted ──► checked_in ──► active ──► eliminated | finished
   │            │             │            │
   ├► rejected  └──► withdrawn ◄┘          ├──► withdrawn (abandon)
   ├► withdrawn                            └──► disqualified ──► active (annulation)
   └► waitlisted ──► accepted | withdrawn
```

Sans check-in configuré, `accepted` passe directement à `active` au démarrage. Un participant attendu au check-in et absent devient `withdrawn`.

### 5.4 Rencontre

```
pending ──(places connues)──► ready ──► live ──► reported ──► completed
                                │         │          │  ▲          │
                                │         │          ▼  │          │
                                │         │        disputed ───────┤
                                └─────────┴──(forfait, arbitre)────┘
```

- `reported` : un camp a saisi le score. Avec `confirmation = opponent`, l'autre camp saisit à son tour :
  - scores identiques → `completed` ;
  - scores différents → `disputed`, un arbitre tranche.
- Si `auto_confirm_after` est défini, un score sans réponse est validé à l'échéance. L'API l'applique à la première lecture ou écriture qui suit, et date la fin de la rencontre à l'échéance.
- Un arbitre peut saisir un résultat final à tout moment.
- **Rouvrir** : un arbitre peut ramener à `ready` une rencontre `live`, `reported`, `disputed` ou `completed`. Son résultat et ses scores déclarés sont effacés ; les règles du § 5.5 s'appliquent si elle était terminée.
- `cancelled` : rencontre devenue sans objet (deux places vides, reset non nécessaire, étape annulée). Un arbitre peut aussi annuler une rencontre de ladder ; son numéro de validation est conservé.

| `matchs.status` legacy | État |
|---|---|
| `C` non lancé | `pending` ou `ready` |
| `A` activé | `ready` |
| `D` en attente de résultat | `live` |
| `V` en attente de validation adverse | `reported` |
| `F` report refusé | `disputed` |
| `T` terminé | `completed` |

### 5.5 Correction d'un résultat

Un arbitre peut corriger une rencontre `completed`, selon ce qui en dépend :

| Situation | Effet |
|---|---|
| Aucune rencontre alimentée, ou rencontres alimentées encore `pending`/`ready` | les places en aval sont recalculées |
| Une rencontre alimentée est `live` ou plus loin | refus `409 downstream-started` ; il faut d'abord rouvrir l'aval |
| Poules, FFA | permis tant que l'étape (ou le tour FFA) n'a pas produit de qualifiés utilisés |
| Suisse | permis tant que le tour suivant n'est pas généré ; sinon annuler ce tour s'il n'a pas commencé |
| Ladder | permis ; toutes les cotes sont rejouées dans l'ordre |

Chaque correction garde une trace : auteur, date, ancienne valeur, motif.

### 5.6 Forfait, abandon et disqualification

- La base distingue un forfait déclaré d'un forfait dû à un retrait (`match_slots.auto_forfeit`) : seul le second est recalculé.
- **Forfait** d'une rencontre : l'adversaire gagne sur le score de forfait (`(best_of + 1) / 2` à 0 si `best_of` est impair, `best_of` à 0 s'il est pair) ; aucun score de manche n'est créé. Les manches déjà saisies restent consultables, mais ne comptent dans aucun classement.
- **Double forfait** : aucun vainqueur. En arbre, la place alimentée devient `empty`.
- **Abandon ou disqualification** : les résultats acquis restent, les rencontres non terminées deviennent des forfaits, y compris celles que le participant atteindrait ensuite (loser bracket). En poules, l'option `void_all` annule au contraire tous ses matchs.
- Un participant retiré et opposé à une place vide n'avance pas : l'issue est `double_forfeit`.
- Un participant retiré n'est jamais qualifié pour l'étape suivante.
- L'organisateur peut annuler une disqualification selon les règles de correction ci-dessus, sans dépasser la capacité (`409 invalid-transition`).
- Une étape générée pendant une disqualification se joue sans le participant. Tant qu'elle est `ready`, la disqualification ne s'annule pas (`409 stage-locked`) : il faut d'abord annuler la génération. Le participant réintégré retrouve alors sa place en **fin de liste** des seeds, que l'organisateur peut réordonner. S'il a manqué la qualification, il faut rouvrir l'étape précédente.

## 6. Enchaînement des étapes

Une étape transmet à la suivante une liste **ordonnée** de qualifiés, qui en deviennent les seeds 1..n. La règle est détaillée dans [formats/README.md](formats/README.md#6-qualification-vers-létape-suivante). Un organisateur peut réordonner les seeds tant que l'étape suivante est `pending`.

## 7. Droits

### 7.1 Rôles globaux

| Rôle | Peut | Grade legacy |
|---|---|---|
| `admin` | tout, dont rôles, catalogue et presets | `a`, `b` |
| `tournament_admin` | gérer tous les tournois et ladders | `t`, `u` |
| `community_manager` | gérer joueurs et équipes, suspendre un compte ; voit les courriels des comptes | `e`, `j` |
| (aucun) | s'inscrire, jouer, gérer ses équipes | `z` |

Nul ne suspend son propre compte ni ne change son propre rôle : l'instance ne perd pas ainsi son dernier administrateur.

Un grade legacy sans `z` désigne un compte banni : il devient `suspended`. Les autres lettres (news, forum, galerie…) sont hors périmètre v1 et ne sont pas importées. `x` et `y` sont des droits d'équipe, reconstruits depuis `equipes.manager` et `appartient.status`.

### 7.2 Rôles par tournoi

| Rôle | Peut |
|---|---|
| `owner` | tout sur le tournoi, dont le supprimer en `draft` et nommer l'équipe d'organisation ; après un transfert, l'ancien propriétaire devient `organizer` |
| `organizer` | configurer, gérer les inscriptions, générer et clore les étapes (table legacy `administre`) |
| `referee` | lancer, arbitrer, corriger et déclarer forfait une rencontre ; en ladder, les joueurs concernés lancent aussi la leur |

Tout compte actif peut créer un tournoi et en devient `owner`. Un réglage d'instance peut réserver la création aux `tournament_admin`.

### 7.3 Rôles d'équipe

| Rôle | Peut | `appartient.status` legacy |
|---|---|---|
| `owner` | tout, dont dissoudre et transférer | `equipes.manager` |
| `captain` | gérer le roster, inviter des joueurs, inscrire l'équipe, saisir les scores | 1 leader, 2 warranger |
| `member` | jouer | 3 membre, 4 recrue |
| `substitute` | jouer comme remplaçant | – |
| (`active = false`) | rien | 5 inactif |

Le legacy ne distingue pas les remplaçants : l'import ne crée aucun `substitute`.

## 8. Préréglages fournis

| Preset | Participation | Rencontre | Étapes |
|---|---|---|---|
| Counter-Strike 2 | équipe de 5 | duel, `games`, veto de cartes | suisse 3 victoires / 3 défaites en BO1, BO3 pour les matchs décisifs, 8 qualifiés → élimination simple BO3 |
| Warcraft III, StarCraft II | solo | duel, `games`, choix de race | poules BO3, 2 qualifiés → double élimination BO3, finale BO5 |
| Dota 2 / MOBA | équipe de 5 | duel, `games`, choix de héros | poules BO2 (nul possible), 4 qualifiés → double élimination BO3, finale BO5 |
| Trackmania | solo | FFA, `time` | FFA à points par tours → finale FFA |
| Coop contre le jeu | coop | `score_attack` | FFA à points, un tour |
| Ladder permanent | au choix | duel | ladder Elo |

## 9. Écarts volontaires avec le legacy

Tous ont été vérifiés dans le code du submodule.

| Legacy | Ici |
|---|---|
| L'arbre est déduit de `type`, `finale` et `numero` | Chaque place porte sa source |
| Pas de confrontation directe au départage (`poules.php:447`) | Critère configurable |
| `$cust_ptsfor` n'est jamais défini : un forfait vaut toujours 0 point, quel que soit `poulefor` (`poules.php:42-51`, `:392`) | Le barème de forfait est appliqué |
| Vainqueur par forfait avec un score inférieur : il reçoit les points de victoire **et** de défaite (`poules.php:398-406`) | Points de victoire seulement |
| Ladder : les frags positifs comptent double, les frags négatifs sont ignorés (`ladder.php:4995`, `:5010`) | Cote Elo |
| Un nul en arbre bloque l'avancement (`functions.inc.php:1819`) | Résultat nul refusé à la saisie |
| Pas de byes | Byes calculés et avancés automatiquement |
| Transitions d'état libres pour l'administrateur (`tournois.php:349-363`) | Transitions contrôlées |

## 10. Hors périmètre v1

Forum, news, livre d'or, galerie, téléchargements, liens, sponsors, messagerie ; Glicko ; draft de héros simulé ; mode « cup » Trackmania (finaliste à N points) ; pilotage de serveurs de jeu (M4, Admin-Bot).
