# Vecteurs de test

Cas JSON que les moteurs PHP, Rust et Go doivent tous reproduire à l'identique, ordre compris.

| Chemin | Contenu |
|---|---|
| `seeding/`, `ladder/elo.json` | tables de cas pour les fonctions isolées |
| `<format>/*.json` | scénarios : une suite d'opérations sur une étape |
| `vector.schema.json` | forme des fichiers |
| `reference/` | modèle de référence en Python, qui produit les vecteurs |
| `check.py` | contrôle indépendant : n'utilise pas le modèle de référence |

## Lire un scénario

`entries` donne les participants par seed. Chaque élément de `steps` applique une opération à l'état courant :

| `op` | Entrées | `expect` |
|---|---|---|
| `generate` | – | `matches` : rencontres créées (tour suivant en suisse et FFA) |
| `record` | `match`, `result` | `matches` : **toutes** les rencontres modifiées, dans l'ordre de génération |
| `withdraw` | `entry` | `matches` : idem ; un retrait peut ne rien modifier |
| `standings` | – | `groups` : lignes ordonnées |
| `is_complete` | – | `complete` |
| `qualifiers` | `rule` | `entries`, dans l'ordre |

- `expect.error` indique un refus ; l'état ne change pas.
- `result.games` : une liste par manche, une valeur par place, `null` pour non classé. `result.forfeit` : numéros des places forfaites.
- Dans une place, `entry` vaut `null` si l'occupant est inconnu et `"empty"` si la place restera vide.
- Le ladder est particulier : `record` donne aussi `entries` et `completed_at`, ou `cancelled: true`, et attend `ratings`. Réutiliser une clé corrige la rencontre à sa position d'origine. `standings` reçoit `as_of` et `joined_at`.

## Modifier les règles

1. Modifier `contract/formats/`, puis `reference/engine.py` ou les cas de `reference/generate.py`.
2. Régénérer et contrôler :

```powershell
python contract/vectors/reference/generate.py; python contract/vectors/check.py
```

`generate.py --check` signale des fichiers périmés sans rien écrire. Les deux scripts n'utilisent que la bibliothèque standard de Python 3.11.

L'énumération complète des appariements suisses est limitée à 10 participants. Au-delà, le contrôleur vérifie seulement l'absence de revanche (sans seuils), pas l'ordre exact des paires.
