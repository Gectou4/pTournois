# 0007 : Reprise des données et des mots de passe legacy

Statut : accepté, 2026-12-24

## Contexte

Les comptes phpTournois ont une empreinte MD5 ou argon2id. Le MD5 porte sur `addslashes(mot de passe)`, héritage des `magic_quotes`. L'argon2id porte sur la vraie saisie (`include/security.inc.php`).

## Décision

- `password_algo` vaut `argon2id`, `bcrypt` ou `legacy_md5`.
- Pour `legacy_md5`, l'API compare l'empreinte à `md5(addslashes(mot de passe))` en temps constant. `addslashes` fait précéder `'`, `"`, `\` et l'octet nul d'un antislash (l'octet nul devient `\0`).
- Après une connexion réussie, l'API remplace une empreinte `legacy_md5` ou `bcrypt` par de l'argon2id.
- L'import est un outil PHP séparé, exécuté une fois, dans une seule transaction. Il lit la base legacy sans la modifier.
- Les résultats sont repris tels quels et les classements de poule recalculés avec le barème legacy.

## Conséquences

- Personne ne doit réinitialiser son mot de passe, sauf les comptes sans empreinte.
- Les empreintes MD5 restent en base jusqu'à la première connexion. Supprimer celles des comptes jamais revenus reste à décider.
- Quelques rangs changent là où le legacy comptait mal un forfait : le rapport d'import les liste.
