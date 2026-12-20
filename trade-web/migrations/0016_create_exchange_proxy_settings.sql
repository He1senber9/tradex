-- 交易所请求代理配置（单行表，id 固定为 1）。
CREATE TABLE IF NOT EXISTS bus_exchange_proxy_settings (
    id SMALLINT PRIMARY KEY CHECK (id = 1),
    enabled BOOLEAN NOT NULL,
    proxy_url TEXT NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
