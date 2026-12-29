-- Un joueur qui a un compte entre dans une équipe en acceptant une invitation (domain.md, § 2.1).
CREATE TABLE team_invitations (
    id         uuid PRIMARY KEY,
    team_id    uuid NOT NULL REFERENCES teams ON DELETE CASCADE,
    player_id  uuid NOT NULL REFERENCES players ON DELETE CASCADE,
    game_id    uuid REFERENCES games ON DELETE CASCADE,       -- NULL : tous les jeux
    role       text NOT NULL DEFAULT 'member' CHECK (role IN ('captain', 'member', 'substitute')),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE NULLS NOT DISTINCT (team_id, player_id, game_id)
);
CREATE INDEX team_invitations_player_idx ON team_invitations (player_id);

-- Inscriptions récentes par adresse : fermer la session ne remet pas la limite à zéro (ADR 0009).
CREATE TABLE registrations (
    id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    ip         inet NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX registrations_ip_idx ON registrations (ip, created_at);
