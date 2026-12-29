# 0009 : Cookie de session pour le navigateur, jeton pour les clients

Statut : accepté, 2026-12-24

## Contexte

Le front est commun à trois API, et des outils externes doivent pouvoir appeler l'API.

## Décision

- Navigateur : cookie opaque `ptournois_session`, `HttpOnly`, `Secure`, `SameSite=Lax`. Une écriture dont l'`Origin` n'est pas autorisée est refusée.
- Client : jeton personnel en `Authorization: Bearer`, à portée `read` ou `write`, montré une seule fois.
- `logout` ferme une session. Appelé avec un jeton, il répond `204` sans révoquer ce jeton.
- Réinitialiser un mot de passe oublié ferme toutes les sessions du compte et révoque tous ses jetons (ajout du 27 décembre 2026).
- Changer son mot de passe en étant connecté garde les jetons : l'utilisateur a confirmé son mot de passe actuel et peut révoquer chaque jeton (ajout du 27 décembre 2026).
- Sur une lecture publique, une session ou un jeton invalide est ignoré : la requête est anonyme.
- La base ne conserve que l'empreinte des sessions et des jetons.
- La limite d'inscriptions par adresse compte les comptes créés dans les 15 dernières minutes, dans une table à part : se déconnecter ne la remet pas à zéro. Les lignes plus anciennes sont effacées à l'inscription suivante (ajout du 29 décembre 2026).

## Conséquences

- Pas de JWT : une session ou un jeton se révoque immédiatement.
- Une session ouverte sur une API est valable sur les deux autres.
- Chaque requête authentifiée lit la base.
