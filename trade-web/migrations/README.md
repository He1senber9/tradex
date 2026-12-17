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
