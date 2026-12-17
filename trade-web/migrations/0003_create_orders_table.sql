CREATE TABLE bus_orders (
    id UUID NOT NULL,
    user_id UUID NOT NULL,
    symbol TEXT NOT NULL,
    side TEXT NOT NULL,
    quantity BIGINT NOT NULL,
    price NUMERIC(20, 4) NOT NULL,
    status TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    deleted_at TIMESTAMPTZ,
    CONSTRAINT bus_orders_pkey PRIMARY KEY (id),
    CONSTRAINT bus_orders_side_valid CHECK (side IN ('buy', 'sell')),
    CONSTRAINT bus_orders_status_valid CHECK (status IN ('pending', 'filled', 'cancelled')),
    CONSTRAINT bus_orders_symbol_length CHECK (
        char_length(symbol) BETWEEN 1 AND 20
    ),
    CONSTRAINT bus_orders_quantity_positive CHECK (quantity > 0),
    CONSTRAINT bus_orders_price_non_negative CHECK (price >= 0)
);

CREATE INDEX bus_orders_user_id_idx
    ON bus_orders (user_id)
    WHERE deleted_at IS NULL;

CREATE INDEX bus_orders_status_idx
    ON bus_orders (status)
    WHERE deleted_at IS NULL;
