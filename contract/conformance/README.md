# Tests de conformité

Suite HTTP indépendante du langage, jouée contre chaque API (Docker nécessaire).

| Fichier | Ce qui est vérifié |
|---|---|
| `01-erreurs.hurl` | erreurs RFC 9457, validation, authentification absente |
| `02-session.hurl` | inscription, cookie, jetons, origine, mots de passe legacy |
| `03-tournoi.hurl` | un tournoi à 4 joueurs, du brouillon au classement : litige, forfait, correction, droits, versions |
| `04-pagination.hurl` | curseurs et unicité |
| `fixtures.sql` | comptes nécessaires, à charger dans une base **de test** (mots de passe publics) |
| `run.sh` | lance Hurl, puis Schemathesis à partir de l'OpenAPI |

## Lancer la suite

Charger `fixtures.sql`, puis, depuis Git Bash ou Linux :

```powershell
sh contract/conformance/run.sh 8091
```

Le premier argument est un port local ou une adresse complète. Ajouter `hurl` ou `schemathesis` pour ne lancer qu'un des deux. `TOKEN` donne un jeton à Schemathesis et `MAX_TIME` limite sa durée (60 s par défaut).

Schemathesis envoie des écritures aléatoires : ne jamais viser une base utile.

## État

Aucune API n'existe encore : les scénarios n'ont pas été joués contre une vraie implémentation. Leur syntaxe, leurs routes, leurs corps de requête et leurs statuts ont été contrôlés contre l'OpenAPI. Ils couvrent 28 opérations sur 72 ; les équipes, les autres formats, le veto et les défis restent à écrire avec la première API.
