CREATE TABLE starling_migration (name VARCHAR(190) PRIMARY KEY, applied_at_ms BIGINT NOT NULL);
CREATE TABLE account (server_id BIGINT NOT NULL, id BIGINT NOT NULL, name VARCHAR(190) NOT NULL, email VARCHAR(190) NOT NULL, cert_hash BLOB NULL, password BLOB NULL, totp_secret BLOB NULL, texture_hash BLOB NULL, comment_hash BLOB NULL, created_at_ms BIGINT NOT NULL, last_active_ms BIGINT NOT NULL, PRIMARY KEY (server_id, id));
CREATE TABLE blob (hash BLOB NOT NULL PRIMARY KEY, bytes BLOB NOT NULL, size BIGINT NOT NULL, refs BIGINT NOT NULL);
CREATE TABLE account_setting (server_id BIGINT NOT NULL, account_id BIGINT NOT NULL, k VARCHAR(190) NOT NULL, v TEXT NOT NULL, PRIMARY KEY (server_id, account_id, k));
CREATE TABLE account_device (server_id BIGINT NOT NULL, account_id BIGINT NOT NULL, device_id VARCHAR(64) NOT NULL, secret_hash BLOB NOT NULL, name VARCHAR(190) NOT NULL, added_at_ms BIGINT NOT NULL, last_seen_ms BIGINT NOT NULL, signed_out BIGINT NOT NULL, PRIMARY KEY (server_id, account_id, device_id));
CREATE TABLE account_record (server_id BIGINT NOT NULL, account_id BIGINT NOT NULL, k VARCHAR(190) NOT NULL, v BLOB NOT NULL, updated_at_ms BIGINT NOT NULL, PRIMARY KEY (server_id, account_id, k));
CREATE UNIQUE INDEX ux_account_name ON account(server_id, name);
CREATE INDEX ix_account_cert ON account(server_id, cert_hash);
