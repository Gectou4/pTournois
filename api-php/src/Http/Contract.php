<?php

declare(strict_types=1);

namespace App\Http;

use App\Fields;
use Opis\JsonSchema\Errors\ValidationError;
use Opis\JsonSchema\Validator;
use Symfony\Component\Config\ConfigCache;
use Symfony\Component\Config\Resource\FileResource;
use Symfony\Component\DependencyInjection\Attribute\Autowire;
use Symfony\Component\HttpKernel\CacheWarmer\CacheWarmerInterface;
use Symfony\Component\Yaml\Yaml;

/** contract/openapi.yaml : liste des opérations et validation des entrées. */
final class Contract implements CacheWarmerInterface
{
    private const string URI = 'https://ptournois.invalid/openapi.json';
    private const array MESSAGES = [
        'additionalProperties' => 'Champ inconnu.',
        'unevaluatedProperties' => 'Champ inconnu.',
        'required' => 'Champ obligatoire.',
        'dependentRequired' => 'Champ obligatoire avec les autres réglages choisis.',
        'type' => 'Type incorrect.',
        'enum' => 'Valeur non prévue.',
        'const' => 'Valeur non prévue.',
        'format' => 'Format incorrect.',
        'pattern' => 'Format incorrect.',
        'minLength' => 'Texte trop court.',
        'maxLength' => 'Texte trop long.',
        'minimum' => 'Valeur trop petite.',
        'maximum' => 'Valeur trop grande.',
        'minItems' => 'Liste trop courte.',
        'maxItems' => 'Liste trop longue.',
        'uniqueItems' => 'Élément en double.',
        'minProperties' => 'Aucun champ fourni.',
    ];

    private ?string $json = null;
    private ?Fields $document = null;
    private ?Validator $validator = null;

    /** @var array<string, array{path: string, method: string}>|null */
    private ?array $operations = null;

    public function __construct(
        #[Autowire('%env(CONTRACT_PATH)%')] private readonly string $path,
        #[Autowire('%kernel.build_dir%/contract.json')] private readonly string $cache,
        #[Autowire('%kernel.debug%')] private readonly bool $debug,
    ) {
    }

    public function isOptional(): bool
    {
        return false;
    }

    public function warmUp(string $cacheDir, ?string $buildDir = null): array
    {
        $this->json();

        return [];
    }

    public function version(): string
    {
        return $this->document()->child('info')->string('version');
    }

    /** @return array<string, array{path: string, method: string}> par `operationId` */
    public function operations(): array
    {
        if (null === $this->operations) {
            $this->operations = [];
            foreach ($this->document()->array('paths') as $path => $item) {
                foreach (\is_array($item) ? $item : [] as $method => $operation) {
                    if ('parameters' !== $method && \is_array($operation)) {
                        $this->operations[new Fields($operation)->string('operationId')] = ['path' => (string) $path, 'method' => (string) $method];
                    }
                }
            }
        }

        return $this->operations;
    }

    /** `null` : opération publique ; faux : authentification facultative. */
    public function authentication(string $operation): ?bool
    {
        $fields = $this->operation($operation);
        $security = $fields->has('security') ? $fields->array('security') : $this->document()->array('security');

        return [] === $security ? null : !\in_array([], $security, true);
    }

    /** @return list<string> types de contenu acceptés */
    public function mediaTypes(string $operation): array
    {
        return array_map(strval(...), array_keys($this->operation($operation)->child('requestBody')->array('content')));
    }

    /** @throws Problem */
    public function checkBody(string $operation, string $mediaType, mixed $body): void
    {
        ['path' => $path, 'method' => $method] = $this->operations()[$operation];
        $this->check($body, ['paths', $path, $method, 'requestBody', 'content', $mediaType, 'schema']);
    }

    /** @throws Problem */
    public function checkSchema(string $name, mixed $value, string $prefix): void
    {
        $this->check($value, ['components', 'schemas', $name], $prefix);
    }

    /**
     * @param array<array-key, mixed> $query
     *
     * @return array<string, int|string> valeurs reçues ou par défaut
     *
     * @throws Problem
     */
    public function query(string $operation, array $query): array
    {
        ['path' => $path, 'method' => $method] = $this->operations()[$operation];
        $values = [];
        foreach ($this->operation($operation)->children('parameters') as $i => $parameter) {
            $pointer = ['paths', $path, $method, 'parameters', (string) $i];
            $reference = $parameter->optionalString('$ref');
            if (null !== $reference) {
                $pointer = explode('/', substr($reference, 2));
                $parameter = $this->document()->child('components')->child('parameters')->child(end($pointer));
            }
            if ('query' !== $parameter->string('in')) {
                continue;
            }
            $name = $parameter->string('name');
            $schema = $parameter->child('schema');
            $value = $query[$name] ?? $schema->values['default'] ?? null;
            if (null === $value) {
                continue;
            }
            if ('integer' === ($schema->values['type'] ?? null) && \is_string($value) && 1 === preg_match('/^-?\d{1,18}$/D', $value)) {
                $value = (int) $value;
            }
            $this->check($value, [...$pointer, 'schema'], '/'.$name);
            if (\is_int($value) || \is_string($value)) {
                $values[$name] = $value;
            }
        }

        return $values;
    }

    private function operation(string $operation): Fields
    {
        ['path' => $path, 'method' => $method] = $this->operations()[$operation];

        return $this->document()->child('paths')->child($path)->child($method);
    }

    /** @param list<string> $pointer */
    private function check(mixed $value, array $pointer, string $prefix = ''): void
    {
        $unreadable = self::unreadable($value, $prefix);
        if (null !== $unreadable) {
            throw Problem::field($unreadable, 'Caractère interdit.');
        }
        $uri = self::URI.'#/'.implode('/', array_map(
            static fn (string $part): string => rawurlencode(str_replace(['~', '/'], ['~0', '~1'], $part)),
            $pointer,
        ));
        $error = $this->validator()->validate($value, $uri)->error();
        if (null !== $error) {
            $errors = [];
            $leaves = self::leaves($error);
            // Un champ refusé ailleurs est aussi vu comme « non évalué » : ne garder que la vraie cause.
            $causes = array_filter($leaves, static fn (array $leaf): bool => 'unevaluatedProperties' !== $leaf[2]);
            foreach ($causes ?: $leaves as [$field, $detail]) {
                $errors[$prefix.$field] ??= ['pointer' => $prefix.$field, 'detail' => $detail];
            }
            throw Problem::invalid(array_values($errors));
        }
    }

    /** PostgreSQL refuse U+0000, et JSON n'admet que de l'UTF-8. */
    private static function unreadable(mixed $value, string $pointer): ?string
    {
        if (\is_string($value)) {
            return str_contains($value, "\0") || !mb_check_encoding($value, 'UTF-8') ? $pointer : null;
        }
        foreach (\is_array($value) || $value instanceof \stdClass ? (array) $value : [] as $key => $item) {
            $found = str_contains((string) $key, "\0") ? $pointer : self::unreadable($item, $pointer.'/'.self::escape((string) $key));
            if (null !== $found) {
                return $found;
            }
        }

        return null;
    }

    /** @return list<array{string, string, string}> pointeur, message et mot-clé de chaque champ fautif */
    private static function leaves(ValidationError $error): array
    {
        $pointer = '';
        foreach ($error->data()->fullPath() as $part) {
            $pointer .= '/'.self::escape((string) $part);
        }
        /** @var list<ValidationError> $children */
        $children = $error->subErrors();
        if (\in_array($error->keyword(), ['oneOf', 'anyOf'], true)) {
            // La branche utile est celle dont le discriminant correspond.
            $children = array_values(array_filter($children, static fn (ValidationError $child): bool => !self::concerns($child, 'const')));
            if (1 !== \count($children)) {
                return [[$pointer, 'Aucune des formes prévues ne correspond.', $error->keyword()]];
            }
        }
        if ([] !== $children && !\in_array($error->keyword(), ['additionalProperties', 'unevaluatedProperties'], true)) {
            return array_merge(...array_map(self::leaves(...), $children));
        }
        $arguments = new Fields($error->args());
        $names = match ($error->keyword()) {
            'additionalProperties', 'unevaluatedProperties' => $arguments->array('properties'),
            'required', 'dependentRequired' => (array) ($arguments->values['missing'] ?? []),
            default => [],
        };
        $message = self::MESSAGES[$error->keyword()] ?? 'Valeur refusée.';
        $named = array_filter($names, is_string(...));

        return [] === $named ? [[$pointer, $message, $error->keyword()]] : array_values(array_map(
            static fn (string $name): array => [$pointer.'/'.self::escape($name), $message, $error->keyword()],
            $named,
        ));
    }

    private static function concerns(ValidationError $error, string $keyword): bool
    {
        /** @var list<ValidationError> $children */
        $children = $error->subErrors();

        return $keyword === $error->keyword()
            || array_any($children, static fn (ValidationError $child): bool => self::concerns($child, $keyword));
    }

    private static function escape(string $part): string
    {
        return str_replace(['~', '/'], ['~0', '~1'], $part);
    }

    private function validator(): Validator
    {
        if (null === $this->validator) {
            $this->validator = new Validator(max_errors: 20, stop_at_first_error: false);
            $this->validator->parser()->setDefaultDraftVersion('2020-12')->setOption('allowDefaults', false);
            $this->validator->resolver()?->registerRaw($this->json(), self::URI);
        }

        return $this->validator;
    }

    private function document(): Fields
    {
        return $this->document ??= new Fields(['contract' => $this->json()])->json('contract');
    }

    private function json(): string
    {
        $cache = new ConfigCache($this->cache, $this->debug);
        if (!$cache->isFresh()) {
            $document = Yaml::parseFile($this->path, Yaml::PARSE_OBJECT_FOR_MAP | Yaml::PARSE_EXCEPTION_ON_INVALID_TYPE);
            $cache->write(json_encode($document, Reply::JSON), [new FileResource($this->path)]);
        }

        return $this->json ??= (string) file_get_contents($cache->getPath());
    }
}
