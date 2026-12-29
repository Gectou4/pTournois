# Invitations d'équipe : un joueur qui a un compte ne devient membre qu'avec son accord

# Connexion : administrateur
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "admin@conformite.test",
  "password": "conformite-admin"
}
HTTP 200
[Captures]
admin_cookie: cookie "ptournois_session"

# Jeton : administrateur
POST {{base}}/me/tokens
Cookie: ptournois_session={{admin_cookie}}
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
admin: jsonpath "$.token"

# Inscription : cap
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "V-cap-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Vcap-{{run}}"
}
HTTP 201
[Captures]
cap_cookie: cookie "ptournois_session"
cap_player: jsonpath "$.player.id"
cap_account: jsonpath "$.account.id"

# Jeton : cap
POST {{base}}/me/tokens
Cookie: ptournois_session={{cap_cookie}}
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
cap: jsonpath "$.token"

# Inscription : joueur
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "V-joueur-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Vjoueur-{{run}}"
}
HTTP 201
[Captures]
joueur_cookie: cookie "ptournois_session"
joueur_player: jsonpath "$.player.id"
joueur_account: jsonpath "$.account.id"

# Jeton : joueur
POST {{base}}/me/tokens
Cookie: ptournois_session={{joueur_cookie}}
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
joueur: jsonpath "$.token"

# Inscription : tiers
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "V-tiers-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Vtiers-{{run}}"
}
HTTP 201
[Captures]
tiers_cookie: cookie "ptournois_session"
tiers_player: jsonpath "$.player.id"
tiers_account: jsonpath "$.account.id"

# Jeton : tiers
POST {{base}}/me/tokens
Cookie: ptournois_session={{tiers_cookie}}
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
tiers: jsonpath "$.token"

# Joueur sans compte : invite
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Vinvite-{{run}}"
}
HTTP 201
[Captures]
invite_player: jsonpath "$.id"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu invitations {{run}}",
  "maps": [
    "Carte A"
  ],
  "options": []
}
HTTP 201
[Captures]
game: jsonpath "$.id"

# Équipe
POST {{base}}/teams
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "name": "Équipe {{run}}",
  "tag": "V"
}
HTTP 201
[Captures]
team: jsonpath "$.id"

# Ajout direct refusé : le joueur a un compte
POST {{base}}/teams/{{team}}/members
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{joueur_player}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "invitation-required"

# Un joueur sans compte s'ajoute directement
POST {{base}}/teams/{{team}}/members
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{invite_player}}"
}
HTTP 201

# Le capitaine s'ajoute lui-même pour un jeu
POST {{base}}/teams/{{team}}/members
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{cap_player}}",
  "game_id": "{{game}}",
  "role": "captain"
}
HTTP 201

# Un joueur sans compte ne peut pas accepter : pas d'invitation
POST {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{invite_player}}"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Un tiers n'invite pas
POST {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{tiers}}
Content-Type: application/json
{
  "player_id": "{{joueur_player}}"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Inviter
POST {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{joueur_player}}",
  "role": "substitute"
}
HTTP 201
[Captures]
i1: jsonpath "$.id"
[Asserts]
jsonpath "$.team.id" == "{{team}}"
jsonpath "$.player.id" == "{{joueur_player}}"
jsonpath "$.role" == "substitute"
jsonpath "$.game_id" == null

# Déjà invité
POST {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{joueur_player}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "already-exists"

# Un invité n'est pas encore membre
GET {{base}}/teams/{{team}}/members
HTTP 200
[Asserts]
jsonpath "$.items[*].player.id" not contains "{{joueur_player}}"

# Invitations de l'équipe
GET {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{cap}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 1
jsonpath "$.items[0].id" == "{{i1}}"

# Un tiers ne voit pas les invitations de l'équipe
GET {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{tiers}}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Mes invitations
GET {{base}}/me/invitations
Authorization: Bearer {{joueur}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 1
jsonpath "$.items[0].team.id" == "{{team}}"

# Rien pour un tiers
GET {{base}}/me/invitations
Authorization: Bearer {{tiers}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 0

# Le capitaine n'accepte pas à la place du joueur
POST {{base}}/invitations/{{i1}}/accept
Authorization: Bearer {{cap}}
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Un tiers ne supprime pas l'invitation
DELETE {{base}}/invitations/{{i1}}
Authorization: Bearer {{tiers}}
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Refuser
DELETE {{base}}/invitations/{{i1}}
Authorization: Bearer {{joueur}}
HTTP 204

# Une invitation refusée ne s'accepte plus
POST {{base}}/invitations/{{i1}}/accept
Authorization: Bearer {{joueur}}
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Inviter de nouveau
POST {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{joueur_player}}"
}
HTTP 201
[Captures]
i2: jsonpath "$.id"

# Le capitaine annule
DELETE {{base}}/invitations/{{i2}}
Authorization: Bearer {{cap}}
HTTP 204

# Dernière invitation
POST {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{joueur_player}}",
  "role": "member"
}
HTTP 201
[Captures]
i3: jsonpath "$.id"

# Accepter
POST {{base}}/invitations/{{i3}}/accept
Authorization: Bearer {{joueur}}
HTTP 200
[Captures]
member: jsonpath "$.id"
[Asserts]
jsonpath "$.player.id" == "{{joueur_player}}"
jsonpath "$.role" == "member"
jsonpath "$.active" == true

# L'invitation a disparu
GET {{base}}/me/invitations
Authorization: Bearer {{joueur}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 0

# Le joueur est membre
GET {{base}}/teams/{{team}}/members
HTTP 200
[Asserts]
jsonpath "$.items[*].player.id" contains "{{joueur_player}}"

# Déjà membre
POST {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{joueur_player}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "already-exists"

# Le joueur quitte l'équipe
DELETE {{base}}/teams/{{team}}/members/{{member}}
Authorization: Bearer {{joueur}}
HTTP 204

# Invité avant la dissolution
POST {{base}}/teams/{{team}}/invitations
Authorization: Bearer {{cap}}
Content-Type: application/json
{
  "player_id": "{{joueur_player}}"
}
HTTP 201
[Captures]
i4: jsonpath "$.id"

# Dissoudre l'équipe
DELETE {{base}}/teams/{{team}}
Authorization: Bearer {{cap}}
HTTP 204

# Ses invitations sont supprimées
POST {{base}}/invitations/{{i4}}/accept
Authorization: Bearer {{joueur}}
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Sans session
GET {{base}}/me/invitations
HTTP 401
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 401
jsonpath "$.code" == "unauthenticated"
