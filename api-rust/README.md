# API Rust

API du [contrat commun](../contract/README.md) en Rust 1.100 : Axum, sqlx et PostgreSQL. Elle partage le schéma des API PHP et Go.

## Démarrer

Depuis la racine du dépôt, avec Docker :

```powershell
docker compose --profile rust up --build
```

L'API répond sur <http://localhost:8092/v1/health>. Les migrations de `contract/db` et les données fournies s'appliquent avant son démarrage.

Le premier administrateur se crée en deux temps : inscription par `POST /v1/auth/register`, puis

```powershell
docker compose exec api-rust ptournois grant-role courriel@example.org
```

L'API n'envoie aucun courriel. Pour un mot de passe oublié, l'administrateur crée un code et le transmet :

```powershell
docker compose exec api-rust ptournois password-reset courriel@example.org
```

Utiliser ce code ferme toutes les sessions du compte et révoque tous ses jetons.

Les réglages sont dans [.env.example](../.env.example) : ports, origines autorisées, limite d'essais de connexion. `RUST_LOG` règle le détail des journaux.

## État

| Partie | État |
|---|---|
| Moteur de formats | fait : tous les vecteurs passent, en mémoire et à travers PostgreSQL ; compile en WebAssembly |
| Opérations du contrat | 78 sur 78 ; un test échoue s'il en manque une |
| WebSocket | non commencé (facultatif) |

## Organisation

| Crate | Rôle |
|---|---|
| `domain` | identifiants typés, états, réglages et refus ; aucune entrée ni sortie |
| `bracket` | moteur de formats, sans horloge, base ni hasard ([ADR 0001](../docs/adr/0001-moteur-pur-et-deterministe.md)) |
| `store` | règles du tournoi et requêtes PostgreSQL |
| `api` | HTTP : contrat, sessions, droits et une fonction par opération |

- **Le contrat est embarqué.** `build.rs` convertit `contract/openapi.yaml` ; l'API y lit les chemins, l'accès de chaque opération et les schémas qui valident les entrées. Aucun schéma n'est recopié en Rust.
- **Les états sont dans les types.** `Locked<Tournament>` prouve que la ligne du tournoi est verrouillée. `running()` et `not_started()` en tirent les seules valeurs que les écritures acceptent : oublier le contrôle ne compile pas.
- **Les requêtes sont vérifiées à la compilation** contre le vrai schéma. Le cache `.sqlx` permet de compiler sans base.

## Déroulement d'une requête

1. `routes` trouve l'opération ; `Call::accept` contrôle l'origine, l'identité et la portée du jeton.
2. La fonction verrouille le tournoi, puis contrôle les droits, le corps, la version et l'état, dans cet ordre.
3. `store` charge l'étape, applique l'opération avec le moteur et n'écrit que les rencontres modifiées.

Les échéances (score resté sans réponse, défi expiré) s'appliquent à la première requête qui suit : aucune tâche planifiée n'est nécessaire.

## Tests

Tout se joue dans une image, sans Rust sur la machine. Elle contient les sources : la reconstruire après une modification.

```powershell
docker build --target check -t ptournois-rust-check -f api-rust/Dockerfile .
```

```powershell
docker run --rm ptournois-rust-check cargo test --workspace
```

```powershell
docker run --rm ptournois-rust-check cargo clippy --workspace --all-targets -- -D warnings
```

```powershell
docker run --rm ptournois-rust-check cargo fmt --check
```

```powershell
docker run --rm ptournois-rust-check cargo build -p bracket --target wasm32-unknown-unknown
```

Les vecteurs à travers PostgreSQL et la suite de conformité, anonyme puis avec un jeton administrateur, se jouent sur une pile jetable (Git Bash sous Windows) :

```sh
sh api-rust/tests/conformance.sh
```

Deux volumes gardent la compilation entre deux passages : `ptournois-rust-check-target` et `ptournois-rust-check-registry`.

### Après avoir changé une requête SQL

Le cache `.sqlx` se régénère avec [sqlx-cli](https://crates.io/crates/sqlx-cli) et une base migrée, depuis `api-rust` :

```sh
DATABASE_URL=postgresql://ptournois:ptournois@127.0.0.1:54320/ptournois cargo sqlx prepare --workspace -- --all-targets
```
