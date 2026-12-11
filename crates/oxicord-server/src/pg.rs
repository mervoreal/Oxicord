//! PostgreSQL implementation of [`Store`].
//!
//! Every mutation is durable before it is acknowledged. Message payloads are
//! `BYTEA` and are never interpreted here.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine;
use tokio::sync::Mutex;
use tokio_postgres::{Client, NoTls, Row};

use crate::{
    domain::{
        Account, AccountSecret, Channel, Envelope, Guild, GuildAccess, GuildMember, Id, Invite,
        NewInvite, Provider, Role, StoreError,
    },
    store::Store,
};

const SCHEMA: &str = include_str!("../migrations/0001_init.sql");

pub struct PgStore {
    client: Arc<Mutex<Client>>,
}

impl PgStore {
    pub async fn connect(url: &str) -> Result<Self, StoreError> {
        let (client, connection) = tokio_postgres::connect(url, NoTls)
            .await
            .map_err(|error| StoreError(format!("database connection: {error}")))?;
        tokio::spawn(async move {
            if let Err(error) = connection.await {
                eprintln!("oxicord-server: postgres connection closed: {error}");
            }
        });
        client.batch_execute(SCHEMA).await?;
        Ok(Self { client: Arc::new(Mutex::new(client)) })
    }
}

fn provider(row: &Row, column: &str) -> Provider {
    let value: String = row.get(column);
    Provider::parse(&value).unwrap_or(Provider::Oxicord)
}

fn account_row(row: &Row) -> Account {
    Account {
        id: Id(row.get::<_, i64>("id") as u64),
        username: row.get("username"),
        provider: provider(row, "provider"),
        created_at: row.get("created_at"),
    }
}

fn guild_row(row: &Row) -> Guild {
    Guild {
        id: Id(row.get::<_, i64>("id") as u64),
        name: row.get("name"),
        owner_id: Id(row.get::<_, i64>("owner_id") as u64),
        provider: provider(row, "provider"),
        created_at: row.get("created_at"),
    }
}

fn channel_row(row: &Row) -> Channel {
    Channel {
        id: Id(row.get::<_, i64>("id") as u64),
        guild_id: Id(row.get::<_, i64>("guild_id") as u64),
        name: row.get("name"),
        readonly: row.get("readonly"),
        provider: provider(row, "provider"),
        created_at: row.get("created_at"),
    }
}

fn role_value(row: &Row, column: &str) -> Role {
    Role::parse(&row.get::<_, String>(column)).unwrap_or(Role::Member)
}

fn invite_row(row: &Row) -> Invite {
    Invite {
        code: row.get("code"),
        guild_id: Id(row.get::<_, i64>("guild_id") as u64),
        role: role_value(row, "role"),
        created_by: Id(row.get::<_, i64>("created_by") as u64),
        max_uses: row.get::<_, i64>("max_uses").max(0) as u32,
        uses: row.get::<_, i64>("uses").max(0) as u32,
        expires_at: row.get("expires_at"),
        channel_id: row.get::<_, Option<i64>>("channel_id").map(|id| Id(id as u64)),
        provider: provider(row, "provider"),
    }
}

fn envelope_row(row: &Row) -> Envelope {
    let bytes: Vec<u8> = row.get("payload");
    Envelope {
        id: Id(row.get::<_, i64>("id") as u64),
        channel_id: Id(row.get::<_, i64>("channel_id") as u64),
        guild_id: Id(row.get::<_, i64>("guild_id") as u64),
        author_id: Id(row.get::<_, i64>("author_id") as u64),
        provider: provider(row, "provider"),
        payload: base64::engine::general_purpose::STANDARD.encode(bytes),
        payload_encoding: row.get("payload_encoding"),
        created_at: row.get("created_at"),
        nonce: row.get("nonce"),
    }
}

#[async_trait]
impl Store for PgStore {
    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
        now: i64,
    ) -> Result<Account, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_one(
                "INSERT INTO accounts (username, password_hash, provider, created_at)
                 VALUES ($1, $2, 'oxicord', $3)
                 RETURNING id, username, provider, created_at",
                &[&username, &password_hash, &now],
            )
            .await;
        match row {
            Ok(row) => Ok(account_row(&row)),
            Err(error)
                if error.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) =>
            {
                Err(StoreError("username_taken".into()))
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn account_auth(&self, username: &str) -> Result<Option<AccountSecret>, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_opt(
                "SELECT id, username, provider, created_at, password_hash
                 FROM accounts WHERE username = $1",
                &[&username],
            )
            .await?;
        Ok(row.map(|row| AccountSecret {
            account: account_row(&row),
            password_hash: row.get("password_hash"),
        }))
    }

    async fn add_session(
        &self,
        token_hash: &str,
        account: Id,
        now: i64,
    ) -> Result<(), StoreError> {
        let client = self.client.lock().await;
        client
            .execute(
                "INSERT INTO sessions (token_hash, account_id, created_at)
                 VALUES ($1, $2, $3) ON CONFLICT (token_hash) DO NOTHING",
                &[&token_hash, &(account.0 as i64), &now],
            )
            .await?;
        Ok(())
    }

    async fn account_for_token(&self, token_hash: &str) -> Result<Option<Account>, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_opt(
                "SELECT a.id, a.username, a.provider, a.created_at
                 FROM sessions s JOIN accounts a ON a.id = s.account_id
                 WHERE s.token_hash = $1",
                &[&token_hash],
            )
            .await?;
        Ok(row.map(|row| account_row(&row)))
    }

    async fn create_guild(
        &self,
        name: &str,
        owner: Id,
        now: i64,
    ) -> Result<Guild, StoreError> {
        let mut client = self.client.lock().await;
        let transaction = client.transaction().await?;
        let row = transaction
            .query_one(
                "INSERT INTO guilds (name, owner_id, provider, created_at)
                 VALUES ($1, $2, 'oxicord', $3)
                 RETURNING id, name, owner_id, provider, created_at",
                &[&name, &(owner.0 as i64), &now],
            )
            .await?;
        let guild = guild_row(&row);
        transaction
            .execute(
                "INSERT INTO memberships (guild_id, account_id, role, created_at)
                 VALUES ($1, $2, 'owner', $3)",
                &[&(guild.id.0 as i64), &(owner.0 as i64), &now],
            )
            .await?;
        transaction.commit().await?;
        Ok(guild)
    }

    async fn guild(&self, id: Id) -> Result<Option<Guild>, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_opt(
                "SELECT id, name, owner_id, provider, created_at FROM guilds WHERE id = $1",
                &[&(id.0 as i64)],
            )
            .await?;
        Ok(row.map(|row| guild_row(&row)))
    }

    async fn role(&self, guild: Id, account: Id) -> Result<Option<Role>, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_opt(
                "SELECT role FROM memberships WHERE guild_id = $1 AND account_id = $2",
                &[&(guild.0 as i64), &(account.0 as i64)],
            )
            .await?;
        Ok(row.map(|row| role_value(&row, "role")))
    }

    async fn guilds_for(&self, account: Id) -> Result<Vec<GuildAccess>, StoreError> {
        let client = self.client.lock().await;
        let rows = client
            .query(
                "SELECT g.id, g.name, g.owner_id, g.provider, g.created_at, m.role
                 FROM memberships m JOIN guilds g ON g.id = m.guild_id
                 WHERE m.account_id = $1 ORDER BY g.id",
                &[&(account.0 as i64)],
            )
            .await?;
        let mut access = Vec::with_capacity(rows.len());
        for row in rows {
            let guild = guild_row(&row);
            let channels = client
                .query(
                    "SELECT id, guild_id, name, readonly, provider, created_at
                     FROM channels WHERE guild_id = $1 ORDER BY id",
                    &[&(guild.id.0 as i64)],
                )
                .await?
                .iter()
                .map(channel_row)
                .collect();
            access.push(GuildAccess { guild, role: role_value(&row, "role"), channels });
        }
        Ok(access)
    }

    async fn add_member(
        &self,
        guild: Id,
        account: Id,
        role: Role,
        now: i64,
    ) -> Result<(), StoreError> {
        let client = self.client.lock().await;
        client
            .execute(
                "INSERT INTO memberships (guild_id, account_id, role, created_at)
                 VALUES ($1, $2, $3, $4) ON CONFLICT (guild_id, account_id) DO NOTHING",
                &[&(guild.0 as i64), &(account.0 as i64), &role.as_str(), &now],
            )
            .await?;
        Ok(())
    }

    async fn members(&self, guild: Id) -> Result<Vec<GuildMember>, StoreError> {
        let client = self.client.lock().await;
        let rows = client
            .query(
                "SELECT a.id, a.username, a.provider, a.created_at, m.role
                 FROM memberships m JOIN accounts a ON a.id = m.account_id
                 WHERE m.guild_id = $1 ORDER BY a.id",
                &[&(guild.0 as i64)],
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| GuildMember { account: account_row(row), role: role_value(row, "role") })
            .collect())
    }

    async fn create_channel(
        &self,
        guild: Id,
        name: &str,
        readonly: bool,
        now: i64,
    ) -> Result<Channel, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_one(
                "INSERT INTO channels (guild_id, name, readonly, provider, created_at)
                 VALUES ($1, $2, $3, 'oxicord', $4)
                 RETURNING id, guild_id, name, readonly, provider, created_at",
                &[&(guild.0 as i64), &name, &readonly, &now],
            )
            .await?;
        Ok(channel_row(&row))
    }

    async fn channel(&self, id: Id) -> Result<Option<Channel>, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_opt(
                "SELECT id, guild_id, name, readonly, provider, created_at
                 FROM channels WHERE id = $1",
                &[&(id.0 as i64)],
            )
            .await?;
        Ok(row.map(|row| channel_row(&row)))
    }

    async fn channels_for(&self, guild: Id) -> Result<Vec<Channel>, StoreError> {
        let client = self.client.lock().await;
        let rows = client
            .query(
                "SELECT id, guild_id, name, readonly, provider, created_at
                 FROM channels WHERE guild_id = $1 ORDER BY id",
                &[&(guild.0 as i64)],
            )
            .await?;
        Ok(rows.iter().map(channel_row).collect())
    }

    async fn create_invite(&self, invite: NewInvite) -> Result<Invite, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_one(
                "INSERT INTO invites
                    (code, guild_id, role, created_by, max_uses, uses, expires_at, channel_id, provider)
                 VALUES ($1, $2, $3, $4, $5, 0, $6, $7, 'oxicord')
                 RETURNING code, guild_id, role, created_by, max_uses, uses, expires_at, channel_id, provider",
                &[
                    &invite.code,
                    &(invite.guild_id.0 as i64),
                    &invite.role.as_str(),
                    &(invite.created_by.0 as i64),
                    &(invite.max_uses as i64),
                    &invite.expires_at,
                    &invite.channel_id.map(|id| id.0 as i64),
                ],
            )
            .await;
        match row {
            Ok(row) => Ok(invite_row(&row)),
            Err(error)
                if error.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) =>
            {
                Err(StoreError("invite_exists".into()))
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn invite(&self, code: &str) -> Result<Option<Invite>, StoreError> {
        let client = self.client.lock().await;
        let row = client
            .query_opt(
                "SELECT code, guild_id, role, created_by, max_uses, uses, expires_at, channel_id, provider
                 FROM invites WHERE code = $1",
                &[&code],
            )
            .await?;
        Ok(row.map(|row| invite_row(&row)))
    }

    async fn redeem_invite(
        &self,
        code: &str,
        account: Id,
        now: i64,
    ) -> Result<Option<Invite>, StoreError> {
        let mut client = self.client.lock().await;
        let transaction = client.transaction().await?;
        let row = transaction
            .query_opt(
                "SELECT code, guild_id, role, created_by, max_uses, uses, expires_at, channel_id, provider
                 FROM invites WHERE code = $1 FOR UPDATE",
                &[&code],
            )
            .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let invite = invite_row(&row);
        if invite.max_uses > 0 && invite.uses >= invite.max_uses {
            return Ok(None);
        }
        if invite.expires_at.is_some_and(|expiry| expiry <= now) {
            return Ok(None);
        }
        transaction
            .execute("UPDATE invites SET uses = uses + 1 WHERE code = $1", &[&code])
            .await?;
        transaction
            .execute(
                "INSERT INTO memberships (guild_id, account_id, role, created_at)
                 VALUES ($1, $2, $3, $4) ON CONFLICT (guild_id, account_id) DO NOTHING",
                &[&(invite.guild_id.0 as i64), &(account.0 as i64), &invite.role.as_str(), &now],
            )
            .await?;
        transaction.commit().await?;
        Ok(Some(Invite { uses: invite.uses + 1, ..invite }))
    }

    async fn append_message(
        &self,
        channel: Id,
        author: Id,
        nonce: &str,
        payload: &str,
        now: i64,
    ) -> Result<(Envelope, bool), StoreError> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .map_err(|error| StoreError(format!("payload: {error}")))?;
        let client = self.client.lock().await;
        let channel_row = client
            .query_opt(
                "SELECT guild_id, provider FROM channels WHERE id = $1",
                &[&(channel.0 as i64)],
            )
            .await?
            .ok_or_else(|| StoreError("unknown_channel".into()))?;
        let guild_id = channel_row.get::<_, i64>("guild_id");
        let provider = channel_row.get::<_, String>("provider");
        let row = client
            .query_one(
                "INSERT INTO messages AS m
                    (channel_id, guild_id, author_id, provider, nonce, payload, payload_encoding, created_at)
                 VALUES ($1, $2, $3, $4, $5, $6, 'base64', $7)
                 ON CONFLICT (channel_id, author_id, nonce)
                 DO UPDATE SET nonce = m.nonce
                 RETURNING id, channel_id, guild_id, author_id, provider, payload,
                           payload_encoding, created_at, nonce, (xmax = 0) AS inserted",
                &[
                    &(channel.0 as i64),
                    &guild_id,
                    &(author.0 as i64),
                    &provider,
                    &nonce,
                    &bytes,
                    &now,
                ],
            )
            .await?;
        let created = row.get::<_, bool>("inserted");
        Ok((envelope_row(&row), created))
    }

    async fn messages_after(
        &self,
        channel: Id,
        after: Option<Id>,
        limit: u32,
    ) -> Result<Vec<Envelope>, StoreError> {
        let client = self.client.lock().await;
        let rows = client
            .query(
                "SELECT id, channel_id, guild_id, author_id, provider, payload,
                        payload_encoding, created_at, nonce
                 FROM messages
                 WHERE channel_id = $1 AND ($2::BIGINT IS NULL OR id > $2)
                 ORDER BY id ASC LIMIT $3",
                &[&(channel.0 as i64), &after.map(|id| id.0 as i64), &(limit as i64)],
            )
            .await?;
        Ok(rows.iter().map(envelope_row).collect())
    }

    async fn messages_before(
        &self,
        channel: Id,
        before: Option<Id>,
        limit: u32,
    ) -> Result<Vec<Envelope>, StoreError> {
        let client = self.client.lock().await;
        let rows = client
            .query(
                "SELECT id, channel_id, guild_id, author_id, provider, payload,
                        payload_encoding, created_at, nonce
                 FROM messages
                 WHERE channel_id = $1 AND ($2::BIGINT IS NULL OR id < $2)
                 ORDER BY id DESC LIMIT $3",
                &[&(channel.0 as i64), &before.map(|id| id.0 as i64), &(limit as i64)],
            )
            .await?;
        let mut envelopes: Vec<_> = rows.iter().map(envelope_row).collect();
        envelopes.reverse();
        Ok(envelopes)
    }
}
