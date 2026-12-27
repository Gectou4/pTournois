# Ladder : défis, cotes, correction et annulation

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

# Inscription : l1
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "L-l1-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Ll1-{{run}}"
}
HTTP 201
[Captures]
l1_cookie: cookie "ptournois_session"
l1_player: jsonpath "$.player.id"
l1_account: jsonpath "$.account.id"

# Jeton : l1
POST {{base}}/me/tokens
Cookie: ptournois_session={{l1_cookie}}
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
l1: jsonpath "$.token"

# Inscription : l2
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "L-l2-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Ll2-{{run}}"
}
HTTP 201
[Captures]
l2_cookie: cookie "ptournois_session"
l2_player: jsonpath "$.player.id"
l2_account: jsonpath "$.account.id"

# Jeton : l2
POST {{base}}/me/tokens
Cookie: ptournois_session={{l2_cookie}}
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
l2: jsonpath "$.token"

# Inscription : l3
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "L-l3-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Ll3-{{run}}"
}
HTTP 201
[Captures]
l3_cookie: cookie "ptournois_session"
l3_player: jsonpath "$.player.id"
l3_account: jsonpath "$.account.id"

# Jeton : l3
POST {{base}}/me/tokens
Cookie: ptournois_session={{l3_cookie}}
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
l3: jsonpath "$.token"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu ladder {{run}}",
  "maps": [
    "Carte A",
    "Carte B",
    "Carte C"
  ],
  "options": []
}
HTTP 201
[Captures]
game: jsonpath "$.id"
map1: jsonpath "$.maps[0].id"
map2: jsonpath "$.maps[1].id"
map3: jsonpath "$.maps[2].id"

# Tournoi
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "ladder {{run}}",
  "slug": "ladder-{{run}}",
  "game_id": "{{game}}",
  "participation": "solo",
  "ruleset": {
    "structure": "duel",
    "roster_size": 1,
    "best_of": 1,
    "decision": "games",
    "result_unit": "score"
  },
  "stages": [
    {
      "name": "Ladder",
      "type": "ladder",
      "config": {
        "max_open_challenges": 1
      }
    }
  ]
}
HTTP 201
[Captures]
tournament: jsonpath "$.id"
stage1: jsonpath "$.stages[0].id"

# Tournoi : registration_open
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_open"

# Participant : l1
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{l1_player}}"
}
HTTP 201
[Captures]
e_l1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : l2
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{l2_player}}"
}
HTTP 201
[Captures]
e_l2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Seeds
PUT {{base}}/tournaments/{{tournament}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e_l1}}",
    "{{e_l2}}"
  ]
}
HTTP 200
[Asserts]
jsonpath "$.items" count == 2

# Tournoi : registration_closed
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_closed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_closed"

# Tournoi : in_progress
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "in_progress"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "in_progress"

# Un tiers ne défie personne
POST {{base}}/stages/{{stage1}}/challenges
Authorization: Bearer {{l3}}
Content-Type: application/json
{
  "challenged_entry_id": "{{e_l1}}",
  "proposed_for": "2099-01-01T20:00:00Z"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Inscription pendant le ladder
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{l3}}
Content-Type: application/json
{
  "player_id": "{{l3_player}}"
}
HTTP 201
[Captures]
e_l3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "active"

# Date passée
POST {{base}}/stages/{{stage1}}/challenges
Authorization: Bearer {{l1}}
Content-Type: application/json
{
  "challenged_entry_id": "{{e_l2}}",
  "proposed_for": "2020-01-01T20:00:00Z"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Défi
POST {{base}}/stages/{{stage1}}/challenges
Authorization: Bearer {{l1}}
Content-Type: application/json
{
  "challenged_entry_id": "{{e_l2}}",
  "proposed_for": "2099-01-01T20:00:00Z",
  "message": "Prêt ?"
}
HTTP 201
[Captures]
c1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "proposed"
jsonpath "$.awaiting_entry_id" == "{{e_l2}}"
header "Location" exists

# Défi déjà ouvert
POST {{base}}/stages/{{stage1}}/challenges
Authorization: Bearer {{l2}}
Content-Type: application/json
{
  "challenged_entry_id": "{{e_l1}}",
  "proposed_for": "2099-01-01T20:00:00Z"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "challenge-already-open"

# Trop de défis ouverts
POST {{base}}/stages/{{stage1}}/challenges
Authorization: Bearer {{l3}}
Content-Type: application/json
{
  "challenged_entry_id": "{{e_l1}}",
  "proposed_for": "2099-01-01T20:00:00Z"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "challenge-limit-reached"

# L'auteur n'accepte pas son défi
POST {{base}}/challenges/{{c1}}/responses
Authorization: Bearer {{l1}}
Content-Type: application/json
{
  "action": "accept"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "not-your-turn"

# Un tiers ne répond pas
POST {{base}}/challenges/{{c1}}/responses
Authorization: Bearer {{l3}}
Content-Type: application/json
{
  "action": "accept"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Contre-proposition sans date
POST {{base}}/challenges/{{c1}}/responses
Authorization: Bearer {{l2}}
Content-Type: application/json
{
  "action": "counter"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Contre-proposition
POST {{base}}/challenges/{{c1}}/responses
Authorization: Bearer {{l2}}
Content-Type: application/json
{
  "action": "counter",
  "proposed_for": "2099-01-02T20:00:00Z"
}
HTTP 200
[Asserts]
jsonpath "$.awaiting_entry_id" == "{{e_l1}}"

# Acceptation
POST {{base}}/challenges/{{c1}}/responses
Authorization: Bearer {{l1}}
Content-Type: application/json
{
  "action": "accept"
}
HTTP 200
[Captures]
m1: jsonpath "$.match_id"
[Asserts]
jsonpath "$.state" == "accepted"

# Défi lu
GET {{base}}/challenges/{{c1}}
HTTP 200
[Asserts]
jsonpath "$.match_id" == "{{m1}}"

# Défi déjà conclu
POST {{base}}/challenges/{{c1}}/responses
Authorization: Bearer {{l1}}
Content-Type: application/json
{
  "action": "cancel"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "invalid-transition"

# Rencontre créée
GET {{base}}/matches/{{m1}}
HTTP 200
[Asserts]
jsonpath "$.key" == "D-M1"
jsonpath "$.state" == "ready"

# Résultat
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        3,
        1
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Cotes
GET {{base}}/stages/{{stage1}}/standings
HTTP 200
[Asserts]
jsonpath "$.groups[0].rows[0].rating" == 1016
jsonpath "$.groups[0].rows[2].rating" == 984

# Revanche trop tôt
POST {{base}}/stages/{{stage1}}/challenges
Authorization: Bearer {{l1}}
Content-Type: application/json
{
  "challenged_entry_id": "{{e_l2}}",
  "proposed_for": "2099-01-01T20:00:00Z"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "rematch-too-soon"

# Correction rejouée dans les cotes
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        1,
        3
      ]
    }
  ],
  "reason": "Score inversé"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Cotes corrigées
GET {{base}}/stages/{{stage1}}/standings
HTTP 200
[Asserts]
jsonpath "$.groups[0].rows[0].entry.id" == "{{e_l2}}"

# Annulation de la rencontre
POST {{base}}/matches/{{m1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "cancelled",
  "reason": "Compte partagé"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "cancelled"

# Cotes de départ
GET {{base}}/stages/{{stage1}}/standings
HTTP 200
[Asserts]
jsonpath "$.groups[0].rows[0].rating" == 1000

# Second défi
POST {{base}}/stages/{{stage1}}/challenges
Authorization: Bearer {{l3}}
Content-Type: application/json
{
  "challenged_entry_id": "{{e_l1}}",
  "proposed_for": "2099-01-01T20:00:00Z"
}
HTTP 201
[Captures]
c2: jsonpath "$.id"

# Refus
POST {{base}}/challenges/{{c2}}/responses
Authorization: Bearer {{l1}}
Content-Type: application/json
{
  "action": "decline"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "declined"

# Défis d'un participant
GET {{base}}/stages/{{stage1}}/challenges?entry_id={{e_l3}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 1

# Abandon
POST {{base}}/entries/{{e_l3}}/transitions
Authorization: Bearer {{l3}}
Content-Type: application/json
{
  "to": "withdrawn"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "withdrawn"

# Défi avant la clôture
POST {{base}}/stages/{{stage1}}/challenges
Authorization: Bearer {{l1}}
Content-Type: application/json
{
  "challenged_entry_id": "{{e_l2}}",
  "proposed_for": "2099-01-01T20:00:00Z"
}
HTTP 201
[Captures]
c3: jsonpath "$.id"

# Accepté
POST {{base}}/challenges/{{c3}}/responses
Authorization: Bearer {{l2}}
Content-Type: application/json
{
  "action": "accept"
}
HTTP 200
[Captures]
m2: jsonpath "$.match_id"

# Étape 1 : completed
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Un ladder clos ne se joue plus
POST {{base}}/matches/{{m2}}/start
Authorization: Bearer {{l1}}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "stage-complete"

# Réouverture
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "running"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "running"

# La rencontre se joue de nouveau
POST {{base}}/matches/{{m2}}/start
Authorization: Bearer {{l1}}
HTTP 200
[Asserts]
jsonpath "$.state" == "live"

# Remise à jouer
POST {{base}}/matches/{{m2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "ready"
}
HTTP 200

# Étape 1 : completed
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Disqualifié après la clôture
POST {{base}}/entries/{{e_l2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "disqualified",
  "reason": "Triche"
}
HTTP 200

# Seconde réouverture
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "running"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "running"

# Sa rencontre est perdue par forfait
GET {{base}}/matches/{{m2}}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"
jsonpath "$.outcome" == "forfeit"

# Étape 1 : completed
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Tournoi : completed
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Vainqueur
GET {{base}}/entries/{{e_l1}}
HTTP 200
[Asserts]
jsonpath "$.final_rank" == 1
