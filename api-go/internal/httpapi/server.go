// Package httpapi relie les opérations du contrat aux règles de l'application.
package httpapi

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/netip"
	"path"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/auth"
	"github.com/Gectou4/pTournois/api-go/internal/competition"
	"github.com/Gectou4/pTournois/api-go/internal/contract"
	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

const (
	prefix     = "/v1"
	cookieName = "ptournois_session"
	maxBody    = 1 << 20
)

type Server struct {
	store       *db.Store
	auth        *auth.Service
	competition *competition.Service
	contract    *contract.Contract
	origins     []string
	mux         *http.ServeMux
}

type handler func(*call) (*reply, error)

// New associe chaque opération du contrat à son handler ; il en faut exactement un pour chacune.
func New(store *db.Store, accounts *auth.Service, tournaments *competition.Service, doc *contract.Contract, origins []string) (*Server, error) {
	s := &Server{store: store, auth: accounts, competition: tournaments, contract: doc, origins: origins, mux: http.NewServeMux()}
	handlers := s.handlers()
	for _, operation := range doc.Operations {
		handle := handlers[operation.ID]
		if handle == nil {
			return nil, fmt.Errorf("opération %s sans handler", operation.ID)
		}
		delete(handlers, operation.ID)
		s.mux.HandleFunc(operation.Method+" "+prefix+operation.Path, s.serve(operation, handle))
	}
	for id := range handlers {
		return nil, fmt.Errorf("handler %s absent du contrat", id)
	}
	return s, nil
}

// ServeHTTP répond lui-même aux chemins inconnus : ServeMux ne parle pas `application/problem+json`.
func (s *Server) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	defer func() {
		if cause := recover(); cause != nil {
			if cause == http.ErrAbortHandler {
				panic(cause)
			}
			fail(w, r, fmt.Errorf("panique : %v", cause))
		}
	}()
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Cache-Control", "no-store")
	if clean := path.Clean(r.URL.Path); clean != r.URL.Path || r.URL.Path == "" {
		fail(w, r, problem.NotFound())
		return
	}
	if _, pattern := s.mux.Handler(r); pattern != "" {
		s.mux.ServeHTTP(w, r)
		return
	}
	var allowed []string
	for _, method := range []string{"GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"} {
		other := *r
		other.Method = method
		if _, pattern := s.mux.Handler(&other); pattern != "" {
			allowed = append(allowed, method)
		}
	}
	if allowed == nil {
		fail(w, r, problem.NotFound())
		return
	}
	refusal := problem.New(http.StatusMethodNotAllowed, "method-not-allowed", "")
	refusal.Header = map[string]string{"Allow": strings.Join(allowed, ", ")}
	fail(w, r, refusal)
}

func (s *Server) serve(operation *contract.Operation, handle handler) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		c := &call{Server: s, request: r, writer: w, operation: operation}
		response, err := c.run(handle)
		if err != nil {
			fail(w, r, err)
			return
		}
		response.write(w, r)
	}
}

// call est une requête reconnue : identifiants, auteur et droits d'écriture sont déjà contrôlés.
type call struct {
	*Server
	request   *http.Request
	writer    http.ResponseWriter
	operation *contract.Operation
	me        *auth.Identity
	ids       map[string]uuid.UUID
	round     int
	query     map[string]string
	content   []byte
	unread    error // échec de lecture du corps, rendu par body
}

var (
	pathVariable = regexp.MustCompile(`\{(\w+)}`)
	roundNumber  = regexp.MustCompile(`^[1-9]\d{0,3}$`)
	bearerToken  = regexp.MustCompile(`(?i)^Bearer +(\S+)$`)
)

func (c *call) run(handle handler) (*reply, error) {
	if err := c.readPath(); err != nil {
		return nil, err
	}
	safe := c.operation.Method == http.MethodGet
	token := bearerToken.FindStringSubmatch(c.request.Header.Get("Authorization"))
	if !safe && token == nil {
		if err := c.checkOrigin(); err != nil {
			return nil, err
		}
	}
	if c.operation.Access != contract.Public {
		if err := c.identify(token); err != nil {
			return nil, err
		}
	}
	if c.operation.Access == contract.Required && c.me == nil {
		return nil, problem.Unauthenticated()
	}
	// `logout` ne change rien pour un jeton : il répond 204 quelle que soit sa portée (ADR 0009).
	if c.me != nil && !c.me.CanWrite && !safe && c.operation.ID != "logout" {
		return nil, problem.Forbidden()
	}
	if !safe {
		// Avant toute transaction : un corps envoyé lentement garderait le tournoi verrouillé.
		c.content, c.unread = io.ReadAll(http.MaxBytesReader(c.writer, c.request.Body, maxBody))
	}
	return handle(c)
}

func (c *call) readPath() error {
	c.ids = map[string]uuid.UUID{}
	for _, variable := range pathVariable.FindAllStringSubmatch(c.operation.Path, -1) {
		name, value := variable[1], c.request.PathValue(variable[1])
		if name == "round" {
			if !roundNumber.MatchString(value) {
				return problem.NotFound()
			}
			c.round, _ = strconv.Atoi(value)
			continue
		}
		id, err := uuid.Parse(value)
		if err != nil || len(value) != 36 {
			return problem.NotFound()
		}
		c.ids[name] = id
	}
	return nil
}

// checkOrigin protège les écritures faites avec le cookie : un autre site ne peut pas les déclencher.
func (c *call) checkOrigin() error {
	origin := c.request.Header.Get("Origin")
	scheme := "http://"
	if c.request.TLS != nil {
		scheme = "https://"
	}
	if origin == "" || origin == scheme+c.request.Host || slices.Contains(c.origins, origin) {
		return nil
	}
	return problem.New(http.StatusForbidden, "origin-not-allowed", "")
}

func (c *call) identify(token []string) (err error) {
	if token != nil {
		c.me, err = c.auth.FromToken(c.ctx(), token[1])
	} else if cookie, absent := c.request.Cookie(cookieName); absent == nil && cookie.Value != "" {
		c.me, err = c.auth.FromSession(c.ctx(), cookie.Value)
	}
	return err
}

func (c *call) ctx() context.Context { return c.request.Context() }

func (c *call) id(name string) uuid.UUID { return c.ids[name] }

func (c *call) requireRole(roles ...auth.Role) error {
	if c.me.Is(roles...) {
		return nil
	}
	return problem.Forbidden()
}

func (c *call) client() auth.Client {
	address, err := netip.ParseAddrPort(c.request.RemoteAddr)
	if err != nil {
		address = netip.AddrPortFrom(netip.IPv4Unspecified(), 0)
	}
	return auth.Client{IP: address.Addr().Unmap().WithZone(""), UserAgent: c.request.UserAgent()}
}

// body contrôle le corps avec le contrat, puis le décode.
func (c *call) body(into any) error {
	if c.unread != nil {
		return problem.At("", "Corps illisible ou trop long.")
	}
	valid, err := c.operation.Body(c.request.Header.Get("Content-Type"), c.content)
	if err != nil {
		return err
	}
	if err := json.Unmarshal(valid, into); err != nil {
		// Reste un nombre que le contrat ne borne pas.
		return problem.At("", "Valeur hors limites.")
	}
	return nil
}

func (c *call) readQuery() (err error) {
	c.query, err = c.operation.Query(c.request.URL.Query())
	return err
}

func (c *call) text(name string) *string {
	value, present := c.query[name]
	if !present {
		return nil
	}
	return &value
}

func (c *call) uuid(name string) *uuid.UUID {
	id, err := uuid.Parse(c.query[name])
	if err != nil {
		return nil
	}
	return &id
}

func (c *call) limit() int {
	limit, _ := strconv.Atoi(c.query["limit"])
	return limit
}

// search rend le motif d'une recherche, sans caractère spécial de LIKE.
func (c *call) search() *string {
	text := c.text("q")
	if text != nil {
		*text = "%" + strings.NewReplacer(`\`, `\\`, `%`, `\%`, `_`, `\_`).Replace(*text) + "%"
	}
	return text
}

// checkVersion refuse d'écraser une version que le client n'a pas lue.
func (c *call) checkVersion(version int) error {
	header := strings.TrimSpace(strings.Join(c.request.Header.Values("If-Match"), ","))
	if header == "" || header == "*" {
		return nil
	}
	for tag := range strings.SplitSeq(header, ",") {
		if strings.TrimSpace(tag) == etag(version) {
			return nil
		}
	}
	return problem.New(http.StatusPreconditionFailed, "stale-version", "")
}

func etag(version int) string { return `"` + strconv.Itoa(version) + `"` }

// ── Réponses ────────────────────────────────────────────────────────────────

type reply struct {
	status   int
	body     any
	version  int
	location string
	cookie   *http.Cookie
}

func ok(body any) (*reply, error) { return &reply{status: http.StatusOK, body: body}, nil }

func versioned(body any, version int) (*reply, error) {
	return &reply{status: http.StatusOK, body: body, version: version}, nil
}

func none(status int) (*reply, error) { return &reply{status: status}, nil }

// created transforme une lecture en réponse 201.
func created(r *reply, err error, location string) (*reply, error) {
	if err != nil {
		return nil, err
	}
	r.status, r.location = http.StatusCreated, prefix+location
	return r, nil
}

func (r *reply) write(w http.ResponseWriter, request *http.Request) {
	if r.version > 0 {
		w.Header().Set("ETag", etag(r.version))
	}
	if r.location != "" {
		w.Header().Set("Location", r.location)
	}
	if r.cookie != nil {
		http.SetCookie(w, r.cookie)
	}
	if r.body == nil {
		w.WriteHeader(r.status)
		return
	}
	send(w, request, r.status, "application/json", r.body)
}

func send(w http.ResponseWriter, r *http.Request, status int, media string, body any) {
	var buffer strings.Builder
	encoder := json.NewEncoder(&buffer)
	encoder.SetEscapeHTML(false)
	if err := encoder.Encode(body); err != nil {
		slog.ErrorContext(r.Context(), "réponse impossible à écrire", "erreur", err)
		http.Error(w, "", http.StatusInternalServerError)
		return
	}
	w.Header().Set("Content-Type", media)
	w.WriteHeader(status)
	_, _ = io.WriteString(w, buffer.String()) // le client a pu partir
}

func fail(w http.ResponseWriter, r *http.Request, err error) {
	refusal, unexpected := problem.From(err)
	if unexpected && r.Context().Err() == nil {
		slog.ErrorContext(r.Context(), "échec", "méthode", r.Method, "chemin", r.URL.Path, "erreur", err)
	}
	for name, value := range refusal.Header {
		w.Header().Set(name, value)
	}
	send(w, r, refusal.Status, "application/problem+json", refusal)
}

func utc(t *time.Time) *time.Time {
	if t == nil {
		return nil
	}
	at := t.UTC()
	return &at
}
