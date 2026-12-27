<?php

declare(strict_types=1);

namespace App\Http;

use ApiPlatform\Metadata\Operations;
use ApiPlatform\Metadata\Resource\Factory\ResourceMetadataCollectionFactoryInterface;
use ApiPlatform\Metadata\Resource\ResourceMetadataCollection;
use App\Api\Endpoints;
use Symfony\Component\DependencyInjection\Attribute\AsDecorator;

/** Réglages communs aux opérations de `App\Api` : la classe les traite elle-même, d'après le contrat. */
#[AsDecorator('api_platform.metadata.resource.metadata_collection_factory')]
final readonly class OperationDefaults implements ResourceMetadataCollectionFactoryInterface
{
    private const string UUID = '[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}';

    public function __construct(private ResourceMetadataCollectionFactoryInterface $inner)
    {
    }

    public function create(string $resourceClass): ResourceMetadataCollection
    {
        $collection = $this->inner->create($resourceClass);
        if (!is_subclass_of($resourceClass, Endpoints::class)) {
            return $collection;
        }
        foreach ($collection as $i => $resource) {
            $operations = new Operations();
            foreach ($resource->getOperations() ?? [] as $name => $operation) {
                preg_match_all('/\{(\w+)}/', (string) $operation->getUriTemplate(), $variables);
                $operations->add((string) $name, $operation
                    ->withRead(false)->withDeserialize(false)->withValidate(false)->withWrite(true)
                    ->withProcessor($resourceClass)
                    ->withRequirements(['round' => '[1-9]\d{0,3}'] + array_fill_keys($variables[1], self::UUID)));
            }
            $collection[$i] = $resource->withOperations($operations);
        }

        return $collection;
    }
}
