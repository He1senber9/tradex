# Database migrations

SQLx records a checksum for every applied migration. Once a migration has run in
any shared environment, it is immutable: changing even a comment produces
`VersionMismatch` during startup.

## Table conventions

- Application tables use lower-case ASCII `snake_case`.
- Business-domain tables use the `bus_` prefix, for example `bus_users`,
  `bus_orders`, or `bus_order_items`.
- System and infrastructure tables use the `sys_` prefix, for example
  `sys_outbox`, `sys_jobs`, or `sys_idempotency_keys`.
- Every application table defines its own `id UUID PRIMARY KEY`.
- Do not create database foreign keys. Correlation columns such as `user_id`
  are stored as indexed or unique UUID columns, and referential integrity is
  maintained by application transactions.
- Constraints and indexes derive from the full table name, for example
  `bus_users_pkey` and `bus_users_active_email_unique`.
- `_sqlx_migrations` is owned and managed by SQLx. It is the explicit exception
  to these conventions and must not be renamed by application migrations.

New schema changes must be added as a new numbered migration. Do not modify
`0001_create_core_tables.sql` after it has been applied to a shared environment.

## `0001_create_core_tables.sql`

Baseline schema for the user domain:

- `bus_users`: user profile and account lifecycle data.
  - `id`: application-generated UUID primary key.
  - `name`: display name, constrained to 1-100 non-whitespace characters.
  - `email`: lower-case email, constrained to 3-254 characters.
  - `created_at` / `updated_at`: UTC timestamps managed by the application.
  - `deleted_at`: non-null marks a soft-deleted user.
  - `bus_users_active_email_unique`: case-insensitive unique email for active
    users.
- `bus_user_credentials`: login credentials linked to users by `user_id`.
  - `id`: independent UUID primary key.
  - `user_id`: unique correlation column; no database foreign key.
  - `password_hash`: Argon2id PHC string.
  - `password_changed_at` / `created_at` / `updated_at`: UTC timestamps.

## `0002_create_market_position_tables.sql`

Market quote and position domain schema:

- `bus_market_quotes`: read/write market quote snapshots.
  - `id`: application-generated UUID primary key.
  - `symbol`: unique upper-case trading symbol, 1-20 characters.
  - `name`: display name, 1-100 non-whitespace characters.
  - `price`: non-negative quote price with 4 fractional digits.
  - `change_percent`: percentage change with 4 fractional digits.
  - `created_at` / `updated_at`: UTC timestamps managed by the application.
- `bus_positions`: user holdings linked to users by `user_id` without a
  database foreign key.
  - `id`: application-generated UUID primary key.
  - `user_id`: owning user correlation column.
  - `symbol`: upper-case trading symbol, 1-20 characters.
  - `quantity`: positive share/unit quantity.
  - `avg_cost`: non-negative average cost with 4 fractional digits.
  - `created_at` / `updated_at`: UTC timestamps managed by the application.
  - `deleted_at`: non-null marks a soft-deleted position.
  - `bus_positions_active_user_symbol_unique`: one active position per user and
    symbol.

## `0003_create_orders_table.sql`

Order delegation schema:

- `bus_orders`: user order records linked to users by `user_id` without a
  database foreign key.
  - `id`: application-generated UUID primary key.
  - `user_id`: owning user correlation column.
  - `symbol`: upper-case trading symbol, 1-20 characters.
  - `side`: `buy` or `sell`.
  - `quantity`: positive order quantity.
  - `price`: non-negative order price with 4 fractional digits.
  - `status`: `pending`, `filled`, or `cancelled`.
  - `created_at` / `updated_at`: UTC timestamps managed by the application.
  - `deleted_at`: non-null marks a soft-deleted order.

## `0004_create_user_sessions_table.sql`

Login session schema:

- `bus_user_sessions`: opaque bearer session tokens linked to users by
  `user_id` without a database foreign key.
  - `id`: application-generated UUID primary key.
  - `user_id`: owning user correlation column.
  - `token_hash`: unique SHA-256 hex hash of the opaque token; plaintext tokens
    are never stored.
  - `expires_at` / `created_at`: UTC timestamps managed by the application.
  - `revoked_at`: non-null marks a logged-out session.
  - `bus_user_sessions_user_id_idx`: active session lookup by user.

## `0005_create_strategies_table.sql`

Strategy configuration schema:

- `bus_strategies`: strategy configuration records.
  - `id`: application-generated UUID primary key.
  - `name`: strategy name, unique among active records (case-insensitive).
  - `strategy_type`: normalized strategy type identifier, 1-50 characters.
  - `parameters`: JSON object stored as text, up to 4000 characters.
  - `description`: optional description, up to 500 characters.
  - `created_at` / `updated_at`: UTC timestamps managed by the application.
  - `deleted_at`: non-null marks a soft-deleted strategy.

## `0006_create_strategy_templates_table.sql`

Strategy template schema:

- `bus_strategy_templates`: reusable strategy templates with default parameters.
  - `id`: application-generated UUID primary key.
  - `name`: template name, unique among active records (case-insensitive).
  - `strategy_type`: normalized strategy type identifier, 1-50 characters.
  - `default_parameters`: default parameters JSON object stored as text.
  - `description`: optional description, up to 500 characters.
  - `created_at` / `updated_at`: UTC timestamps managed by the application.
  - `deleted_at`: non-null marks a soft-deleted template.

## `0007_split_strategy_parameters.sql`

Strategy instance parameter split schema:

- `bus_strategies`: adds `symbol` for the strategy trading pair, backfills it
  from the legacy `parameters.symbol` JSON field, and drops the inline
  `parameters` column.
- `bus_strategy_parameters`: vertical parameter table linked to strategies by
  `strategy_id` without a database foreign key.
  - `id`: application-generated UUID primary key.
  - `strategy_id`: owning strategy UUID correlation column.
  - `param_key` / `param_value`: parameter name and JSON-encoded value.
  - `bus_strategy_parameters_strategy_key_unique`: unique parameter key per
    strategy.
  - `bus_strategy_parameters_strategy_id_idx`: lookup by strategy.

## `0008_add_resources_table.sql`

Unified resource registry schema:

- `bus_resources`: business resources used by strategy definitions and future
  permission control.
  - `id`: application-generated UUID primary key.
  - `resource_type`: resource category, such as `STRATEGY_TYPE` or
    `STRATEGY_PARAMETER`.
  - `resource_key` / `resource_name`: machine key and display name.
  - `parent_id`: optional parent resource UUID correlation column (for example
    a strategy parameter points to its strategy type), without a database
    foreign key.
  - `bus_resources_active_key_unique`: unique active resource per type, key and
    parent.
- `bus_strategies` / `bus_strategy_templates`: replace inline `strategy_type`
  text with `strategy_type_id` referencing `bus_resources`.
- `bus_strategy_parameters`: replace `param_key` with `param_resource_id`
  referencing `bus_resources`.

## `0009_detach_strategy_parameters_from_resources.sql`

Strategy parameters are dynamic and are no longer stored as resources:

- `bus_strategy_parameters`: re-adds `param_key`, backfills it from the
  temporary parameter resource rows, and drops `param_resource_id`.
- Restores `bus_strategy_parameters_strategy_key_unique` on
  `(strategy_id, param_key)`.
- Removes `STRATEGY_PARAMETER` rows from `bus_resources`; only stable resources
  such as `STRATEGY_TYPE` remain in the resource registry.

## `0010_drop_strategy_description.sql`

- `bus_strategies`: drops the strategy instance `description` column; strategy
  instances no longer carry a description.

## `0011_drop_strategy_template_description.sql`

- `bus_strategy_templates`: drops the template `description` column; strategy
  templates no longer carry a description.

## `0012_create_account_profit_points.sql`

Per-account profit history point storage:

- `bus_account_profit_points`: persisted cumulative profit points keyed by the
  client account UUID, exchange and range.
  - `account_id`: local exchange subaccount UUID correlation column.
  - `exchange`: `binance` or `okx`.
  - `range_key`: `day`, `week`, `month` or `year`.
  - `point_time` / `profit`: time bucket and cumulative profit value.
  - `bus_account_profit_points_account_range_time_unique`: unique point per
    account/exchange/range/time.
  - `bus_account_profit_points_account_range_idx`: fast account history lookup.

## `0013_create_account_profit_events.sql`

Replaces per-range profit snapshots with per-account raw profit events:

- `bus_account_profit_events`: one row per exchange income/bill event.
  - `account_id`, `exchange`: account dimension.
  - `source_key`: exchange transaction / bill ID used for deduplication.
  - `event_time` / `amount`: event time and net profit amount.
  - Unique index on `(account_id, exchange, source_key)` and lookup index on
    `(account_id, exchange, event_time)`.
- `bus_account_profit_syncs`: records the last successful exchange sync time per
  account and exchange.
- Drops `bus_account_profit_points`; all day/week/month/year curves are now
  computed from the persisted account events without querying the exchange on
  range switches.

## `0014_create_account_profit_daily_points.sql`

Daily profit point storage per account:

- `bus_account_profit_daily_points`: one net profit row per account/exchange/UTC
  date.
  - `account_id`, `exchange`: account dimension.
  - `profit_date` / `profit`: UTC date and that day's net profit.
  - Unique index on `(account_id, exchange, profit_date)` and lookup index on
    `(account_id, profit_date)`.
- Week / month / year curves are computed directly from these daily points
  without re-querying exchanges.

## `0015_create_backtest_tables.sql`

- `bus_klines`: cached historical OHLCV data keyed by exchange, symbol,
  interval and open time.
- `bus_backtest_runs`: stored backtest request/result records.

## `0017_scope_profit_history_cache_by_owner.sql`

Scopes the profit history cache by caller identity:

- Adds `owner_key` to `bus_account_profit_events`,
  `bus_account_profit_syncs` and `bus_account_profit_daily_points`
  (`service` for shared API tokens, `user:<uuid>` for user sessions).
- Existing rows default to `service`.
- Replaces the account-scoped unique and lookup indexes with indexes prefixed
  by `owner_key` so different callers never read or overwrite each other's
  cached profit history for the same client-supplied `account_id`.
