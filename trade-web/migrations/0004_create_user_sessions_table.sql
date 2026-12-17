CREATE TABLE bus_user_sessions (
    id UUID NOT NULL,
    user_id UUID NOT NULL,
    token_hash TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    CONSTRAINT bus_user_sessions_pkey PRIMARY KEY (id),
    CONSTRAINT bus_user_sessions_token_hash_unique UNIQUE (token_hash),
    CONSTRAINT bus_user_sessions_token_hash_not_empty CHECK (
        char_length(token_hash) > 0
    )
);

CREATE INDEX bus_user_sessions_user_id_idx
    ON bus_user_sessions (user_id)
    WHERE revoked_at IS NULL;
