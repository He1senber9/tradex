-- 收益缓存按调用主体（服务 Token 或登录用户）隔离，避免不同调用方共享同一 account_id 的缓存数据。
ALTER TABLE bus_account_profit_events
    ADD COLUMN owner_key TEXT NOT NULL DEFAULT 'service';

ALTER TABLE bus_account_profit_events
    ADD CONSTRAINT bus_account_profit_events_owner_length CHECK (
        char_length(btrim(owner_key)) BETWEEN 1 AND 100
    );

DROP INDEX bus_account_profit_events_account_source_unique;
DROP INDEX bus_account_profit_events_account_time_idx;

CREATE UNIQUE INDEX bus_account_profit_events_owner_account_source_unique
    ON bus_account_profit_events (owner_key, account_id, exchange, source_key);

CREATE INDEX bus_account_profit_events_owner_account_time_idx
    ON bus_account_profit_events (owner_key, account_id, exchange, event_time);

ALTER TABLE bus_account_profit_syncs
    ADD COLUMN owner_key TEXT NOT NULL DEFAULT 'service';

ALTER TABLE bus_account_profit_syncs
    ADD CONSTRAINT bus_account_profit_syncs_owner_length CHECK (
        char_length(btrim(owner_key)) BETWEEN 1 AND 100
    );

DROP INDEX bus_account_profit_syncs_account_exchange_unique;

CREATE UNIQUE INDEX bus_account_profit_syncs_owner_account_exchange_unique
    ON bus_account_profit_syncs (owner_key, account_id, exchange);

ALTER TABLE bus_account_profit_daily_points
    ADD COLUMN owner_key TEXT NOT NULL DEFAULT 'service';

ALTER TABLE bus_account_profit_daily_points
    ADD CONSTRAINT bus_account_profit_daily_points_owner_length CHECK (
        char_length(btrim(owner_key)) BETWEEN 1 AND 100
    );

DROP INDEX bus_account_profit_daily_points_account_date_unique;
DROP INDEX bus_account_profit_daily_points_account_date_idx;

CREATE UNIQUE INDEX bus_account_profit_daily_points_owner_account_date_unique
    ON bus_account_profit_daily_points (owner_key, account_id, exchange, profit_date);

CREATE INDEX bus_account_profit_daily_points_owner_account_date_idx
    ON bus_account_profit_daily_points (owner_key, account_id, profit_date);
