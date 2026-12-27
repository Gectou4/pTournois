# Réinitialisation du mot de passe. Le code de fixtures.sql ne sert qu'une fois : recharger le fichier avant chaque passage.

# Connexion avec l'ancien mot de passe
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "oubli@conformite.test",
  "password": "conformite-admin"
}
HTTP 200
[Captures]
cookie: cookie "ptournois_session"

# Jeton créé avant la réinitialisation
POST {{base}}/me/tokens
Cookie: ptournois_session={{cookie}}
Content-Type: application/json
{
  "name": "conformité",
  "scopes": [
    "read",
    "write"
  ]
}
HTTP 201
[Captures]
jeton: jsonpath "$.token"

# Il fonctionne
GET {{base}}/me
Authorization: Bearer {{jeton}}
HTTP 200

# Choisir un nouveau mot de passe
POST {{base}}/auth/password-resets/confirm
Content-Type: application/json
{
  "token": "conformite-code-de-reinitialisation",
  "password": "motdepasse-long"
}
HTTP 204

# Le jeton est révoqué
GET {{base}}/me
Authorization: Bearer {{jeton}}
HTTP 401
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 401
jsonpath "$.code" == "unauthenticated"

# La session est fermée
GET {{base}}/me
Cookie: ptournois_session={{cookie}}
HTTP 401
[Asserts]
jsonpath "$.code" == "unauthenticated"

# Le code ne sert qu'une fois
POST {{base}}/auth/password-resets/confirm
Content-Type: application/json
{
  "token": "conformite-code-de-reinitialisation",
  "password": "motdepasse-long"
}
HTTP 422
[Asserts]
jsonpath "$.code" == "validation-failed"

# L'ancien mot de passe est refusé
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "oubli@conformite.test",
  "password": "conformite-admin"
}
HTTP 401
[Asserts]
jsonpath "$.code" == "invalid-credentials"

# Le nouveau est accepté
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "oubli@conformite.test",
  "password": "motdepasse-long"
}
HTTP 200
[Captures]
nouveau_cookie: cookie "ptournois_session"

# Aucun jeton ne reste
GET {{base}}/me/tokens
Cookie: ptournois_session={{nouveau_cookie}}
HTTP 200
[Asserts]
body not contains "conformité"
