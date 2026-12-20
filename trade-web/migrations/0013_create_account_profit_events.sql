CREATE TABLE bus_account_profit_events (
    id UUID NOT NULL,
    account_id UUID NOT NULL,
    exchange TEXT NOT NULL,
    source_key TEXT NOT NULL,
    event_time TIMESTAMPTZ NOT NULL,
    amount NUMERIC(24, 8) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_account_profit_events_pkey PRIMARY KEY (id),
    CONSTRAINT bus_account_profit_events_exchange_length CHECK (
        char_length(btrim(exchange)) BETWEEN 1 AND 50
    ),
    CONSTRAINT bus_account_profit_events_source_length CHECK (
        char_length(btrim(source_key)) BETWEEN 1 AND 200
    )
);

CREATE UNIQUE INDEX bus_account_profit_events_account_source_unique
    ON bus_account_profit_events (account_id, exchange, source_key);

CREATE INDEX bus_account_profit_events_account_time_idx
    ON bus_account_profit_events (account_id, exchange, event_time);

CREATE TABLE bus_account_profit_syncs (
    id UUID NOT NULL,
    account_id UUID NOT NULL,
    exchange TEXT NOT NULL,
    synced_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_account_profit_syncs_pkey PRIMARY KEY (id)
);

CREATE UNIQUE INDEX bus_account_profit_syncs_account_exchange_unique
    ON bus_account_profit_syncs (account_id, exchange);

DROP TABLE bus_account_profit_points;
