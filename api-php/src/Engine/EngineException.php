<?php

declare(strict_types=1);

namespace App\Engine;

/** Opération refusée par le moteur ; l'état de l'étape n'a pas changé. */
final class EngineException extends \DomainException
{
    public function __construct(public readonly ErrorCode $error)
    {
        parent::__construct($error->value);
    }

    /** @phpstan-assert true $condition */
    public static function unless(bool $condition, ErrorCode $error): void
    {
        if (!$condition) {
            throw new self($error);
        }
    }
}
