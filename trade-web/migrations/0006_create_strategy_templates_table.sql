CREATE TABLE bus_strategy_templates (
    id UUID NOT NULL,
    name TEXT NOT NULL,
    strategy_type TEXT NOT NULL,
    default_parameters TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    deleted_at TIMESTAMPTZ,
    CONSTRAINT bus_strategy_templates_pkey PRIMARY KEY (id),
    CONSTRAINT bus_strategy_templates_name_length CHECK (
        char_length(btrim(name)) BETWEEN 1 AND 100
    ),
    CONSTRAINT bus_strategy_templates_type_length CHECK (
        char_length(strategy_type) BETWEEN 1 AND 50
    ),
    CONSTRAINT bus_strategy_templates_parameters_length CHECK (
        char_length(default_parameters) <= 4000
    ),
    CONSTRAINT bus_strategy_templates_description_length CHECK (
        char_length(description) <= 500
    )
);

CREATE UNIQUE INDEX bus_strategy_templates_active_name_unique
    ON bus_strategy_templates (lower(name))
    WHERE deleted_at IS NULL;

CREATE INDEX bus_strategy_templates_type_idx
    ON bus_strategy_templates (strategy_type)
    WHERE deleted_at IS NULL;
