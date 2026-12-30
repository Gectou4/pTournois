# Participants : retrait avant accord, réintégration, capacité, ordre d'une étape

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

# Inscription : q1
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "Q-q1-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Qq1-{{run}}"
}
HTTP 201
[Captures]
q1_cookie: cookie "ptournois_session"
q1_player: jsonpath "$.player.id"
q1_account: jsonpath "$.account.id"

# Jeton : q1
POST {{base}}/me/tokens
Cookie: ptournois_session={{q1_cookie}}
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
q1: jsonpath "$.token"

# Inscription : q2
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "Q-q2-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Qq2-{{run}}"
}
HTTP 201
[Captures]
q2_cookie: cookie "ptournois_session"
q2_player: jsonpath "$.player.id"
q2_account: jsonpath "$.account.id"

# Jeton : q2
POST {{base}}/me/tokens
Cookie: ptournois_session={{q2_cookie}}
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
q2: jsonpath "$.token"

# Joueur sans compte : q3
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Qq3-{{run}}"
}
HTTP 201
[Captures]
q3_player: jsonpath "$.id"

# Joueur sans compte : q4
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Qq4-{{run}}"
}
HTTP 201
[Captures]
q4_player: jsonpath "$.id"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu participants {{run}}",
  "maps": [
    "Carte A"
  ],
  "options": []
}
HTTP 201
[Captures]
game: jsonpath "$.id"

# Tournoi : attente
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "attente {{run}}",
  "slug": "attente-{{run}}",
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
      "name": "Arbre",
      "type": "single_elimination"
    }
  ],
  "registration_mode": "approval",
  "capacity": 2
}
HTTP 201
[Captures]
w: jsonpath "$.id"
w_stage: jsonpath "$.stages[0].id"

# Tournoi : registration_open
POST {{base}}/tournaments/{{w}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_open"

# Demande à valider
POST {{base}}/tournaments/{{w}}/entries
Authorization: Bearer {{q1}}
Content-Type: application/json
{
  "player_id": "{{q1_player}}"
}
HTTP 201
[Captures]
w1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "pending"

# Un autre joueur ne la retire pas
POST {{base}}/entries/{{w1}}/transitions
Authorization: Bearer {{q2}}
Content-Type: application/json
{
  "to": "withdrawn"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Le joueur retire sa demande
POST {{base}}/entries/{{w1}}/transitions
Authorization: Bearer {{q1}}
Content-Type: application/json
{
  "to": "withdrawn"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "withdrawn"

# Première place
POST {{base}}/tournaments/{{w}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q3_player}}"
}
HTTP 201
[Captures]
w3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Seconde place
POST {{base}}/tournaments/{{w}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q2_player}}"
}
HTTP 201
[Captures]
w2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Liste d'attente
POST {{base}}/tournaments/{{w}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q4_player}}"
}
HTTP 201
[Captures]
w4: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "waitlisted"

# Quitter la liste d'attente
POST {{base}}/entries/{{w4}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "withdrawn"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "withdrawn"

# Tournoi : reintegration
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "reintegration {{run}}",
  "slug": "reintegration-{{run}}",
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
      "name": "Arbre",
      "type": "single_elimination"
    }
  ]
}
HTTP 201
[Captures]
t: jsonpath "$.id"
t_stage: jsonpath "$.stages[0].id"

# Tournoi : registration_open
POST {{base}}/tournaments/{{t}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_open"

# Participant : q1
POST {{base}}/tournaments/{{t}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q1_player}}"
}
HTTP 201
[Captures]
e1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : q2
POST {{base}}/tournaments/{{t}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q2_player}}"
}
HTTP 201
[Captures]
e2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : q3
POST {{base}}/tournaments/{{t}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q3_player}}"
}
HTTP 201
[Captures]
e3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : q4
POST {{base}}/tournaments/{{t}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q4_player}}"
}
HTTP 201
[Captures]
e4: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Tournoi : registration_closed
POST {{base}}/tournaments/{{t}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_closed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_closed"

# Tournoi : in_progress
POST {{base}}/tournaments/{{t}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "in_progress"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "in_progress"

# Annuler la génération
POST {{base}}/stages/{{t_stage}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "pending"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "pending"

# Ordre choisi
PUT {{base}}/stages/{{t_stage}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e1}}",
    "{{e2}}",
    "{{e3}}",
    "{{e4}}"
  ]
}
HTTP 200

# Disqualifier avant la génération
POST {{base}}/entries/{{e2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "disqualified",
  "reason": "Essai"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "disqualified"

# Générer sans ce participant
POST {{base}}/stages/{{t_stage}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "ready"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "ready"

# Il ne joue pas
GET {{base}}/stages/{{t_stage}}/seeds
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 3

# Il ne revient pas dans une étape déjà générée
POST {{base}}/entries/{{e2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "active"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "stage-locked"

# Annuler cette génération
POST {{base}}/stages/{{t_stage}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "pending"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "pending"

# Annuler la disqualification
POST {{base}}/entries/{{e2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "active"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "active"

# Il revient en fin de liste
GET {{base}}/stages/{{t_stage}}/seeds
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 4
jsonpath "$.items[3].entry.id" == "{{e2}}"

# L'organisateur le replace
PUT {{base}}/stages/{{t_stage}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e1}}",
    "{{e2}}",
    "{{e3}}",
    "{{e4}}"
  ]
}
HTTP 200
[Asserts]
jsonpath "$.items[1].entry.id" == "{{e2}}"

# Générer avec lui
POST {{base}}/stages/{{t_stage}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "ready"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "ready"

# Ses rencontres
GET {{base}}/stages/{{t_stage}}/matches?entry_id={{e2}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.items" count >= 1

# Revenir à une étape modifiable
POST {{base}}/stages/{{t_stage}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "pending"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "pending"

# Tournoi : cancelled
POST {{base}}/tournaments/{{t}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "cancelled",
  "reason": "Essai"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "cancelled"

# Plus d'ordre à changer dans un tournoi terminé
PUT {{base}}/stages/{{t_stage}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e4}}",
    "{{e3}}",
    "{{e2}}",
    "{{e1}}"
  ]
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "stage-locked"

# Tournoi : ladder-plein
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "ladder-plein {{run}}",
  "slug": "ladder-plein-{{run}}",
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
      "type": "ladder"
    }
  ],
  "capacity": 2
}
HTTP 201
[Captures]
l: jsonpath "$.id"
l_stage: jsonpath "$.stages[0].id"

# Tournoi : registration_open
POST {{base}}/tournaments/{{l}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_open"

# Participant : q1
POST {{base}}/tournaments/{{l}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q1_player}}"
}
HTTP 201
[Captures]
l1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : q2
POST {{base}}/tournaments/{{l}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q2_player}}"
}
HTTP 201
[Captures]
l2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Tournoi : registration_closed
POST {{base}}/tournaments/{{l}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_closed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_closed"

# Tournoi : in_progress
POST {{base}}/tournaments/{{l}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "in_progress"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "in_progress"

# Disqualifier libère une place
POST {{base}}/entries/{{l1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "disqualified",
  "reason": "Essai"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "disqualified"

# La place est prise
POST {{base}}/tournaments/{{l}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q3_player}}"
}
HTTP 201
[Captures]
l3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "active"

# La réintégration dépasserait la capacité
POST {{base}}/entries/{{l1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "active"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "invalid-transition"

# Un départ libère la place
POST {{base}}/entries/{{l3}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "withdrawn"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "withdrawn"

# La réintégration passe
POST {{base}}/entries/{{l1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "active"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "active"

# Deux étapes : les trois premiers passent
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "deux-etapes {{run}}",
  "slug": "deux-etapes-{{run}}",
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
      "qualification": {
        "per_group": 3
      }
    },
    {
      "name": "Arbre",
      "type": "single_elimination"
    }
  ]
}
HTTP 201
[Captures]
s: jsonpath "$.id"
s_stage1: jsonpath "$.stages[0].id"
s_stage2: jsonpath "$.stages[1].id"

# Tournoi : registration_open
POST {{base}}/tournaments/{{s}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_open"

# Participant : q1
POST {{base}}/tournaments/{{s}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q1_player}}"
}
HTTP 201
[Captures]
s1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : q2
POST {{base}}/tournaments/{{s}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q2_player}}"
}
HTTP 201
[Captures]
s2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : q3
POST {{base}}/tournaments/{{s}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q3_player}}"
}
HTTP 201
[Captures]
s3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : q4
POST {{base}}/tournaments/{{s}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{q4_player}}"
}
HTTP 201
[Captures]
s4: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Tournoi : registration_closed
POST {{base}}/tournaments/{{s}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_closed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_closed"

# Tournoi : in_progress
POST {{base}}/tournaments/{{s}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "in_progress"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "in_progress"

# Clore la première étape
POST {{base}}/stages/{{s_stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Disqualifier un qualifié avant l'étape suivante
POST {{base}}/entries/{{s2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "disqualified",
  "reason": "Essai"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "disqualified"

# Générer l'étape suivante sans lui
POST {{base}}/stages/{{s_stage2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "ready"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "ready"

# Pas de retour dans l'étape générée
POST {{base}}/entries/{{s2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "active"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "stage-locked"

# Annuler la génération de l'étape suivante
POST {{base}}/stages/{{s_stage2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "pending"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "pending"

# Le qualifié revient
POST {{base}}/entries/{{s2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "active"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "active"

# Il retrouve l'étape suivante
GET {{base}}/stages/{{s_stage2}}/seeds
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 3
jsonpath "$.items[2].entry.id" == "{{s2}}"
