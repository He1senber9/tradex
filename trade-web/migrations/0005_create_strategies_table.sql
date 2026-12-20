CREATE TABLE bus_strategies (
    id UUID NOT NULL,
    name TEXT NOT NULL,
    strategy_type TEXT NOT NULL,
    parameters TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    deleted_at TIMESTAMPTZ,
    CONSTRAINT bus_strategies_pkey PRIMARY KEY (id),
    CONSTRAINT bus_strategies_name_length CHECK (
        char_length(btrim(name)) BETWEEN 1 AND 100
    ),
    CONSTRAINT bus_strategies_type_length CHECK (
        char_length(strategy_type) BETWEEN 1 AND 50
    ),
    CONSTRAINT bus_strategies_parameters_length CHECK (
        char_length(parameters) <= 4000
    ),
    CONSTRAINT bus_strategies_description_length CHECK (
        char_length(description) <= 500
    )
);

CREATE UNIQUE INDEX bus_strategies_active_name_unique
    ON bus_strategies (lower(name))
    WHERE deleted_at IS NULL;

CREATE INDEX bus_strategies_type_idx
    ON bus_strategies (strategy_type)
    WHERE deleted_at IS NULL;
