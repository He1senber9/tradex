CREATE TABLE bus_resources (
    id UUID NOT NULL,
    resource_type TEXT NOT NULL,
    resource_key TEXT NOT NULL,
    resource_name TEXT NOT NULL DEFAULT '',
    parent_id UUID,
    description TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    deleted_at TIMESTAMPTZ,
    CONSTRAINT bus_resources_pkey PRIMARY KEY (id),
    CONSTRAINT bus_resources_type_length CHECK (
        char_length(btrim(resource_type)) BETWEEN 1 AND 50
    ),
    CONSTRAINT bus_resources_key_length CHECK (
        char_length(btrim(resource_key)) BETWEEN 1 AND 100
    ),
    CONSTRAINT bus_resources_name_length CHECK (
        char_length(resource_name) <= 100
    ),
    CONSTRAINT bus_resources_description_length CHECK (
        char_length(description) <= 500
    )
);

CREATE UNIQUE INDEX bus_resources_active_key_unique
    ON bus_resources (
        resource_type,
        resource_key,
        COALESCE(parent_id, '00000000-0000-0000-0000-000000000000'::uuid)
    )
    WHERE deleted_at IS NULL;

CREATE INDEX bus_resources_type_idx
    ON bus_resources (resource_type)
    WHERE deleted_at IS NULL;

CREATE INDEX bus_resources_parent_id_idx
    ON bus_resources (parent_id)
    WHERE deleted_at IS NULL;

INSERT INTO bus_resources (
    id, resource_type, resource_key, resource_name, parent_id, description, created_at, updated_at
)
SELECT
    md5('STRATEGY_TYPE:' || type)::uuid,
    'STRATEGY_TYPE',
    type,
    type,
    NULL,
    '',
    NOW(),
    NOW()
FROM (
    SELECT DISTINCT strategy_type AS type FROM bus_strategies
    UNION
    SELECT DISTINCT strategy_type AS type FROM bus_strategy_templates
) types
ON CONFLICT DO NOTHING;

INSERT INTO bus_resources (
    id, resource_type, resource_key, resource_name, parent_id, description, created_at, updated_at
)
SELECT
    md5('STRATEGY_PARAMETER:' || x.strategy_type || ':' || x.param_key)::uuid,
    'STRATEGY_PARAMETER',
    x.param_key,
    x.param_key,
    r.id,
    '',
    NOW(),
    NOW()
FROM (
    SELECT DISTINCT s.strategy_type, p.param_key
    FROM bus_strategy_parameters p
    JOIN bus_strategies s ON s.id = p.strategy_id
    UNION
    SELECT DISTINCT t.strategy_type, kv.param_key
    FROM bus_strategy_templates t
    CROSS JOIN LATERAL jsonb_each(t.default_parameters::jsonb)
        AS kv(param_key, param_value)
    WHERE t.default_parameters LIKE '{%'
) x
JOIN bus_resources r
    ON r.resource_type = 'STRATEGY_TYPE'
   AND r.resource_key = x.strategy_type
   AND r.parent_id IS NULL
   AND r.deleted_at IS NULL
ON CONFLICT DO NOTHING;

ALTER TABLE bus_strategies
    ADD COLUMN strategy_type_id UUID;

UPDATE bus_strategies s
SET strategy_type_id = r.id
FROM bus_resources r
WHERE r.resource_type = 'STRATEGY_TYPE'
  AND r.resource_key = s.strategy_type
  AND r.parent_id IS NULL
  AND r.deleted_at IS NULL;

ALTER TABLE bus_strategies
    ALTER COLUMN strategy_type_id SET NOT NULL;

ALTER TABLE bus_strategies
    DROP CONSTRAINT IF EXISTS bus_strategies_type_length;

DROP INDEX IF EXISTS bus_strategies_type_idx;

ALTER TABLE bus_strategies
    DROP COLUMN strategy_type;

CREATE INDEX bus_strategies_type_id_idx
    ON bus_strategies (strategy_type_id)
    WHERE deleted_at IS NULL;

ALTER TABLE bus_strategy_templates
    ADD COLUMN strategy_type_id UUID;

UPDATE bus_strategy_templates t
SET strategy_type_id = r.id
FROM bus_resources r
WHERE r.resource_type = 'STRATEGY_TYPE'
  AND r.resource_key = t.strategy_type
  AND r.parent_id IS NULL
  AND r.deleted_at IS NULL;

ALTER TABLE bus_strategy_templates
    ALTER COLUMN strategy_type_id SET NOT NULL;

ALTER TABLE bus_strategy_templates
    DROP CONSTRAINT IF EXISTS bus_strategy_templates_type_length;

DROP INDEX IF EXISTS bus_strategy_templates_type_idx;

ALTER TABLE bus_strategy_templates
    DROP COLUMN strategy_type;

CREATE INDEX bus_strategy_templates_type_id_idx
    ON bus_strategy_templates (strategy_type_id)
    WHERE deleted_at IS NULL;

ALTER TABLE bus_strategy_parameters
    ADD COLUMN param_resource_id UUID;

UPDATE bus_strategy_parameters p
SET param_resource_id = r.id
FROM bus_strategies s, bus_resources r
WHERE s.id = p.strategy_id
  AND r.resource_type = 'STRATEGY_PARAMETER'
  AND r.resource_key = p.param_key
  AND r.parent_id = s.strategy_type_id
  AND r.deleted_at IS NULL;

ALTER TABLE bus_strategy_parameters
    ALTER COLUMN param_resource_id SET NOT NULL;

DROP INDEX IF EXISTS bus_strategy_parameters_strategy_key_unique;

ALTER TABLE bus_strategy_parameters
    DROP COLUMN param_key;

CREATE UNIQUE INDEX bus_strategy_parameters_strategy_resource_unique
    ON bus_strategy_parameters (strategy_id, param_resource_id);
