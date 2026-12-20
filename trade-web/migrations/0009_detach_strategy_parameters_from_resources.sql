ALTER TABLE bus_strategy_parameters
    ADD COLUMN param_key TEXT;

UPDATE bus_strategy_parameters p
SET param_key = r.resource_key
FROM bus_resources r
WHERE r.id = p.param_resource_id;

ALTER TABLE bus_strategy_parameters
    ALTER COLUMN param_key SET NOT NULL;

ALTER TABLE bus_strategy_parameters
    ADD CONSTRAINT bus_strategy_parameters_key_length CHECK (
        char_length(btrim(param_key)) BETWEEN 1 AND 100
    );

DROP INDEX IF EXISTS bus_strategy_parameters_strategy_resource_unique;

ALTER TABLE bus_strategy_parameters
    DROP COLUMN param_resource_id;

CREATE UNIQUE INDEX bus_strategy_parameters_strategy_key_unique
    ON bus_strategy_parameters (strategy_id, param_key);

DELETE FROM bus_resources
WHERE resource_type = 'STRATEGY_PARAMETER';
