<?php

declare(strict_types=1);

namespace App\Http;

/** Erreur du contrat (RFC 9457). */
final class Problem extends \RuntimeException
{
    private const array TITLES = [
        'account-suspended' => 'Compte suspendu',
        'already-exists' => 'Existe déjà',
        'challenge-already-open' => 'Défi déjà ouvert',
        'challenge-limit-reached' => 'Trop de défis ouverts',
        'downstream-started' => 'Une rencontre suivante a commencé',
        'draw-not-allowed' => 'Nul interdit',
        'forbidden' => 'Droits insuffisants',
        'internal-error' => 'Erreur interne',
        'invalid-config' => 'Configuration invalide',
        'invalid-credentials' => 'Identifiants refusés',
        'invalid-result' => 'Résultat invalide',
        'invalid-transition' => 'Changement d\'état impossible',
        'invitation-required' => 'Invitation nécessaire',
        'match-not-ready' => 'Rencontre pas prête',
        'method-not-allowed' => 'Méthode non prise en charge',
        'not-enough-entries' => 'Pas assez de participants',
        'not-found' => 'Ressource absente',
        'not-your-turn' => 'Ce n\'est pas votre tour',
        'origin-not-allowed' => 'Origine non autorisée',
        'owner-cannot-leave' => 'Le propriétaire ne peut pas partir',
        'player-already-entered' => 'Joueur déjà inscrit',
        'rate-limited' => 'Trop de tentatives',
        'rating-gap-too-large' => 'Écart de cote trop grand',
        'registration-closed' => 'Inscriptions fermées',
        'rematch-too-soon' => 'Revanche trop rapprochée',
        'round-not-complete' => 'Tour en cours',
        'stage-complete' => 'Étape terminée',
        'stage-locked' => 'Étape verrouillée',
        'stage-not-complete' => 'Étape non terminée',
        'stale-version' => 'Version dépassée',
        'tournament-locked' => 'Tournoi verrouillé',
        'unauthenticated' => 'Authentification requise',
        'unavailable' => 'Service indisponible',
        'validation-failed' => 'Requête invalide',
    ];

    /**
     * @param list<array{pointer: string, detail: string}> $errors
     * @param array<string, string>                        $headers
     */
    public function __construct(
        public readonly int $status,
        public readonly string $problem,
        public readonly array $errors = [],
        public readonly array $headers = [],
        public readonly ?string $detail = null,
    ) {
        parent::__construct($problem);
    }

    public static function notFound(): self
    {
        return new self(404, 'not-found');
    }

    public static function forbidden(string $problem = 'forbidden'): self
    {
        return new self(403, $problem);
    }

    public static function unauthenticated(string $problem = 'unauthenticated'): self
    {
        return new self(401, $problem);
    }

    public static function conflict(string $problem, ?string $detail = null): self
    {
        return new self(409, $problem, detail: $detail);
    }

    public static function field(string $pointer, string $detail): self
    {
        return self::invalid([['pointer' => $pointer, 'detail' => $detail]]);
    }

    /** @param list<array{pointer: string, detail: string}> $errors */
    public static function invalid(array $errors): self
    {
        return new self(422, 'validation-failed', $errors);
    }

    /** @return array<string, mixed> */
    public function toArray(): array
    {
        return array_filter([
            'type' => '/problems/'.$this->problem,
            'title' => self::TITLES[$this->problem] ?? 'Opération impossible',
            'status' => $this->status,
            'code' => $this->problem,
            'detail' => $this->detail,
            'errors' => $this->errors,
        ], static fn (mixed $value): bool => null !== $value && [] !== $value);
    }
}
