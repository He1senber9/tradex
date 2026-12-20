CREATE TABLE bus_klines (
    id UUID NOT NULL,
    exchange TEXT NOT NULL,
    symbol TEXT NOT NULL,
    interval TEXT NOT NULL,
    open_time TIMESTAMPTZ NOT NULL,
    open NUMERIC(24, 8) NOT NULL,
    high NUMERIC(24, 8) NOT NULL,
    low NUMERIC(24, 8) NOT NULL,
    close NUMERIC(24, 8) NOT NULL,
    volume NUMERIC(24, 8) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_klines_pkey PRIMARY KEY (id)
);
CREATE UNIQUE INDEX bus_klines_key_unique
    ON bus_klines (exchange, symbol, interval, open_time);
CREATE INDEX bus_klines_lookup_idx
    ON bus_klines (exchange, symbol, interval, open_time);

CREATE TABLE bus_backtest_runs (
    id UUID NOT NULL,
    strategy_id UUID NOT NULL,
    strategy_name TEXT NOT NULL,
    strategy_type TEXT NOT NULL,
    symbol TEXT NOT NULL,
    interval TEXT NOT NULL,
    start_time TIMESTAMPTZ NOT NULL,
    end_time TIMESTAMPTZ NOT NULL,
    initial_capital NUMERIC(24, 8) NOT NULL,
    fee_rate NUMERIC(12, 8) NOT NULL,
    slippage_rate NUMERIC(12, 8) NOT NULL,
    position_ratio NUMERIC(12, 8) NOT NULL,
    result_json TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT bus_backtest_runs_pkey PRIMARY KEY (id)
);
