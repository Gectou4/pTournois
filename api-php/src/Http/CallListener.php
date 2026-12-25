<?php

declare(strict_types=1);

namespace App\Http;

use App\Auth\Authentication;
use Symfony\Component\DependencyInjection\Attribute\Autowire;
use Symfony\Component\EventDispatcher\Attribute\AsEventListener;
use Symfony\Component\HttpFoundation\Request;
use Symfony\Component\HttpKernel\Event\RequestEvent;

/** Applique les règles communes du contrat, une fois la route connue et avant API Platform. */
#[AsEventListener(priority: 31)]
final readonly class CallListener
{
    public function __construct(
        private Contract $contract,
        private Authentication $authentication,
        #[Autowire('%env(ALLOWED_ORIGINS)%')] private string $origins,
    ) {
    }

    public function __invoke(RequestEvent $event): void
    {
        $request = $event->getRequest();
        $operation = $request->attributes->get('_route');
        if (!\is_string($operation) || !isset($this->contract->operations()[$operation])) {
            return;
        }
        // Le contrat ne prévoit que du JSON : une autre préférence du client n'est pas une erreur.
        $request->headers->set('Accept', 'application/json');

        $this->checkOrigin($request);
        $required = $this->contract->authentication($operation);
        $identity = null === $required ? null : $this->authentication->identify($request);
        if (true === $required && null === $identity) {
            throw Problem::unauthenticated();
        }
        // `logout` ne change rien pour un jeton : il répond 204 quelle que soit sa portée (ADR 0009).
        if (null !== $identity && !$identity->canWrite && !$request->isMethodSafe() && 'logout' !== $operation) {
            throw Problem::forbidden();
        }
        $request->attributes->set(Call::class, new Call($request, $operation, $identity, $this->contract));
    }

    /** Le navigateur joint le cookie tout seul : l'origine prouve que la page appelante est connue (ADR 0009). */
    private function checkOrigin(Request $request): void
    {
        $origin = $request->headers->get('Origin');
        if (null === $origin || $request->isMethodSafe() || null !== Authentication::bearer($request)) {
            return;
        }
        if ($origin !== $request->getSchemeAndHttpHost() && !\in_array($origin, array_map(trim(...), explode(',', $this->origins)), true)) {
            throw Problem::forbidden('origin-not-allowed');
        }
    }
}
