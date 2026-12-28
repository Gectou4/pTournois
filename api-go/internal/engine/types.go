package engine

// Error est le code stable d'un refus, tel que le contrat le nomme.
type Error string

func (e Error) Error() string { return string(e) }

const (
	ErrInvalidConfig     Error = "invalid-config"
	ErrNotEnoughEntries  Error = "not-enough-entries"
	ErrMatchNotReady     Error = "match-not-ready"
	ErrInvalidResult     Error = "invalid-result"
	ErrDrawNotAllowed    Error = "draw-not-allowed"
	ErrDownstreamStarted Error = "downstream-started"
	ErrRoundNotComplete  Error = "round-not-complete"
	ErrStageComplete     Error = "stage-complete"
	ErrStageNotComplete  Error = "stage-not-complete"
)

// Empty occupe une place définitivement vide. Une chaîne vide désigne un occupant encore inconnu.
const Empty = "empty"

type StageType string

const (
	RoundRobin        StageType = "round_robin"
	SingleElimination StageType = "single_elimination"
	DoubleElimination StageType = "double_elimination"
	Swiss             StageType = "swiss"
	FFAPoints         StageType = "ffa_points"
	LadderStage       StageType = "ladder"
)

type Decision string

const (
	ByGames              Decision = "games"
	ByAggregate          Decision = "aggregate"
	ByGamesThenAggregate Decision = "games_then_aggregate"
)

type ResultUnit string

const (
	UnitScore     ResultUnit = "score"
	UnitTime      ResultUnit = "time"
	UnitPlacement ResultUnit = "placement"
)

func (u ResultUnit) lowestWins() bool { return u == UnitTime || u == UnitPlacement }

// Ruleset réunit les règles de rencontre utiles au calcul (domain.md, § 3).
type Ruleset struct {
	Decision Decision   `json:"decision"`
	Unit     ResultUnit `json:"result_unit"`
	BestOf   int        `json:"best_of"`
}

type GroupKind string

const (
	KindPool       GroupKind = "pool"
	KindWinners    GroupKind = "winners"
	KindLosers     GroupKind = "losers"
	KindFinal      GroupKind = "final"
	KindThirdPlace GroupKind = "third_place"
	KindSwiss      GroupKind = "swiss"
	KindFFA        GroupKind = "ffa"
	KindLadder     GroupKind = "ladder"
)

// MatchState ignore `live`, `reported` et `disputed` : pour le moteur, la rencontre est prête.
type MatchState string

const (
	Pending   MatchState = "pending"
	Ready     MatchState = "ready"
	Completed MatchState = "completed"
	Cancelled MatchState = "cancelled"
)

func (s MatchState) over() bool { return s == Completed || s == Cancelled }

type Outcome string

const (
	Played        Outcome = "played"
	Forfeit       Outcome = "forfeit"
	DoubleForfeit Outcome = "double_forfeit"
	Bye           Outcome = "bye"
)

type EntryStatus string

const (
	Active     EntryStatus = "active"
	Advanced   EntryStatus = "advanced"
	Eliminated EntryStatus = "eliminated"
	Withdrawn  EntryStatus = "withdrawn"
)

type SourceType string

const (
	FromSeed   SourceType = "seed"
	FromWinner SourceType = "winner"
	FromLoser  SourceType = "loser"
	FromEntry  SourceType = "entry"
	FromEmpty  SourceType = "empty"
)

// Source dit d'où vient l'occupant d'une place (ADR 0002).
type Source struct {
	Type  SourceType
	Seed  int    // FromSeed
	Match string // FromWinner et FromLoser : clé de la rencontre
}

type Slot struct {
	Source Source
	Entry  string
	Score  *int
	Rank   *int // place dans un heat
}

func (s Slot) empty() bool   { return s.Entry == Empty }
func (s Slot) present() bool { return s.Entry != "" && s.Entry != Empty }

type Match struct {
	Key      string
	Kind     GroupKind
	Group    int
	Round    int
	Position int
	BestOf   int
	Slots    []Slot
	State    MatchState
	Outcome  Outcome
	Winner   string // Empty si la sortie est vide
	Loser    string

	gameDiff [2]int
	totals   [2]int
}

func (m *Match) reset(state MatchState) {
	m.State, m.Outcome, m.Winner, m.Loser = state, "", "", ""
	m.gameDiff, m.totals = [2]int{}, [2]int{}
	for i := range m.Slots {
		m.Slots[i].Score, m.Slots[i].Rank = nil, nil
	}
}

// Present donne les participants connus, dans l'ordre des places.
func (m *Match) Present() []string {
	var entries []string
	for _, slot := range m.Slots {
		if slot.present() {
			entries = append(entries, slot.Entry)
		}
	}
	return entries
}

func (m *Match) involves(entry string) bool {
	for _, slot := range m.Slots {
		if slot.Entry == entry {
			return true
		}
	}
	return false
}

func (m *Match) clone() *Match {
	c := *m
	c.Slots = append([]Slot(nil), m.Slots...)
	return &c
}

// blueprint garde la structure et les occupants placés directement, sans aucun résultat.
func (m *Match) blueprint() *Match {
	c := m.clone()
	c.reset(Pending)
	for i, slot := range c.Slots {
		if slot.Source.Type != FromEntry && slot.Source.Type != FromEmpty {
			c.Slots[i].Entry = ""
		}
	}
	return c
}

func (m *Match) sameAs(o *Match) bool {
	if m.State != o.State || m.Outcome != o.Outcome || m.Winner != o.Winner || len(m.Slots) != len(o.Slots) {
		return false
	}
	for i := range m.Slots {
		a, b := m.Slots[i], o.Slots[i]
		if a.Entry != b.Entry || (a.Score == nil) != (b.Score == nil) || (a.Score != nil && *a.Score != *b.Score) {
			return false
		}
	}
	return true
}

// Result est ce qu'un joueur ou un arbitre a enregistré : des manches, ou des places forfaites.
type Result struct {
	Games    [][]*int // une valeur par place ; nil : non classé
	Forfeits []int    // numéros des places, à partir de 1
}

// Row est une ligne de classement. Les statistiques sans objet pour le format restent à zéro.
type Row struct {
	Rank      int
	Entry     string
	Status    EntryStatus
	Placement *Placement // arbres
	Played    int
	Wins      int
	Draws     int
	Losses    int
	Points    int
	GameDiff  int
	ScoreDiff int
	ScoreFor  int
	Buchholz  int
	Round     int // FFA : dernier tour atteint
	HeatRank  int
}

// Placement est un palier partagé.
type Placement struct{ From, To int }

type Standing struct {
	Group int
	Rows  []Row
}

// Snapshot contient ce qu'il faut pour retrouver une étape sans la régénérer : un arbre importé garde ses liens.
type Snapshot struct {
	Matches   []Match             // dans l'ordre de génération
	Results   map[string]Result   // par clé de rencontre
	Withdrawn map[string][]string // par participant retiré, clés des rencontres acquises à son retrait
	Pools     [][]string          // composition des poules, par seed
}
