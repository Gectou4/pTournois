# Import legacy

Copie une base phpTournois (MariaDB) dans le schéma pTournois (PostgreSQL). La base d'origine est lue sans être modifiée. Tout passe dans une seule transaction : en cas d'erreur, rien n'est écrit.

## Utilisation

La base legacy doit être à niveau (démarrer une fois le conteneur `legacy`) et le schéma cible créé ([contract/db](../../contract/db/README.md)).

```powershell
docker build -t ptournois-legacy-import tools/legacy-import
```

```powershell
docker run --rm --network ptournois_default -e LEGACY_USER=phptournois -e LEGACY_PASSWORD=phptournois -e TARGET_USER=ptournois -e TARGET_PASSWORD=ptournois ptournois-legacy-import --dry-run
```

Relire le rapport, puis relancer sans `--dry-run`. Un second import dans la même base est refusé.

| Réglage | Défaut |
|---|---|
| `LEGACY_DSN` | `mysql:host=legacy-db;dbname=phptournois;charset=utf8mb4` |
| `TARGET_DSN` | `pgsql:host=api-db;dbname=ptournois` |
| `--prefix=` | `phpt_` |
| `DEBUG=1` | affiche la trace d'une erreur |

## Ce qui est repris

| Legacy | Résultat |
|---|---|
| Joueurs, équipes, membres | comptes, joueurs, équipes ; textes réparés (UTF-8 encodé deux fois, entités HTML) |
| Mots de passe | empreintes conservées, voir l'[ADR 0007](../../docs/adr/0007-import-legacy.md) |
| Jeux et cartes | complètent le catalogue existant |
| Tournois | participants, étapes, rencontres, manches ; classements de poule recalculés |
| Ladders | points repris comme cote de départ ; matchs validés gardés en historique, hors cote |

Le rapport « À vérifier » liste tout ce qui a été ignoré, corrigé ou renommé, et les rangs de poule qui changent.

## Limites

- Non repris : actualités, forum, messages, commentaires, galerie, serveurs, avatars, fichiers de matchs, manches et cartes imposées par tour.
- Le legacy ne fige pas les rosters : les membres actifs du jour de l'import sont utilisés, et `roster_size` vaut 1.
- Un nombre pair de manches, interdit en arbre, est augmenté de un.
- Les poules ou finales pas encore lancées sont à régénérer.
- Les dates de match du ladder n'ont pas de fuseau : elles sont lues en UTC.

## Tests

`tests/run.sh` crée des bases jetables, y joue des tournois avec le vrai code d'avancement du legacy, importe, puis compare (environ 20 s).

```powershell
sh tools/legacy-import/tests/run.sh
```
