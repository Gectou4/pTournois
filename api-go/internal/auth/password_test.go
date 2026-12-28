package auth

import "testing"

func TestVerify(t *testing.T) {
	current := hashPassword("mot de passe")
	for _, c := range []struct {
		name, password, hash, algorithm string
		valid, renew                    bool
	}{
		{"actuelle", "mot de passe", current, "argon2id", true, false},
		{"fausse", "autre", current, "argon2id", false, false},
		{"ancien site", `l'été "\`, "", "legacy_md5", true, true},
		{"illisible", "x", "$argon2id$v=19$m=1", "argon2id", false, false},
		{"autre algorithme", "x", "$2y$10$abc", "argon2id", false, false},
	} {
		if c.algorithm == "legacy_md5" {
			c.hash = "1831e7dc6abf4a3b2e6ec90bab91e01a"
		}
		if valid, renew := verify(c.password, c.hash, c.algorithm); valid != c.valid || renew != c.renew {
			t.Errorf("%s : %v, %v", c.name, valid, renew)
		}
	}
	if valid, renew := verify("", dummy, "argon2id"); valid || renew {
		t.Error("l'empreinte factice ne doit rien accepter, avec les réglages courants")
	}
}
