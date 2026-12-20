# Trade Web

`trade-web` exposes a versioned user resource API. The public entry point is
`trade_web::app()`, while HTTP adaptation, business rules, and PostgreSQL access
are separated into handlers, services, and repositories.

The root workspace README contains architecture, CI and container deployment
instructions.

## Run locally

```bash
cp config.example.yml config.yml
# edit config.yml: set database.url and auth.api_token
docker compose up -d postgres
cargo run -p trade-web
```

Generate a secure API token before starting:

```bash
openssl rand -hex 32
```

Set the generated value as `auth.api_token` in `config.yml`. The file path can be
overridden with the `CONFIG_FILE` environment variable; individual settings can
still be overridden by environment variables (`DATABASE_URL`, `API_TOKEN`,
`LOG_FORMAT`, ...).

Logs are written to both stdout and a rolling file (`logs/trade-web_<date>.log`,
e.g. `logs/trade-web_2026-12-18.log`). Files roll over on a new day or when they
exceed the configured size (default 10 MiB), and up to the configured number of
files (default 7) are kept. Configure `logging.dir`, `logging.file_name`,
`logging.max_size_mb`, `logging.max_files`, `logging.format`, and
`logging.filter` in `config.yml`.

## API

All `/api/v1/users` routes require:

```http
Authorization: Bearer <API_TOKEN>
```

`POST /api/v1/auth/register
POST /api/v1/auth/login
POST /api/v1/auth/logout` is public and accepts `name`, `email`, and
`password`. Passwords are hashed with Argon2id and stored separately in
`bus_user_credentials`, linked to `bus_users` by `user_id`. Passwords and hashes
are never returned by the API. Both tables have independent UUID primary keys;
there is no database foreign key, and registration maintains both rows in one
transaction. Production deployments should add rate limiting and email
verification before exposing registration directly to the public internet.

Error messages are localized using `Accept-Language` (`zh-CN` and `en-US`). The
response includes `Content-Language` and `Vary: Accept-Language`; stable error
codes do not change with language. Set `DEFAULT_LOCALE` to choose the fallback
language when no supported language matches.

The shared API token is intended for trusted service-to-service access. Replace it
with user identity and role-based authorization before exposing the API directly
to untrusted end users.

```text
POST   /api/v1/auth/register
GET    /api/v1/users?page=1&page_size=20
POST   /api/v1/users
GET    /api/v1/users/{id}
PATCH  /api/v1/users/{id}
DELETE /api/v1/users/{id}
GET    /api/v1/market/quotes?page=1&page_size=20
POST   /api/v1/market/quotes
GET    /api/v1/market/quotes/{id}
PATCH  /api/v1/market/quotes/{id}
DELETE /api/v1/market/quotes/{id}
GET    /api/v1/market/exchange/ticker[?symbol=BTC-USDT]
GET    /api/v1/positions?page=1&page_size=20[&user_id=<uuid>]
POST   /api/v1/positions
GET    /api/v1/positions/{id}
PATCH  /api/v1/positions/{id}
DELETE /api/v1/positions/{id}
GET    /api/v1/orders?page=1&page_size=20[&user_id=<uuid>&status=pending]
POST   /api/v1/orders
GET    /api/v1/orders/{id}
PATCH  /api/v1/orders/{id}
DELETE /api/v1/orders/{id}
```

Register a user:

```bash
curl -X POST http://localhost:3000/api/v1/auth/register \
  -H "Content-Type: application/json" \
  -d '{"name":"Alice","email":"alice@example.com","password":"correct horse battery staple"}'
```

Create a user:

```bash
curl -X POST http://localhost:3000/api/v1/users \
  -H "Authorization: Bearer $API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"name":"Alice","email":"alice@example.com"}'
```

Create a market quote (decimal fields are transferred as strings):

```bash
curl -X POST http://localhost:3000/api/v1/market/quotes \
  -H "Authorization: Bearer $API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"symbol":"AAPL","name":"Apple","price":"189.12","change_percent":"1.25"}'
```

Read the live Binance ticker used by the market page (defaults to `BTC-USDT`):

```bash
curl http://localhost:3000/api/v1/market/exchange/ticker \
  -H "Authorization: Bearer $API_TOKEN"
```

The upstream base URL defaults to `https://data-api.binance.vision` because
`api.binance.com` is unreachable from some networks; override it with
`market.binance_base_url` in `config.yml` or `MARKET_BINANCE_BASE_URL`. Upstream
failures map to `502` with error code `EXCHANGE_UNAVAILABLE`.

Position responses include `market_price`, `market_value` and `unrealized_pnl`
when a market quote with the same symbol exists.

Create a position after obtaining a user ID:

```bash
curl -X POST http://localhost:3000/api/v1/positions \
  -H "Authorization: Bearer $API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"user_id":"<user-uuid>","symbol":"AAPL","quantity":10,"avg_cost":"180.25"}'
```

Create an order (side is `buy` or `sell`; new orders start as `pending`):

```bash
curl -X POST http://localhost:3000/api/v1/orders \
  -H "Authorization: Bearer $API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"user_id":"<user-uuid>","symbol":"AAPL","side":"buy","quantity":10,"price":"189.12"}'
```

Only pending orders can transition to `filled` or `cancelled` via
`PATCH /api/v1/orders/{id}`.

`POST /api/v1/auth/login` accepts `email` and `password` and returns an opaque
session token valid for 24 hours. Only its SHA-256 hash is stored in
`bus_user_sessions`. The token can be used like an API token with
`Authorization: Bearer <token>`; `POST /api/v1/auth/logout` revokes it and
`GET /api/v1/auth/me` returns the current user.

Service tokens retain administrative access. Session tokens are scoped to the
owning user for positions and orders, can read market quotes, and receive
`403 FORBIDDEN` for user/quote management or other users' resources.

OpenAPI and Swagger UI are public and available at `/openapi.json` and `/docs`.
Liveness is available at `/health` and `/health/live`; database readiness is
available at `/health/ready`.

## Quality checks

```bash
cargo fmt -p trade-web -- --check
cargo clippy -p trade-web --all-targets -- -D warnings
cargo test -p trade-web

# Optional PostgreSQL integration test against a disposable database.
TEST_DATABASE_URL=postgres://tradex:tradex_local_password@127.0.0.1:5432/tradex \
  cargo test -p trade-web --test postgres_user_service -- --ignored
```
