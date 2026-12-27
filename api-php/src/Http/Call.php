<?php

declare(strict_types=1);

namespace App\Http;

use App\Auth\Identity;
use App\Auth\Role;
use App\Fields;
use Symfony\Component\HttpFoundation\Request;

/** Requête d'une opération du contrat. Le corps et les paramètres sont validés à la première lecture. */
final class Call
{
    private ?Fields $body = null;

    /** @var array<string, int|string>|null */
    private ?array $query = null;

    public function __construct(
        public readonly Request $request,
        public readonly string $operation,
        public readonly ?Identity $identity,
        private readonly Contract $contract,
    ) {
    }

    public function me(): Identity
    {
        return $this->identity ?? throw Problem::unauthenticated();
    }

    public function requireRole(Role ...$roles): void
    {
        if (!$this->me()->is(...$roles)) {
            throw Problem::forbidden();
        }
    }

    public function id(string $name): string
    {
        $value = $this->request->attributes->get($name);

        return \is_string($value) ? strtolower($value) : throw Problem::notFound();
    }

    public function body(): Fields
    {
        if (null === $this->body) {
            $type = strtolower(trim(explode(';', $this->request->headers->get('Content-Type') ?? '')[0]));
            if (!\in_array($type, $this->contract->mediaTypes($this->operation), true)) {
                throw Problem::field('', 'Type de contenu non pris en charge.');
            }
            try {
                $content = $this->request->getContent();
                $this->contract->checkBody($this->operation, $type, json_decode($content, false, 64, \JSON_THROW_ON_ERROR));
                $body = json_decode($content, true, 64, \JSON_THROW_ON_ERROR);
            } catch (\JsonException) {
                throw Problem::field('', 'JSON illisible.');
            }
            $this->body = new Fields(\is_array($body) ? self::lowerIds($body) : []);
        }

        return $this->body;
    }

    /**
     * Un UUID s'accepte en majuscules, mais la base les rend en minuscules.
     *
     * @param array<array-key, mixed> $values
     *
     * @return array<array-key, mixed>
     */
    private static function lowerIds(array $values, bool $list = false): array
    {
        foreach ($values as $name => $value) {
            $ids = $list || (\is_string($name) && 1 === preg_match('/_ids?$|^map_pool$/D', $name));
            if (\is_array($value)) {
                $values[$name] = self::lowerIds($value, $ids);
            } elseif ($ids && \is_string($value) && 1 === preg_match('/^[0-9a-f-]{36}$/iD', $value)) {
                $values[$name] = strtolower($value);
            }
        }

        return $values;
    }

    public function text(string $name): ?string
    {
        $value = $this->query()[$name] ?? null;

        return null === $value ? null : (string) $value;
    }

    public function limit(): int
    {
        return (int) ($this->query()['limit'] ?? 50);
    }

    /** Motif `LIKE` du paramètre `q`, où `%` et `_` sont des caractères ordinaires. */
    public function search(): ?string
    {
        $text = $this->text('q');

        return null === $text ? null : '%'.addcslashes($text, '%_\\').'%';
    }

    /** @return array<string, int|string> */
    private function query(): array
    {
        return $this->query ??= $this->contract->query($this->operation, $this->request->query->all());
    }

    /** Refuse une écriture faite à partir d'une version dépassée. */
    public function checkVersion(int $version): void
    {
        $header = $this->request->headers->get('If-Match');
        if (null === $header || '*' === trim($header)) {
            return;
        }
        if (!\in_array(\sprintf('"%d"', $version), array_map(trim(...), explode(',', $header)), true)) {
            throw new Problem(412, 'stale-version');
        }
    }
}
