package contract

import (
	"cmp"
	"errors"
	"slices"

	"github.com/santhosh-tekuri/jsonschema/v6"
	"github.com/santhosh-tekuri/jsonschema/v6/kind"

	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// check traduit un refus du schéma en champs, chacun désigné par un pointeur JSON.
func check(schema *jsonschema.Schema, value any, prefix string) error {
	err := schema.Validate(value)
	if err == nil {
		return nil
	}
	var refused *jsonschema.ValidationError
	if !errors.As(err, &refused) {
		return err
	}
	leaves := causes(refused)
	// Un champ refusé ailleurs est aussi vu comme « non évalué » : ne garder que la vraie cause.
	if slices.ContainsFunc(leaves, func(l leaf) bool { return !l.unevaluated }) {
		leaves = slices.DeleteFunc(leaves, func(l leaf) bool { return l.unevaluated })
	}
	slices.SortStableFunc(leaves, func(a, b leaf) int { return cmp.Or(cmp.Compare(a.pointer, b.pointer), cmp.Compare(a.detail, b.detail)) })
	leaves = slices.CompactFunc(leaves, func(a, b leaf) bool { return a.pointer == b.pointer })
	fields := make([]problem.Field, 0, 20)
	for _, l := range leaves[:min(len(leaves), 20)] {
		fields = append(fields, problem.Field{Pointer: prefix + l.pointer, Detail: l.detail})
	}
	return problem.Invalid(fields...)
}

type leaf struct {
	pointer, detail string
	unevaluated     bool
}

// causes descend jusqu'aux refus précis.
func causes(refused *jsonschema.ValidationError) []leaf {
	pointer := ""
	for _, part := range refused.InstanceLocation {
		pointer += "/" + escape(part)
	}
	children := refused.Causes
	switch refused.ErrorKind.(type) {
	case *kind.OneOf, *kind.AnyOf:
		// La branche utile est celle dont le discriminant correspond.
		children = slices.DeleteFunc(slices.Clone(children), otherShape)
		if len(children) != 1 {
			return []leaf{{pointer: pointer, detail: "Aucune des formes prévues ne correspond."}}
		}
	}
	if len(children) > 0 {
		var leaves []leaf
		for _, child := range children {
			leaves = append(leaves, causes(child)...)
		}
		return leaves
	}
	named := func(names []string, detail string) []leaf {
		leaves := make([]leaf, len(names))
		for i, name := range names {
			leaves[i] = leaf{pointer: pointer + "/" + escape(name), detail: detail}
		}
		return leaves
	}
	switch refusal := refused.ErrorKind.(type) {
	case *kind.AdditionalProperties:
		return named(refusal.Properties, "Champ inconnu.")
	case *kind.Required:
		return named(refusal.Missing, "Champ obligatoire.")
	case *kind.DependentRequired:
		return named(refusal.Missing, "Champ obligatoire avec les autres réglages choisis.")
	case *kind.FalseSchema:
		return []leaf{{pointer, "Champ inconnu.", true}}
	}
	return []leaf{{pointer: pointer, detail: detail(refused.ErrorKind)}}
}

func otherShape(refused *jsonschema.ValidationError) bool {
	_, constant := refused.ErrorKind.(*kind.Const)
	return constant || slices.ContainsFunc(refused.Causes, otherShape)
}

func detail(refusal jsonschema.ErrorKind) string {
	switch refusal.(type) {
	case *kind.Type:
		return "Type incorrect."
	case *kind.Enum, *kind.Const:
		return "Valeur non prévue."
	case *kind.Format, *kind.Pattern:
		return "Format incorrect."
	case *kind.MinLength:
		return "Texte trop court."
	case *kind.MaxLength:
		return "Texte trop long."
	case *kind.Minimum:
		return "Valeur trop petite."
	case *kind.Maximum:
		return "Valeur trop grande."
	case *kind.MinItems:
		return "Liste trop courte."
	case *kind.MaxItems:
		return "Liste trop longue."
	case *kind.UniqueItems:
		return "Élément en double."
	case *kind.MinProperties:
		return "Aucun champ fourni."
	}
	return "Valeur refusée."
}
