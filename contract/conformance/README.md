# Tests de conformité

Suite HTTP indépendante du langage, jouée contre chaque API (Docker nécessaire).

| Fichier | Ce qui est vérifié |
|---|---|
| `01-erreurs.hurl` | erreurs RFC 9457, validation, authentification absente |
| `02-session.hurl` | inscription, cookie, jetons, origine, mots de passe legacy |
| `03-tournoi.hurl` | un tournoi à 4 joueurs, du brouillon au classement : litige, forfait, correction, droits, versions |
| `04-pagination.hurl` | curseurs et unicité |
| `05-equipes.hurl` | équipes, rosters, veto, staff, presets, comptes |
| `06-poules.hurl` | poules puis arbre : qualification, réouverture, disqualification |
| `07-suisse.hurl` | tours générés, annulés, classés |
| `08-ffa.hurl` | heats, tours, classement |
| `09-ladder.hurl` | défis, cotes, correction, annulation |
| `10-inscriptions.hurl` | validation, capacité, pointage, groupes coop |
| `11-gestion.hurl` | profils, catalogue, étapes, seeds, planification |
| `12-mot-de-passe.hurl` | réinitialisation : code à usage unique, sessions fermées, jetons révoqués |
| `13-invitations.hurl` | invitations d'équipe : accord du joueur, refus, annulation, droits |
| `14-participants.hurl` | retrait avant accord, réintégration, capacité, ordre d'une étape |
| `fixtures.sql` | comptes nécessaires, à charger dans une base **de test** (mots de passe publics) |
| `run.sh` | lance Hurl, puis Schemathesis à partir de l'OpenAPI |

## Lancer la suite

Charger `fixtures.sql` avant chaque passage (il contient un code à usage unique), puis, depuis Git Bash ou Linux :

```powershell
sh contract/conformance/run.sh 8091
```

Le premier argument est un port local ou une adresse complète. Ajouter `hurl` ou `schemathesis` pour ne lancer qu'un des deux. `TOKEN` donne un jeton à Schemathesis et `MAX_TIME` limite sa durée (60 s par défaut).

Schemathesis envoie des écritures aléatoires : ne jamais viser une base utile.

## État

Les scénarios Hurl couvrent les 78 opérations.

Les API PHP, Go et Rust passent les quatorze scénarios.
