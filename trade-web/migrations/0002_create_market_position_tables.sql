CREATE TABLE bus_market_quotes (
    id UUID NOT NULL,
    symbol TEXT NOT NULL,
    name TEXT NOT NULL,
    price NUMERIC(20, 4) NOT NULL,
    change_percent NUMERIC(10, 4) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_market_quotes_pkey PRIMARY KEY (id),
    CONSTRAINT bus_market_quotes_symbol_unique UNIQUE (symbol),
    CONSTRAINT bus_market_quotes_symbol_length CHECK (
        char_length(symbol) BETWEEN 1 AND 20
    ),
    CONSTRAINT bus_market_quotes_name_length CHECK (
        char_length(btrim(name)) BETWEEN 1 AND 100
    ),
    CONSTRAINT bus_market_quotes_price_non_negative CHECK (price >= 0)
);

CREATE TABLE bus_positions (
    id UUID NOT NULL,
    user_id UUID NOT NULL,
    symbol TEXT NOT NULL,
    quantity BIGINT NOT NULL,
    avg_cost NUMERIC(20, 4) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    deleted_at TIMESTAMPTZ,
    CONSTRAINT bus_positions_pkey PRIMARY KEY (id),
    CONSTRAINT bus_positions_symbol_length CHECK (
        char_length(symbol) BETWEEN 1 AND 20
    ),
    CONSTRAINT bus_positions_quantity_positive CHECK (quantity > 0),
    CONSTRAINT bus_positions_avg_cost_non_negative CHECK (avg_cost >= 0)
);

CREATE UNIQUE INDEX bus_positions_active_user_symbol_unique
    ON bus_positions (user_id, symbol)
    WHERE deleted_at IS NULL;

CREATE INDEX bus_positions_user_id_idx
    ON bus_positions (user_id)
    WHERE deleted_at IS NULL;
