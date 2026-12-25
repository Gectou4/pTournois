# Inscription : joueur 1
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "s1-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "S1-{{run}}"
}
HTTP 201
[Captures]
j1_cookie: cookie "ptournois_session"
j1_player: jsonpath "$.player.id"

# Jeton : joueur 1
POST {{base}}/me/tokens
Cookie: ptournois_session={{j1_cookie}}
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
j1: jsonpath "$.token"

# Attributs du cookie de session
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "S1-{{run}}",
  "password": "motdepasse-long"
}
HTTP 200
[Asserts]
cookie "ptournois_session[HttpOnly]" exists
cookie "ptournois_session[Secure]" exists
cookie "ptournois_session[SameSite]" == "Lax"
jsonpath "$.player.handle" == "S1-{{run}}"
body not contains "password"

# Courriel déjà pris, sans tenir compte de la casse
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "S1-{{run}}@Conformite.test",
  "password": "motdepasse-long",
  "handle": "Z-{{run}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "already-exists"

# Mauvais mot de passe
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "S1-{{run}}",
  "password": "faux"
}
HTTP 401
[Captures]
refus: jsonpath "$.title"
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 401
jsonpath "$.code" == "invalid-credentials"

# Compte inconnu : même réponse
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "absent-{{run}}",
  "password": "faux"
}
HTTP 401
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 401
jsonpath "$.code" == "invalid-credentials"
jsonpath "$.title" == "{{refus}}"

# Origine étrangère refusée avec un cookie
POST {{base}}/teams
Cookie: ptournois_session={{j1_cookie}}
Origin: https://autre-site.example
Content-Type: application/json
{
  "name": "Pirate {{run}}",
  "tag": "P"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "origin-not-allowed"

# Jeton en lecture seule
POST {{base}}/me/tokens
Authorization: Bearer {{j1}}
Content-Type: application/json
{
  "name": "lecture",
  "scopes": [
    "read"
  ]
}
HTTP 201
[Captures]
lecture: jsonpath "$.token"
lecture_id: jsonpath "$.id"

# Il lit
GET {{base}}/me
Authorization: Bearer {{lecture}}
HTTP 200

# Il n'écrit pas
POST {{base}}/teams
Authorization: Bearer {{lecture}}
Content-Type: application/json
{
  "name": "Lecture {{run}}",
  "tag": "L"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# La valeur du jeton n'est plus montrée
GET {{base}}/me/tokens
Authorization: Bearer {{j1}}
HTTP 200
[Asserts]
body not contains "{{lecture}}"

# Jeton révoqué
DELETE {{base}}/me/tokens/{{lecture_id}}
Authorization: Bearer {{j1}}
HTTP 204

# Il ne fonctionne plus
GET {{base}}/me
Authorization: Bearer {{lecture}}
HTTP 401
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 401
jsonpath "$.code" == "unauthenticated"

# Administration interdite à un joueur
GET {{base}}/accounts
Authorization: Bearer {{j1}}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Déconnexion
POST {{base}}/auth/logout
Cookie: ptournois_session={{j1_cookie}}
HTTP 204

# Session fermée
GET {{base}}/me
Cookie: ptournois_session={{j1_cookie}}
HTTP 401
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 401
jsonpath "$.code" == "unauthenticated"

# Ancien mot de passe (md5), passage 1
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "ancien-md5@conformite.test",
  "password": "l'ancien mot"
}
HTTP 200

# Ancien mot de passe (md5), passage 2
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "ancien-md5@conformite.test",
  "password": "l'ancien mot"
}
HTTP 200

# Ancien mot de passe (argon), passage 1
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "ancien-argon@conformite.test",
  "password": "l'ancien mot"
}
HTTP 200

# Ancien mot de passe (argon), passage 2
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "ancien-argon@conformite.test",
  "password": "l'ancien mot"
}
HTTP 200
