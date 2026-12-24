# pTournois

Racine multi-projets en hommage à **phpTournois**, gestionnaire de tournois de jeux vidéo des années 2000.
Le détail des phases et des décisions est dans [PLAN.md](PLAN.md).

| Dossier | Contenu | État |
|---|---|---|
| `legacy/phpTournois` | L'original, à porter sous PHP 8.5 (submodule) | phase 1 |
| `contract` | Domaine, OpenAPI, schéma, vecteurs et tests communs | phase 2 |
| `tools/legacy-import` | Import des données de phpTournois | phase 2 |
| `api-php` | API Symfony + API Platform | phase 3 |
| `api-rust` | API Axum + sqlx | phase 4 |
| `api-go` | API `net/http` + sqlc | phase 4 |
| `front` | Front SvelteKit | phase 5 |
| `docs/adr` | Décisions d'architecture | en continu |

## Démarrer

Après un clone, récupérer le submodule :

```sh
git submodule update --init
```

Docker suffit ensuite. Pour l'instant, seules les bases de données démarrent :

```sh
docker compose --profile legacy up   # MariaDB
docker compose --profile php up      # PostgreSQL (aussi : rust, go)
```

Les réglages par défaut conviennent au développement local ; pour les changer, copier `.env.example` en `.env`.
