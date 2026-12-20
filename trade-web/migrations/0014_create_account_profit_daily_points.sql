CREATE TABLE bus_account_profit_daily_points (
    id UUID NOT NULL,
    account_id UUID NOT NULL,
    exchange TEXT NOT NULL,
    profit_date DATE NOT NULL,
    profit NUMERIC(24, 8) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_account_profit_daily_points_pkey PRIMARY KEY (id),
    CONSTRAINT bus_account_profit_daily_points_exchange_length CHECK (
        char_length(btrim(exchange)) BETWEEN 1 AND 50
    )
);

CREATE UNIQUE INDEX bus_account_profit_daily_points_account_date_unique
    ON bus_account_profit_daily_points (account_id, exchange, profit_date);

CREATE INDEX bus_account_profit_daily_points_account_date_idx
    ON bus_account_profit_daily_points (account_id, profit_date);
