# API PHP

API de référence du [contrat commun](../contract/README.md) : PHP 8.6, Symfony 8.2 et API Platform 5.1.

## Démarrer

Depuis la racine du dépôt, avec Docker :

```powershell
docker compose --profile php up --build
```

L'API répond sur <http://localhost:8091/v1/health>. Les migrations de `contract/db` et les données fournies s'appliquent avant son démarrage.

Le premier administrateur se crée en deux temps : inscription par `POST /v1/auth/register`, puis

```powershell
docker compose exec api-php php bin/console app:grant-role courriel@example.org
```

L'API n'envoie aucun courriel. Pour un mot de passe oublié, l'administrateur crée un code et le transmet :

```powershell
docker compose exec api-php php bin/console app:password-reset courriel@example.org
```

Utiliser ce code ferme toutes les sessions du compte et révoque tous ses jetons.

Les réglages sont dans [.env.example](../.env.example) : ports, origines autorisées, limite d'essais de connexion.

## État

| Partie | État |
|---|---|
| Moteur de formats | fait : les 123 vecteurs passent, en mémoire et à travers la base |
| Image Docker, base, erreurs, sessions, jetons | fait |
| Opérations du contrat | 78 sur 78 ; `ContractTest` échoue s'il en manque une |

## Organisation

| Dossier | Rôle |
|---|---|
| `src/Engine` | moteur de formats, sans dépendance |
| `src/Api` | une classe par ressource ; chaque méthode porte le nom d'un `operationId` du contrat |
| `src/Http` | contrat, erreurs, pagination, règles communes |
| `src/Auth` | sessions, jetons, mots de passe |
| `src/Tournament` | droits, états, participants, étapes et rencontres |
| `src/Team` | droits sur une équipe |
| `src/Db` | accès PostgreSQL par Doctrine DBAL |

- **API Platform** déclare et distribue les opérations. Les entrées sont validées directement par `contract/openapi.yaml`, lu au démarrage : aucun schéma n'est recopié en PHP.
- **Doctrine** sert d'accès SQL, sans ORM : le schéma appartient à `contract/db` et les classements demandent du SQL.

## Déroulement d'un tournoi

- Chaque écriture verrouille d'abord la ligne du tournoi : deux arbitres ne se croisent pas.
- `StageStore` charge l'étape, applique l'opération avec le moteur, puis n'écrit que les rencontres modifiées. `live`, `reported` et `disputed` n'existent qu'en base : pour le moteur, la rencontre est prête.
- `Competition` porte les règles qui touchent plusieurs lignes : clôture, réouverture, correction, retrait.
- `LadderStore` rejoue toutes les rencontres à chaque résultat, comme le demande le contrat.
- `Deadlines` applique les échéances (score resté sans réponse, défi expiré) à la première requête qui suit. Aucune tâche planifiée n'est nécessaire.
- Un ladder se joue sans arbitre : ses participants lancent eux-mêmes leurs rencontres.

## Moteur

Le moteur n'utilise ni Symfony, ni base, ni horloge, ni hasard ([ADR 0001](../docs/adr/0001-moteur-pur-et-deterministe.md)).

- `StageFactory` crée une étape. Toutes suivent `StageEngine` : `generate`, `record`, `withdraw`, `standings`, `isComplete`, `qualifiers`.
- `Ladder` est à part : ses rencontres viennent des défis, et son classement dépend d'une date donnée en paramètre.
- `snapshot` et `restore` relisent une étape enregistrée sans la régénérer. Un arbre importé garde ainsi ses propres liens.
- Une opération refusée lève `EngineException` et laisse l'état intact.
- `SwissPairing` trouve l'appariement attendu sans retour arrière. Un tour à 256 participants a pris 231 ms au plus sur la machine de développement.

## Tests

Depuis la racine du dépôt. L'image contient les sources : la reconstruire après une modification.

```powershell
docker build --target test -t ptournois-php-test -f api-php/Dockerfile .
```

```powershell
docker run --rm ptournois-php-test composer test
```

```powershell
docker run --rm ptournois-php-test composer stan
```

`VectorsTest` joue chaque scénario deux fois : en mémoire, puis en relisant l'étape après chaque opération.

Les tests en base et la suite de conformité se jouent sur une pile jetable, sans toucher à la base de développement (Git Bash sous Windows) :

```sh
sh api-php/tests/conformance.sh hurl
```

### Comparaison avec le modèle de référence

`tests/Fuzz/generate.py` produit des scénarios aléatoires avec le modèle Python du contrat ; le moteur PHP doit rendre les mêmes résultats. Arguments : dossier de sortie, nombre, graine.

```powershell
python api-php/tests/Fuzz/generate.py "$env:TEMP/ptournois-fuzz" 500 1
```

```powershell
docker run --rm -v "$env:TEMP/ptournois-fuzz:/fuzz" -e VECTORS_DIR=/fuzz ptournois-php-test vendor/bin/phpunit --filter testScenario
```
