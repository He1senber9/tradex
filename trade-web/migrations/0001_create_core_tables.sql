CREATE TABLE bus_users (
    id UUID NOT NULL,
    name TEXT NOT NULL,
    email TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    deleted_at TIMESTAMPTZ,
    CONSTRAINT bus_users_pkey PRIMARY KEY (id),
    CONSTRAINT bus_users_name_length CHECK (
        char_length(btrim(name)) BETWEEN 1 AND 100
    ),
    CONSTRAINT bus_users_email_length CHECK (
        char_length(email) BETWEEN 3 AND 254
    )
);

CREATE UNIQUE INDEX bus_users_active_email_unique
    ON bus_users (lower(email))
    WHERE deleted_at IS NULL;

CREATE TABLE bus_user_credentials (
    id UUID NOT NULL,
    user_id UUID NOT NULL,
    password_hash TEXT NOT NULL,
    password_changed_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_user_credentials_pkey PRIMARY KEY (id),
    CONSTRAINT bus_user_credentials_user_id_unique UNIQUE (user_id),
    CONSTRAINT bus_user_credentials_password_hash_not_empty CHECK (
        char_length(password_hash) > 0
    )
);
