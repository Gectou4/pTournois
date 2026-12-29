# Schéma de référence

Schéma PostgreSQL 17 partagé par les trois API, qui sont interchangeables sur la même base. Les API n'ont pas de migrations propres : toute évolution passe par un nouveau fichier numéroté ici.

| Chemin | Rôle |
|---|---|
| `migrations/NNNN_nom.sql` | migrations, appliquées une seule fois et jamais modifiées ensuite |
| `seeds/presets.sql` | jeux et préréglages, rejouable |
| `migrate.sh` | applique les migrations absentes, puis les données avec `--seed` |
| `tests/constraints.sql` | vérifie que la base refuse les données interdites |

## Utilisation

```powershell
docker compose --profile php up -d --wait api-db
```

```powershell
docker run --rm --network ptournois_default -v "${PWD}/contract/db:/db:ro" -e PGHOST=api-db -e PGUSER=ptournois -e PGPASSWORD=ptournois -e PGDATABASE=ptournois postgres:17-alpine sh /db/migrate.sh --seed
```

Pour les tests de contraintes, remplacer `sh /db/migrate.sh --seed` par `psql -f /db/tests/constraints.sql`.

## Conventions

- Identifiants UUID v7 générés par l'application ; dates en `timestamptz`.
- Énumérations en `text` avec `CHECK` ([ADR 0004](../../docs/adr/0004-schema-postgresql-partage.md)).
- `ruleset`, `config` et `qualification` sont en `jsonb`. Leur forme est définie dans [openapi.yaml](../openapi.yaml) et validée par l'application.
- `version` sert de verrou optimiste : l'application l'incrémente à chaque écriture.
- `updated_at` est tenu à jour par l'application, sans trigger.

## Migrations

| Fichier | Objet |
|---|---|
| `0001_initial` | schéma complet |
| `0002_auto_forfeit` | distingue un forfait dû à un retrait |
| `0003_invitations_registrations` | invitations d'équipe ; inscriptions récentes par adresse, effacées par l'API après 15 minutes |

## Ce que la base ne vérifie pas

Ces règles restent à la charge des API : transitions d'état, capacité, taille du roster, absence de cycle dans l'arbre au-delà d'un match, cohérence entre score et manches, et configuration figée après le démarrage.
