# pTournois

Racine multi-projets en hommage à **phpTournois**, gestionnaire de tournois de jeux vidéo des années 2000.
Le détail des phases et des décisions est dans [PLAN.md](PLAN.md).

| Dossier | Contenu | État |
|---|---|---|
| `legacy/phpTournois` | L'original, sous PHP 8.5 et Docker (submodule) | fait, port 8090 |
| `contract` | Domaine, OpenAPI, schéma, vecteurs et tests communs | phase 2 |
| `tools/legacy-import` | Import des données de phpTournois | phase 2 |
| `api-php` | API Symfony + API Platform | phase 3 : 73 opérations sur 73, port 8091 |
| `api-rust` | API Axum + sqlx | phase 4 : 73 opérations sur 73, port 8092 |
| `api-go` | API `net/http` + sqlc | phase 4 : 73 opérations sur 73, port 8093 |
| `front` | Front SvelteKit | phase 5 |
| `docs/adr` | Décisions d'architecture | en continu |

## Démarrer

Le profil `legacy` demande le submodule :

```sh
git submodule update --init
```

Docker suffit ensuite :

```sh
docker compose --profile legacy up   # phpTournois, http://localhost:8090
docker compose --profile php up      # API PHP et PostgreSQL, http://localhost:8091/v1/health
docker compose --profile rust up     # API Rust et PostgreSQL, http://localhost:8092/v1/health
docker compose --profile go up       # API Go et PostgreSQL, http://localhost:8093/v1/health
```

Le mot de passe du compte `admin` de phpTournois s'affiche dans les journaux au premier démarrage.

Les réglages par défaut conviennent au développement local ; pour les changer, copier `.env.example` en `.env`.

## Licence

pTournois est un logiciel libre, distribué sous licence GNU General Public License, version 2 ou
(à votre choix) toute version ultérieure (`GPL-2.0-or-later`), comme phpTournois. Il est fourni
sans aucune garantie. Texte complet : [LICENSE](LICENSE).
