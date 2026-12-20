ALTER TABLE bus_strategies
    DROP CONSTRAINT IF EXISTS bus_strategies_description_length;

ALTER TABLE bus_strategies
    DROP COLUMN description;
