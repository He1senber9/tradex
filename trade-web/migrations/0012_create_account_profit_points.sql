CREATE TABLE bus_account_profit_points (
    id UUID NOT NULL,
    account_id UUID NOT NULL,
    exchange TEXT NOT NULL,
    range_key TEXT NOT NULL,
    point_time TIMESTAMPTZ NOT NULL,
    profit NUMERIC(24, 8) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_account_profit_points_pkey PRIMARY KEY (id),
    CONSTRAINT bus_account_profit_points_exchange_length CHECK (
        char_length(btrim(exchange)) BETWEEN 1 AND 50
    ),
    CONSTRAINT bus_account_profit_points_range_length CHECK (
        char_length(btrim(range_key)) BETWEEN 1 AND 20
    )
);

CREATE UNIQUE INDEX bus_account_profit_points_account_range_time_unique
    ON bus_account_profit_points (account_id, exchange, range_key, point_time);

CREATE INDEX bus_account_profit_points_account_range_idx
    ON bus_account_profit_points (account_id, range_key, point_time);
