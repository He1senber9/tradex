ALTER TABLE bus_strategies
    ADD COLUMN symbol TEXT NOT NULL DEFAULT '';

UPDATE bus_strategies
SET symbol = COALESCE(parameters::jsonb ->> 'symbol', '')
WHERE parameters LIKE '{%';

ALTER TABLE bus_strategies
    ADD CONSTRAINT bus_strategies_symbol_length CHECK (
        char_length(btrim(symbol)) <= 50
    );

ALTER TABLE bus_strategies
    ALTER COLUMN symbol DROP DEFAULT;

CREATE TABLE bus_strategy_parameters (
    id UUID NOT NULL,
    strategy_id UUID NOT NULL,
    param_key TEXT NOT NULL,
    param_value TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_strategy_parameters_pkey PRIMARY KEY (id),
    CONSTRAINT bus_strategy_parameters_key_length CHECK (
        char_length(btrim(param_key)) BETWEEN 1 AND 100
    ),
    CONSTRAINT bus_strategy_parameters_value_length CHECK (
        char_length(param_value) <= 2000
    )
);

CREATE UNIQUE INDEX bus_strategy_parameters_strategy_key_unique
    ON bus_strategy_parameters (strategy_id, param_key);

CREATE INDEX bus_strategy_parameters_strategy_id_idx
    ON bus_strategy_parameters (strategy_id);

INSERT INTO bus_strategy_parameters (
    id, strategy_id, param_key, param_value, created_at, updated_at
)
SELECT
    md5(strategy_id::text || ':' || param_key)::uuid,
    strategy_id,
    param_key,
    param_value,
    created_at,
    updated_at
FROM (
    SELECT
        s.id AS strategy_id,
        kv.key AS param_key,
        kv.value::text AS param_value,
        s.created_at,
        s.updated_at
    FROM bus_strategies s
    CROSS JOIN LATERAL jsonb_each(s.parameters::jsonb) AS kv(key, value)
    WHERE s.parameters LIKE '{%'
      AND kv.key <> 'symbol'
) migrated;

ALTER TABLE bus_strategies
    DROP CONSTRAINT IF EXISTS bus_strategies_parameters_length;

ALTER TABLE bus_strategies
    DROP COLUMN parameters;
