# API Go

API du [contrat commun](../contract/README.md) en Go 1.27 : `net/http`, sqlc et pgx, dans un binaire unique sur une image distroless.

## Démarrer

Depuis la racine du dépôt, avec Docker :

```sh
docker compose --profile go up --build
```

L'API répond sur <http://localhost:8093/v1/health>. Les migrations de `contract/db` s'appliquent avant son démarrage.

Le premier administrateur s'inscrit par `POST /v1/auth/register`, puis reçoit son rôle :

```sh
docker compose exec api-go /api grant-role courriel@example.org
```

L'API n'envoie aucun courriel. Pour un mot de passe oublié, l'administrateur crée un code et le transmet :

```sh
docker compose exec api-go /api password-reset courriel@example.org
```

Les réglages sont dans [.env.example](../.env.example).

## Organisation

| Dossier | Rôle |
|---|---|
| `cmd/api` | serveur et commandes d'administration |
| `internal/engine` | moteur de formats, sans base, horloge ni hasard |
| `internal/competition` | règles d'un tournoi, enregistrement des étapes, ladder, échéances |
| `internal/httpapi` | un handler par `operationId` ; le démarrage échoue s'il en manque un |
| `internal/contract` | validation des requêtes par `contract/openapi.yaml` |
| `internal/auth` | sessions, jetons, mots de passe |
| `internal/db` | requêtes SQL et code produit par sqlc |

Toute écriture d'un tournoi passe par `competition.Service.Change`, qui verrouille sa ligne et applique d'abord les échéances dépassées.

## Tests

Format, analyse statique, code sqlc à jour et tests avec `-race` :

```sh
docker build --target test -t ptournois-go-test -f api-go/Dockerfile .
docker run --rm ptournois-go-test
```

Vecteurs à travers PostgreSQL, Hurl, puis Schemathesis sans et avec un jeton d'administrateur, sur une pile jetable :

```sh
sh api-go/scripts/conformance.sh
```

Après une modification de `internal/db/queries`, lancer `sqlc generate` (1.32.0) dans `api-go`.
