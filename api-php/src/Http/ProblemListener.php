<?php

declare(strict_types=1);

namespace App\Http;

use App\Engine\EngineException;
use App\Engine\ErrorCode;
use Doctrine\DBAL\Exception\ConnectionException;
use Doctrine\DBAL\Exception\DriverException;
use Doctrine\DBAL\Exception\UniqueConstraintViolationException;
use Psr\Log\LoggerInterface;
use Symfony\Component\EventDispatcher\Attribute\AsEventListener;
use Symfony\Component\HttpFoundation\JsonResponse;
use Symfony\Component\HttpKernel\Event\ExceptionEvent;
use Symfony\Component\HttpKernel\Exception\HttpExceptionInterface;

/** Seul endroit où une exception devient une réponse. */
#[AsEventListener(priority: 100)]
final readonly class ProblemListener
{
    public function __construct(private LoggerInterface $logger)
    {
    }

    public function __invoke(ExceptionEvent $event): void
    {
        $error = $event->getThrowable();
        $problem = self::convert($error);
        if ($problem->status >= 500) {
            $this->logger->critical(\sprintf('%s : %s (%s:%d)', $error::class, $error->getMessage(), $error->getFile(), $error->getLine()));
        }
        $response = new JsonResponse($problem->toArray(), $problem->status, $problem->headers);
        $response->setEncodingOptions(Reply::JSON);
        $response->headers->set('Content-Type', 'application/problem+json');
        $event->setResponse($response);
        $event->allowCustomResponseCode();
    }

    private static function convert(\Throwable $error): Problem
    {
        return match (true) {
            $error instanceof Problem => $error,
            $error instanceof EngineException => new Problem(match ($error->error) {
                ErrorCode::InvalidConfig, ErrorCode::InvalidResult, ErrorCode::DrawNotAllowed => 422,
                default => 409,
            }, $error->error->value),
            $error instanceof HttpExceptionInterface => self::http($error),
            $error instanceof UniqueConstraintViolationException => Problem::conflict('already-exists'),
            $error instanceof ConnectionException => new Problem(503, 'unavailable'),
            $error instanceof DriverException => match (substr((string) $error->getSQLState(), 0, 2)) {
                '08', '40', '57' => new Problem(503, 'unavailable'),
                // Valeur que PostgreSQL ne sait pas représenter, comme une date hors limites.
                '22' => Problem::invalid([]),
                default => new Problem(500, 'internal-error'),
            },
            default => new Problem(500, 'internal-error'),
        };
    }

    private static function http(HttpExceptionInterface $error): Problem
    {
        $allow = $error->getHeaders()['Allow'] ?? null;

        return match ($error->getStatusCode()) {
            404 => Problem::notFound(),
            405 => new Problem(405, 'method-not-allowed', headers: \is_string($allow) ? ['Allow' => $allow] : []),
            default => $error->getStatusCode() >= 500 ? new Problem(500, 'internal-error') : new Problem(422, 'validation-failed'),
        };
    }
}
