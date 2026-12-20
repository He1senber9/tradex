ALTER TABLE bus_strategy_templates
    DROP CONSTRAINT IF EXISTS bus_strategy_templates_description_length;

ALTER TABLE bus_strategy_templates
    DROP COLUMN description;
