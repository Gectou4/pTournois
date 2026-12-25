# Contexte de construction : la racine du dépôt, pour inclure le contrat.
FROM php:8.6-apache AS base
RUN apt-get update && apt-get install -y --no-install-recommends libonig-dev libpq-dev unzip \
    && docker-php-ext-install -j"$(nproc)" mbstring pdo_pgsql \
    && rm -rf /var/lib/apt/lists/*
COPY --from=composer:2 /usr/bin/composer /usr/bin/composer
ENV COMPOSER_ALLOW_SUPERUSER=1
WORKDIR /repo/api-php

# Composer, le dépôt étant monté dans /repo.
FROM base AS tools

# Tests et analyse statique, sources comprises : le montage d'un dossier Windows est bien plus lent.
FROM base AS test
ENV APP_ENV=test APP_DEBUG=1 APP_SECRET=test DATABASE_URL="postgresql://test@localhost/test?serverVersion=17"
RUN printf 'memory_limit = 1G\nopcache.enable_cli = 1\n' > /usr/local/etc/php/conf.d/test.ini
COPY api-php/composer.json api-php/composer.lock ./
RUN composer install --no-scripts --no-autoloader --no-interaction --no-progress
COPY contract /repo/contract
COPY api-php .
RUN composer dump-autoload && php bin/console cache:warmup

FROM base AS app
ENV APP_ENV=prod APP_DEBUG=0
COPY api-php/composer.json api-php/composer.lock ./
RUN composer install --no-dev --no-scripts --no-autoloader --no-interaction --no-progress
COPY contract/openapi.yaml /repo/contract/openapi.yaml
COPY api-php/bin bin
COPY api-php/config config
COPY api-php/public public
COPY api-php/src src
COPY api-php/docker/apache.conf /etc/apache2/sites-available/000-default.conf
COPY api-php/docker/php.ini /usr/local/etc/php/conf.d/ptournois.ini
COPY --chmod=755 api-php/docker/start.sh /usr/local/bin/start-api
RUN sed -i 's/\r$//' /usr/local/bin/start-api \
    && composer dump-autoload --no-dev --classmap-authoritative \
    && DATABASE_URL="postgresql://build@localhost/build?serverVersion=17" APP_SECRET=build php bin/console cache:warmup \
    && chown -R www-data:www-data var
ENTRYPOINT ["start-api"]
CMD ["apache2-foreground"]
