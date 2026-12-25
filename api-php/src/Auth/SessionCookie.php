<?php

declare(strict_types=1);

namespace App\Auth;

use Symfony\Component\HttpFoundation\Cookie;

/** Cookie de session (ADR 0009). Symfony écrit `samesite=lax`, le contrat `SameSite=Lax`. */
final class SessionCookie extends Cookie
{
    public const string NAME = 'ptournois_session';

    public function __construct(string $value, \DateTimeInterface|int $expire)
    {
        parent::__construct(self::NAME, $value, $expire, '/', null, true, true, false, self::SAMESITE_LAX);
    }

    public function __toString(): string
    {
        return str_replace('; samesite=lax', '; SameSite=Lax', parent::__toString());
    }
}
