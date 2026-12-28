package auth

import (
	"crypto/md5" //nolint:gosec // empreintes de l'ancien site, remplacées à la première connexion
	"crypto/rand"
	"crypto/subtle"
	"encoding/base64"
	"encoding/hex"
	"fmt"
	"strings"

	"golang.org/x/crypto/argon2"
)

// Réglages des nouvelles empreintes, les mêmes que ceux de l'API PHP : les deux partagent la base.
const (
	memory  = 64 * 1024
	passes  = 4
	threads = 1
	keySize = 32
)

// dummy : un compte inconnu prend le même temps qu'un mot de passe faux.
const dummy = "$argon2id$v=19$m=65536,t=4,p=1$bHJjL2VQdTloY3pOWkhwZw$d7Jhm2HG+Xc1QKWLErVZpQgOXVeHbN0xdAqxxutaarU"

// hashing borne la mémoire prise : chaque calcul en demande 64 Mo.
var hashing = make(chan struct{}, 4)

func derive(password string, salt []byte, m, t uint32, p uint8, size uint32) []byte {
	hashing <- struct{}{}
	defer func() { <-hashing }()
	return argon2.IDKey([]byte(password), salt, t, m, p, size)
}

func hashPassword(password string) string {
	salt := make([]byte, 16)
	_, _ = rand.Read(salt) // ne rend jamais d'erreur
	encode := base64.RawStdEncoding.EncodeToString
	return fmt.Sprintf("$argon2id$v=%d$m=%d,t=%d,p=%d$%s$%s", argon2.Version, memory, passes, threads,
		encode(salt), encode(derive(password, salt, memory, passes, threads, keySize)))
}

// verify compare un mot de passe à une empreinte ; renew est vrai si elle est à refaire.
func verify(password, hash, algorithm string) (valid, renew bool) {
	if algorithm == "legacy_md5" {
		// L'ancien site échappait la saisie avant de la hacher.
		sum := md5.Sum([]byte(strings.NewReplacer(`\`, `\\`, `'`, `\'`, `"`, `\"`, "\x00", `\0`).Replace(password))) //nolint:gosec
		valid = subtle.ConstantTimeCompare([]byte(hex.EncodeToString(sum[:])), []byte(hash)) == 1
		if !valid {
			// Sans ce calcul, une réponse rapide désignerait un compte jamais migré.
			_, _ = verify(password, dummy, "argon2id")
		}
		return valid, true
	}
	parts := strings.Split(hash, "$")
	var version int
	var m, t uint32
	var p uint8
	if len(parts) != 6 || parts[1] != "argon2id" {
		return false, false
	}
	if _, err := fmt.Sscanf(parts[2], "v=%d", &version); err != nil || version != argon2.Version {
		return false, false
	}
	if _, err := fmt.Sscanf(parts[3], "m=%d,t=%d,p=%d", &m, &t, &p); err != nil || t == 0 || p == 0 {
		return false, false
	}
	salt, err := base64.RawStdEncoding.DecodeString(parts[4])
	if err != nil {
		return false, false
	}
	key, err := base64.RawStdEncoding.DecodeString(parts[5])
	if err != nil || len(key) == 0 {
		return false, false
	}
	valid = subtle.ConstantTimeCompare(derive(password, salt, m, t, p, uint32(len(key))), key) == 1
	return valid, m != memory || t != passes || p != threads
}
