-- Schema v3 (spec M1-14, R9): servers.insecure_http.
--
-- 1 when the server's URL is http and its host isn't a loopback name, so the
-- API key and messages cross the network in clear text. The servers module
-- sets it; the UI warns about it (Plan §4.8, #142).

ALTER TABLE servers ADD COLUMN insecure_http INTEGER NOT NULL DEFAULT 0
    CHECK (insecure_http IN (0, 1));
