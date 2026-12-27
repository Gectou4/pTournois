<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\Operation;
use ApiPlatform\State\ProcessorInterface;
use App\Http\Call;
use Symfony\Component\HttpFoundation\Request;
use Symfony\Component\HttpFoundation\Response;

/**
 * Opérations d'une ressource : la méthode porte le nom de l'`operationId` du contrat.
 *
 * @implements ProcessorInterface<mixed, Response>
 */
abstract class Endpoints implements ProcessorInterface
{
    final public function process(mixed $data, Operation $operation, array $uriVariables = [], array $context = []): Response
    {
        $request = $context['request'] ?? null;
        $call = $request instanceof Request ? $request->attributes->get(Call::class) : null;
        $method = [$this, (string) $operation->getName()];
        if (!$call instanceof Call || !\is_callable($method)) {
            throw new \LogicException(\sprintf('Opération « %s » inconnue.', $operation->getName()));
        }
        $response = $method($call);

        return $response instanceof Response ? $response : throw new \LogicException('Réponse attendue.');
    }
}
