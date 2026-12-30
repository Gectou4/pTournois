package httpapi

import (
	"context"
	"errors"
	"net/http"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Gectou4/pTournois/api-go/internal/auth"
	"github.com/Gectou4/pTournois/api-go/internal/competition"
	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

type teamView struct {
	ID       uuid.UUID  `json:"id"`
	Name     string     `json:"name"`
	Tag      string     `json:"tag"`
	Country  *string    `json:"country"`
	Owner    *playerRef `json:"owner"`
	Archived bool       `json:"archived"`
}

func viewTeam(row db.Team, owner *string) teamView {
	view := teamView{ID: row.ID, Name: row.Name, Tag: row.Tag, Country: row.Country, Archived: row.ArchivedAt != nil}
	if row.OwnerPlayerID != nil && owner != nil {
		view.Owner = &playerRef{*row.OwnerPlayerID, *owner}
	}
	return view
}

func (s *Server) listTeams(c *call) (*reply, error) {
	if err := c.readQuery(); err != nil {
		return nil, err
	}
	after, id, err := c.afterName()
	if err != nil {
		return nil, err
	}
	rows, err := s.store.ListTeams(c.ctx(), db.ListTeamsParams{Q: c.search(), After: after, AfterID: id, Rows: c.limit() + 1})
	if err != nil {
		return nil, err
	}
	return ok(paginate(rows, c.limit(),
		func(row db.ListTeamsRow) teamView { return viewTeam(row.Team, row.OwnerHandle) },
		func(row db.ListTeamsRow) []string { return []string{row.Sort, row.Team.ID.String()} }))
}

func (c *call) team(id uuid.UUID) (*reply, error) {
	row, err := c.store.GetTeam(c.ctx(), id)
	if err != nil {
		return nil, competition.NotFound(err)
	}
	return ok(viewTeam(row.Team, row.OwnerHandle))
}

func (s *Server) getTeam(c *call) (*reply, error) { return c.team(c.id("team_id")) }

func (s *Server) createTeam(c *call) (*reply, error) {
	if c.me.Player == nil {
		return nil, problem.Forbidden()
	}
	var input struct {
		Name    string  `json:"name"`
		Tag     string  `json:"tag"`
		Country *string `json:"country"`
	}
	if err := c.body(&input); err != nil {
		return nil, err
	}
	id := db.NewID()
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		if err := q.CreateTeam(c.ctx(), db.CreateTeamParams{ID: id, Name: input.Name, Tag: input.Tag, Country: input.Country, OwnerPlayerID: c.me.Player}); err != nil {
			return err
		}
		return q.CreateTeamMember(c.ctx(), db.CreateTeamMemberParams{ID: db.NewID(), TeamID: id, PlayerID: *c.me.Player, Role: "captain"})
	}); err != nil {
		return nil, err
	}
	response, err := c.team(id)
	return created(response, err, "/teams/"+id.String())
}

func owns(ctx context.Context, q *db.Queries, team, player uuid.UUID) (bool, error) {
	return q.OwnsTeam(ctx, db.OwnsTeamParams{TeamID: team, PlayerID: player})
}

func leads(ctx context.Context, q *db.Queries, team, player uuid.UUID) (bool, error) {
	return q.LeadsTeam(ctx, db.LeadsTeamParams{TeamID: team, PlayerID: player})
}

// lockTeam verrouille une équipe que l'auteur peut modifier, ou modérer.
func (c *call) lockTeam(q *db.Queries, allowed func(context.Context, *db.Queries, uuid.UUID, uuid.UUID) (bool, error)) (db.Team, error) {
	team, err := q.LockTeam(c.ctx(), c.id("team_id"))
	if err != nil {
		return team, competition.NotFound(err)
	}
	may := c.me.Is(auth.CommunityManager)
	if !may && c.me.Player != nil {
		if may, err = allowed(c.ctx(), q, team.ID, *c.me.Player); err != nil {
			return team, err
		}
	}
	if !may {
		return team, problem.Forbidden()
	}
	if team.ArchivedAt != nil {
		return team, problem.Transition("Cette équipe est dissoute.")
	}
	return team, nil
}

func (s *Server) updateTeam(c *call) (*reply, error) {
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		team, err := c.lockTeam(q, owns)
		if err != nil {
			return err
		}
		input := struct {
			Name          *string           `json:"name"`
			Tag           *string           `json:"tag"`
			Country       optional[*string] `json:"country"`
			OwnerPlayerID *uuid.UUID        `json:"owner_player_id"`
		}{Name: &team.Name, Tag: &team.Tag}
		if err := c.body(&input); err != nil {
			return err
		}
		input.Country.apply(&team.Country)
		if input.OwnerPlayerID != nil {
			active, err := q.IsActiveMember(c.ctx(), db.IsActiveMemberParams{TeamID: team.ID, PlayerID: *input.OwnerPlayerID})
			if err != nil {
				return err
			}
			if !active {
				return problem.At("/owner_player_id", "Le nouveau propriétaire doit être un membre actif.")
			}
			team.OwnerPlayerID = input.OwnerPlayerID
		}
		return q.UpdateTeam(c.ctx(), db.UpdateTeamParams{ID: team.ID, Name: team.Name, Tag: team.Tag, Country: team.Country, OwnerPlayerID: team.OwnerPlayerID})
	}); err != nil {
		return nil, err
	}
	return c.team(c.id("team_id"))
}

func (s *Server) archiveTeam(c *call) (*reply, error) {
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		team, err := c.lockTeam(q, owns)
		if err != nil {
			return err
		}
		if err := q.DeleteTeamInvitations(c.ctx(), team.ID); err != nil {
			return err
		}
		return q.ArchiveTeam(c.ctx(), team.ID)
	}); err != nil {
		return nil, err
	}
	return none(http.StatusNoContent)
}

// ── Membres ─────────────────────────────────────────────────────────────────

type memberView struct {
	ID       uuid.UUID  `json:"id"`
	Player   playerRef  `json:"player"`
	GameID   *uuid.UUID `json:"game_id"`
	Role     string     `json:"role"`
	Active   bool       `json:"active"`
	JoinedAt time.Time  `json:"joined_at"`
}

func viewMember(row db.TeamMember, handle string) memberView {
	return memberView{row.ID, playerRef{row.PlayerID, handle}, row.GameID, row.Role, row.Active, row.JoinedAt.UTC()}
}

func (c *call) member(q *db.Queries, id uuid.UUID) (db.GetTeamMemberRow, error) {
	row, err := q.GetTeamMember(c.ctx(), db.GetTeamMemberParams{ID: id, TeamID: c.id("team_id")})
	return row, competition.NotFound(err)
}

func (s *Server) listTeamMembers(c *call) (*reply, error) {
	if _, err := c.team(c.id("team_id")); err != nil {
		return nil, err
	}
	rows, err := s.store.ListTeamMembers(c.ctx(), c.id("team_id"))
	if err != nil {
		return nil, err
	}
	return ok(list[memberView]{each(rows, func(row db.ListTeamMembersRow) memberView { return viewMember(row.TeamMember, row.Handle) })})
}

// proposal désigne le joueur à ajouter ou à inviter, son rôle et son jeu.
type proposal struct {
	PlayerID uuid.UUID  `json:"player_id"`
	GameID   *uuid.UUID `json:"game_id"`
	Role     string     `json:"role"`
}

func (c *call) proposal(q *db.Queries) (proposal, db.Player, error) {
	input := proposal{Role: "member"}
	if err := c.body(&input); err != nil {
		return input, db.Player{}, err
	}
	player, err := q.GetPlayer(c.ctx(), input.PlayerID)
	if err != nil {
		return input, player, unknown(err, "/player_id", "Joueur inconnu.")
	}
	if input.GameID != nil {
		if _, err := q.GetGame(c.ctx(), *input.GameID); err != nil {
			return input, player, unknown(err, "/game_id", "Jeu inconnu.")
		}
	}
	return input, player, nil
}

func (s *Server) addTeamMember(c *call) (*reply, error) {
	var row db.GetTeamMemberRow
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		team, err := c.lockTeam(q, leads)
		if err != nil {
			return err
		}
		input, player, err := c.proposal(q)
		if err != nil {
			return err
		}
		if player.AccountID != nil && !c.me.Plays(player.ID) {
			return problem.New(http.StatusConflict, "invitation-required", "Ce joueur a un compte : il doit accepter une invitation.")
		}
		id := db.NewID()
		if err := q.CreateTeamMember(c.ctx(), db.CreateTeamMemberParams{ID: id, TeamID: team.ID, PlayerID: input.PlayerID, GameID: input.GameID, Role: input.Role}); err != nil {
			return err
		}
		row, err = c.member(q, id)
		return err
	}); err != nil {
		return nil, err
	}
	return &reply{status: http.StatusCreated, body: viewMember(row.TeamMember, row.Handle)}, nil
}

// unknown désigne le champ qui vise une ligne absente.
func unknown(err error, pointer, detail string) error {
	if errors.Is(err, pgx.ErrNoRows) {
		return problem.At(pointer, detail)
	}
	return err
}

// lastOfOwner : le propriétaire doit garder une ligne active dans son équipe.
func (c *call) lastOfOwner(q *db.Queries, team db.Team, member db.TeamMember) (bool, error) {
	if team.OwnerPlayerID == nil || *team.OwnerPlayerID != member.PlayerID {
		return false, nil
	}
	other, err := q.IsActiveMember(c.ctx(), db.IsActiveMemberParams{TeamID: team.ID, PlayerID: member.PlayerID, Except: &member.ID})
	return !other, err
}

func (s *Server) updateTeamMember(c *call) (*reply, error) {
	var row db.GetTeamMemberRow
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		team, err := c.lockTeam(q, leads)
		if err != nil {
			return err
		}
		if row, err = c.member(q, c.id("member_id")); err != nil {
			return err
		}
		var input struct {
			Role   *string `json:"role"`
			Active *bool   `json:"active"`
		}
		if err := c.body(&input); err != nil {
			return err
		}
		if input.Active != nil && !*input.Active {
			last, err := c.lastOfOwner(q, team, row.TeamMember)
			if err != nil {
				return err
			}
			if last {
				return problem.At("/active", "Le propriétaire doit rester un membre actif.")
			}
		}
		if input.Role != nil {
			row.TeamMember.Role = *input.Role
		}
		if input.Active != nil {
			row.TeamMember.Active = *input.Active
		}
		return q.UpdateTeamMember(c.ctx(), db.UpdateTeamMemberParams{ID: row.TeamMember.ID, Role: row.TeamMember.Role, Active: row.TeamMember.Active})
	}); err != nil {
		return nil, err
	}
	return ok(viewMember(row.TeamMember, row.Handle))
}

func (s *Server) removeTeamMember(c *call) (*reply, error) {
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		team, err := q.LockTeam(c.ctx(), c.id("team_id"))
		if err != nil {
			return competition.NotFound(err)
		}
		row, err := c.member(q, c.id("member_id"))
		if err != nil {
			return err
		}
		// Chacun peut quitter une équipe de lui-même.
		if !c.me.Plays(row.TeamMember.PlayerID) {
			if _, err := c.lockTeam(q, leads); err != nil {
				return err
			}
		}
		last, err := c.lastOfOwner(q, team, row.TeamMember)
		if err != nil {
			return err
		}
		if last {
			return problem.Conflict("owner-cannot-leave")
		}
		return q.DeleteTeamMember(c.ctx(), row.TeamMember.ID)
	}); err != nil {
		return nil, err
	}
	return none(http.StatusNoContent)
}

// ── Invitations ─────────────────────────────────────────────────────────────

type invitationView struct {
	ID        uuid.UUID  `json:"id"`
	Team      teamView   `json:"team"`
	Player    playerRef  `json:"player"`
	GameID    *uuid.UUID `json:"game_id"`
	Role      string     `json:"role"`
	CreatedAt time.Time  `json:"created_at"`
}

func viewInvitation(row db.GetInvitationRow) invitationView {
	i := row.TeamInvitation
	return invitationView{i.ID, viewTeam(row.Team, row.OwnerHandle), playerRef{i.PlayerID, row.Handle}, i.GameID, i.Role, i.CreatedAt.UTC()}
}

// invitations liste celles d'une équipe ou d'un joueur.
func (c *call) invitations(of db.ListInvitationsParams) (*reply, error) {
	rows, err := c.store.ListInvitations(c.ctx(), of)
	if err != nil {
		return nil, err
	}
	return ok(list[invitationView]{each(rows, func(row db.ListInvitationsRow) invitationView { return viewInvitation(db.GetInvitationRow(row)) })})
}

// runs est vrai pour qui gère les membres de l'équipe, ou la modère.
func (c *call) runs(team uuid.UUID) (bool, error) {
	if c.me.Is(auth.CommunityManager) {
		return true, nil
	}
	if c.me.Player == nil {
		return false, nil
	}
	return leads(c.ctx(), c.store.Queries, team, *c.me.Player)
}

func (s *Server) listTeamInvitations(c *call) (*reply, error) {
	team := c.id("team_id")
	if _, err := c.team(team); err != nil {
		return nil, err
	}
	may, err := c.runs(team)
	if err != nil {
		return nil, err
	}
	if !may {
		return nil, problem.Forbidden()
	}
	return c.invitations(db.ListInvitationsParams{TeamID: &team})
}

func (s *Server) listMyInvitations(c *call) (*reply, error) {
	return c.invitations(db.ListInvitationsParams{PlayerID: c.me.Player})
}

func (s *Server) inviteTeamMember(c *call) (*reply, error) {
	var row db.GetInvitationRow
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		team, err := c.lockTeam(q, leads)
		if err != nil {
			return err
		}
		input, player, err := c.proposal(q)
		if err != nil {
			return err
		}
		if player.AccountID == nil {
			return problem.At("/player_id", "Ce joueur n'a pas de compte : il s'ajoute directement.")
		}
		member, err := q.IsMember(c.ctx(), db.IsMemberParams{TeamID: team.ID, PlayerID: player.ID, GameID: input.GameID})
		if err != nil {
			return err
		}
		if member {
			return problem.New(http.StatusConflict, "already-exists", "Ce joueur est déjà membre.")
		}
		id := db.NewID()
		if err := q.CreateInvitation(c.ctx(), db.CreateInvitationParams{ID: id, TeamID: team.ID, PlayerID: player.ID, GameID: input.GameID, Role: input.Role}); err != nil {
			return err
		}
		row, err = q.GetInvitation(c.ctx(), id)
		return err
	}); err != nil {
		return nil, err
	}
	return &reply{status: http.StatusCreated, body: viewInvitation(row)}, nil
}

func (s *Server) deleteInvitation(c *call) (*reply, error) {
	row, err := s.store.GetInvitation(c.ctx(), c.id("invitation_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	if !c.me.Plays(row.TeamInvitation.PlayerID) {
		may, err := c.runs(row.Team.ID)
		if err != nil {
			return nil, err
		}
		if !may {
			return nil, problem.NotFound()
		}
	}
	if err := s.store.DeleteInvitation(c.ctx(), row.TeamInvitation.ID); err != nil {
		return nil, err
	}
	return none(http.StatusNoContent)
}

func (s *Server) acceptInvitation(c *call) (*reply, error) {
	if c.me.Player == nil {
		return nil, problem.NotFound()
	}
	id := db.NewID()
	var member db.GetTeamMemberRow
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		row, err := q.GetInvitation(c.ctx(), c.id("invitation_id"))
		if err != nil {
			return competition.NotFound(err)
		}
		// L'équipe d'abord, comme toute écriture sur ses membres ; l'invitation a pu disparaître entre-temps.
		if _, err := q.LockTeam(c.ctx(), row.Team.ID); err != nil {
			return competition.NotFound(err)
		}
		taken, err := q.TakeInvitation(c.ctx(), db.TakeInvitationParams{ID: row.TeamInvitation.ID, PlayerID: *c.me.Player})
		if err != nil {
			return competition.NotFound(err)
		}
		if err := q.CreateTeamMember(c.ctx(), db.CreateTeamMemberParams{ID: id, TeamID: taken.TeamID, PlayerID: taken.PlayerID, GameID: taken.GameID, Role: taken.Role}); err != nil {
			return err
		}
		member, err = q.GetTeamMember(c.ctx(), db.GetTeamMemberParams{ID: id, TeamID: taken.TeamID})
		return err
	}); err != nil {
		return nil, err
	}
	return ok(viewMember(member.TeamMember, member.Handle))
}
