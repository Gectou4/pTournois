# Ladder (`ladder`)

Classement permanent alimenté par des défis en duel. Il n'a ni tours ni fin naturelle : `generate` ne rend rien, `is_complete` devient vrai à la clôture par un organisateur.

## Configuration

| Champ | Défaut | Sens |
|---|---|---|
| `rating_system` | `elo` | seule valeur en v1 ; `glicko2` est réservé |
| `initial_rating` | 1000 | cote de départ (`def_pts` du legacy) |
| `k_factor` | 32 | entier de 1 à 100 |
| `max_diff` | 400 | écart de cote maximal pris en compte |
| `max_open_challenges` | 3 | défis ouverts par participant, reçus et lancés |
| `max_rating_gap` | absent | écart maximal pour lancer un défi |
| `challenge_expiry_hours` | 72 | délai de réponse |
| `rematch_cooldown_hours` | 24 | délai avant de rejouer le même adversaire |
| `inactivity_days` | 30 | délai avant de quitter le classement affiché |

Le legacy n'applique aucune de ces limites. Elles se désactivent avec `null`.

## Inscription

Un ladder accepte des participants tant qu'il est ouvert, même une fois le tournoi démarré. Le mode d'inscription et la capacité s'appliquent. Un participant accepté passe aussitôt à `active`, prend le seed suivant et la cote de départ.

## Défi

```
proposed ──► accepted ──► (rencontre créée, voir domain.md § 5.4)
    │  ▲
    │  └── contre-proposition de date (l'autre camp doit répondre)
    ├──► declined
    ├──► expired
    └──► cancelled (par son auteur)
```

Un défi expire à la première lecture ou écriture qui suit son échéance : aucune tâche planifiée n'est nécessaire. Accepter un défi crée une rencontre `ready`. Une date peut être renégociée avant l'acceptation. Refuser un défi ne change pas la cote. Le score suit la double saisie et la contestation communes à toutes les rencontres.

## Cote Elo

Pour une rencontre entre A et B, de cotes entières `Ra` et `Rb` :

```
d  = borne(Rb − Ra, −max_diff, +max_diff)
Ea = 1 / (1 + 10^(d / 400))
Δ  = arrondi(k_factor × (Sa − Ea))       Sa = 1 victoire, 0,5 nul, 0 défaite
Ra' = Ra + Δ
Rb' = Rb − Δ
```

- **Arrondi** au plus proche ; une moitié exacte s'éloigne de zéro.
- Calcul en IEEE 754 double précision, dans l'ordre écrit, sans fusion multiplication-addition, et un seul arrondi à la fin. Hors `d = 0` et `d = ±400`, aucune valeur entière de `d` ne tombe sur une moitié exacte ; les vecteurs couvrent ces trois cas.
- A est toujours la place 1. Δ n'est calculé qu'une fois : la somme des cotes est donc conservée.
- Une victoire par forfait compte comme une victoire. Un double forfait ne change ni les cotes ni les bilans, mais compte comme activité.
- La longueur de la série et l'écart au score n'influencent pas la cote.

| Ra | Rb | Résultat de A | Δ (K = 32) |
|---|---|---|---|
| 1000 | 1000 | victoire | +16 |
| 1000 | 1000 | nul | 0 |
| 1200 | 1000 | victoire | +8 |
| 1200 | 1000 | défaite | −24 |
| 1000 | 1800 | victoire | +29 |

## Ordre et correction

La cote est le résultat du **rejeu** de toutes les rencontres terminées, triées par numéro de validation croissant. Corriger ou annuler une rencontre conserve son numéro et rejoue la suite. Une implémentation peut stocker la cote courante, à condition d'obtenir le même résultat.

## Classement

Cote décroissante, puis victoires, puis moins de défaites, puis ordre d'inscription.

Un participant sans rencontre terminée depuis au moins `inactivity_days` × 24 heures est `inactive` : il garde sa cote mais quitte le classement affiché. Il y revient à sa prochaine rencontre. La date de référence est une **entrée** du calcul. Un participant qui n'a jamais joué est compté à partir de son inscription.

## Import du legacy

Les points legacy proviennent d'un calcul fautif (frags positifs comptés deux fois, frags négatifs ignorés). L'import en fait la cote de départ de chaque participant, sans rejouer les anciens matchs, qui restent consultables comme historique (`rated = false`).

## Cas limites

- **Défis croisés** : si A défie B alors que B a déjà un défi ouvert vers A, la demande est refusée (`challenge-already-open`).
- **Abandon** : les défis ouverts sont annulés ; la cote reste dans l'historique.
- **Clôture** : les défis ouverts sont annulés ; les rencontres `live` ou `reported` doivent être terminées ou annulées avant.
- **Qualification** : après clôture, `per_group: N` prend les N premiers participants actifs.
