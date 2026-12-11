-- Oxicord local server schema.
-- Payloads are opaque client bytes so a future E2EE envelope is a format
-- change, not a storage change.

CREATE TABLE IF NOT EXISTS accounts (
    id BIGSERIAL PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    provider TEXT NOT NULL DEFAULT 'oxicord',
    created_at BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    account_id BIGINT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    created_at BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS guilds (
    id BIGSERIAL PRIMARY KEY,
    name TEXT NOT NULL,
    owner_id BIGINT NOT NULL REFERENCES accounts(id),
    provider TEXT NOT NULL DEFAULT 'oxicord',
    created_at BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS memberships (
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    account_id BIGINT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (guild_id, account_id)
);

CREATE TABLE IF NOT EXISTS channels (
    id BIGSERIAL PRIMARY KEY,
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    readonly BOOLEAN NOT NULL DEFAULT false,
    encrypted BOOLEAN NOT NULL DEFAULT false,
    mls_owner TEXT,
    provider TEXT NOT NULL DEFAULT 'oxicord',
    created_at BIGINT NOT NULL
);
ALTER TABLE channels ADD COLUMN IF NOT EXISTS encrypted BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE channels ADD COLUMN IF NOT EXISTS mls_owner TEXT;

CREATE TABLE IF NOT EXISTS invites (
    code TEXT PRIMARY KEY,
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    created_by BIGINT NOT NULL REFERENCES accounts(id),
    max_uses BIGINT NOT NULL DEFAULT 0,
    uses BIGINT NOT NULL DEFAULT 0,
    expires_at BIGINT,
    channel_id BIGINT,
    provider TEXT NOT NULL DEFAULT 'oxicord'
);

CREATE TABLE IF NOT EXISTS messages (
    id BIGSERIAL PRIMARY KEY,
    channel_id BIGINT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    author_id BIGINT NOT NULL REFERENCES accounts(id),
    provider TEXT NOT NULL DEFAULT 'oxicord',
    nonce TEXT NOT NULL,
    payload BYTEA NOT NULL,
    payload_encoding TEXT NOT NULL DEFAULT 'base64',
    created_at BIGINT NOT NULL,
    UNIQUE (channel_id, author_id, nonce)
);

CREATE TABLE IF NOT EXISTS channel_members (
    channel_id BIGINT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    account_id BIGINT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (channel_id, account_id)
);

CREATE TABLE IF NOT EXISTS devices (
    id BIGSERIAL PRIMARY KEY,
    account_id BIGINT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    credential TEXT NOT NULL,
    key_package TEXT NOT NULL,
    signing_key TEXT NOT NULL DEFAULT '',
    reserved_channel BIGINT,
    authorized BOOLEAN NOT NULL DEFAULT true,
    pairing_code TEXT,
    token_hash TEXT NOT NULL,
    created_at BIGINT NOT NULL
);
ALTER TABLE devices ADD COLUMN IF NOT EXISTS pairing_code TEXT;
ALTER TABLE devices ADD COLUMN IF NOT EXISTS signing_key TEXT NOT NULL DEFAULT '';
ALTER TABLE devices ADD COLUMN IF NOT EXISTS reserved_channel BIGINT;
ALTER TABLE devices ADD COLUMN IF NOT EXISTS token_hash TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS devices_account ON devices (account_id);

CREATE INDEX IF NOT EXISTS messages_channel_id_id ON messages (channel_id, id);
CREATE INDEX IF NOT EXISTS memberships_account ON memberships (account_id);
