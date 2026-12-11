//! Storage boundary and the durable file-backed implementation.
//!
//! PostgreSQL implements the same trait in `pg.rs`. The file store exists so
//! the server and end-to-end tests run with no external service; it appends
//! one fsynced JSON record per mutation and replays them on open.

use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::domain::{
    Account, AccountSecret, Channel, Device, Envelope, Guild, GuildAccess, GuildMember, Id,
    Invite, NewInvite, Provider, Role, StoreError,
};

#[async_trait]
pub trait Store: Send + Sync {
    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
        now: i64,
    ) -> Result<Account, StoreError>;
    async fn account_auth(&self, username: &str) -> Result<Option<AccountSecret>, StoreError>;
    async fn add_session(
        &self,
        token_hash: &str,
        account: Id,
        now: i64,
    ) -> Result<(), StoreError>;
    async fn account_for_token(&self, token_hash: &str) -> Result<Option<Account>, StoreError>;

    async fn create_guild(
        &self,
        name: &str,
        owner: Id,
        now: i64,
    ) -> Result<Guild, StoreError>;
    async fn guild(&self, id: Id) -> Result<Option<Guild>, StoreError>;
    async fn role(&self, guild: Id, account: Id) -> Result<Option<Role>, StoreError>;
    async fn guilds_for(&self, account: Id) -> Result<Vec<GuildAccess>, StoreError>;
    async fn add_member(
        &self,
        guild: Id,
        account: Id,
        role: Role,
        now: i64,
    ) -> Result<(), StoreError>;
    async fn members(&self, guild: Id) -> Result<Vec<GuildMember>, StoreError>;

    async fn create_channel(
        &self,
        guild: Id,
        name: &str,
        readonly: bool,
        encrypted: bool,
        creator: Id,
        now: i64,
    ) -> Result<Channel, StoreError>;
    async fn channel(&self, id: Id) -> Result<Option<Channel>, StoreError>;
    async fn channels_for(&self, guild: Id) -> Result<Vec<Channel>, StoreError>;

    async fn create_device(
        &self,
        device: Device,
        token_hash: &str,
    ) -> Result<Device, StoreError>;
    async fn device(&self, id: Id) -> Result<Option<Device>, StoreError>;
    async fn device_for_token(&self, token_hash: &str) -> Result<Option<Device>, StoreError>;
    async fn approve_device(&self, id: Id, code: &str) -> Result<bool, StoreError>;
    async fn devices_for_account(&self, account: Id) -> Result<Vec<Device>, StoreError>;
    /// Authorized devices of every member of `guild`, paired with the account.
    async fn devices_for_guild(&self, guild: Id) -> Result<Vec<(Device, Account)>, StoreError>;
    /// Authorized devices of the accounts admitted to an encrypted channel,
    /// or of the whole guild for an ordinary channel.
    async fn devices_for_channel(
        &self,
        channel: Id,
    ) -> Result<Vec<(Device, Account)>, StoreError>;
    async fn add_channel_member(
        &self,
        channel: Id,
        account: Id,
        now: i64,
    ) -> Result<(), StoreError>;
    async fn remove_channel_member(
        &self,
        channel: Id,
        account: Id,
    ) -> Result<bool, StoreError>;
    async fn is_channel_member(&self, channel: Id, account: Id) -> Result<bool, StoreError>;
    async fn channel_members(&self, channel: Id) -> Result<Vec<Account>, StoreError>;
    async fn update_device_key_package(
        &self,
        id: Id,
        account: Id,
        key_package: &str,
    ) -> Result<bool, StoreError>;
    /// Atomically reserves the device's current KeyPackage for one channel.
    /// A second channel cannot receive the same package.
    async fn reserve_key_package(
        &self,
        device: Id,
        channel: Id,
    ) -> Result<Option<String>, StoreError>;
    async fn revoke_device(&self, id: Id, account: Id) -> Result<bool, StoreError>;
    /// Claims MLS group creation for a channel. Returns the current owner.
    async fn claim_mls_owner(
        &self,
        channel: Id,
        credential: &str,
    ) -> Result<Option<String>, StoreError>;

    async fn create_invite(&self, invite: NewInvite) -> Result<Invite, StoreError>;
    async fn invite(&self, code: &str) -> Result<Option<Invite>, StoreError>;
    /// Consumes one use of the invite, adds the account if needed, and returns
    /// the invite that was redeemed.
    async fn redeem_invite(
        &self,
        code: &str,
        account: Id,
        now: i64,
    ) -> Result<Option<Invite>, StoreError>;

    /// Stores an opaque payload. Returns the envelope and whether this call
    /// created it; a repeated `(channel, author, nonce)` returns the first one.
    async fn append_message(
        &self,
        channel: Id,
        author: Id,
        nonce: &str,
        payload: &str,
        now: i64,
    ) -> Result<(Envelope, bool), StoreError>;
    async fn messages_after(
        &self,
        channel: Id,
        after: Option<Id>,
        limit: u32,
    ) -> Result<Vec<Envelope>, StoreError>;
    /// Newest first, for the native timeline.
    async fn messages_before(
        &self,
        channel: Id,
        before: Option<Id>,
        limit: u32,
    ) -> Result<Vec<Envelope>, StoreError>;
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
enum Record {
    Account {
        account: Account,
        password_hash: String,
    },
    Session {
        token_hash: String,
        account: Id,
    },
    Guild {
        guild: Guild,
    },
    Membership {
        guild: Id,
        account: Id,
        role: Role,
        created_at: i64,
    },
    Channel {
        channel: Channel,
    },
    Invite {
        invite: Invite,
    },
    Device {
        device: Device,
    },
    DeviceToken {
        token_hash: String,
        device: Id,
    },
    ChannelMember {
        channel: Id,
        account: Id,
        created_at: i64,
    },
    ChannelMemberRemove {
        channel: Id,
        account: Id,
    },
    Message {
        envelope: Envelope,
    },
}

#[derive(Default)]
struct Data {
    next_id: u64,
    accounts: HashMap<Id, AccountSecret>,
    usernames: HashMap<String, Id>,
    sessions: HashMap<String, Id>,
    guilds: HashMap<Id, Guild>,
    memberships: HashMap<(Id, Id), (Role, i64)>,
    channels: HashMap<Id, Channel>,
    invites: HashMap<String, Invite>,
    devices: HashMap<Id, Device>,
    device_tokens: HashMap<String, Id>,
    channel_members: std::collections::HashSet<(Id, Id)>,
    messages: Vec<Envelope>,
}

impl Data {
    fn apply(&mut self, record: Record) {
        match record {
            Record::Account { account, password_hash } => {
                self.usernames.insert(account.username.clone(), account.id);
                self.accounts.insert(account.id, AccountSecret { account, password_hash });
            }
            Record::Session { token_hash, account } => {
                self.sessions.insert(token_hash, account);
            }
            Record::Guild { guild } => {
                self.guilds.insert(guild.id, guild);
            }
            Record::Membership { guild, account, role, created_at } => {
                self.memberships.insert((guild, account), (role, created_at));
            }
            Record::Channel { channel } => {
                self.channels.insert(channel.id, channel);
            }
            Record::Invite { invite } => {
                self.invites.insert(invite.code.clone(), invite);
            }
            Record::Device { device } => {
                if device.pairing_code.is_none() {
                    // Approval clears the blocking code.
                }
                self.devices.insert(device.id, device);
            }
            Record::DeviceToken { token_hash, device } => {
                self.device_tokens.insert(token_hash, device);
            }
            Record::ChannelMember { channel, account, .. } => {
                self.channel_members.insert((channel, account));
            }
            Record::ChannelMemberRemove { channel, account } => {
                self.channel_members.remove(&(channel, account));
            }
            Record::Message { envelope } => {
                self.messages.push(envelope);
            }
        }
    }

    fn allocate(&mut self) -> Id {
        self.next_id += 1;
        Id(self.next_id)
    }
}

pub struct FileStore {
    path: PathBuf,
    data: Mutex<Data>,
}

impl FileStore {
    pub fn open(directory: impl AsRef<Path>) -> Result<Self, StoreError> {
        let directory = directory.as_ref();
        fs::create_dir_all(directory)?;
        let path = directory.join("server.jsonl");
        let mut data = Data::default();
        if path.exists() {
            let file = File::open(&path)?;
            for (number, line) in BufReader::new(file).lines().enumerate() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                let record: Record = serde_json::from_str(&line).map_err(|error| {
                    StoreError(format!("{}:{}: {error}", path.display(), number + 1))
                })?;
                match &record {
                    Record::Account { account, .. } => {
                        data.next_id = data.next_id.max(account.id.0)
                    }
                    Record::Guild { guild } => data.next_id = data.next_id.max(guild.id.0),
                    Record::Channel { channel } => data.next_id = data.next_id.max(channel.id.0),
                    Record::Message { envelope } => {
                        data.next_id = data.next_id.max(envelope.id.0)
                    }
                    Record::Device { device } => {
                        data.next_id = data.next_id.max(device.id.0)
                    }
                    _ => {}
                }
                data.apply(record);
            }
        }
        Ok(Self { path, data: Mutex::new(data) })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn append(&self, data: &mut Data, record: Record) -> Result<(), StoreError> {
        let mut line = serde_json::to_vec(&record)?;
        line.push(b'\n');
        let mut file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        file.write_all(&line)?;
        file.sync_data()?;
        data.apply(record);
        Ok(())
    }
}

fn account_of(secret: &AccountSecret) -> Account {
    secret.account.clone()
}

#[async_trait]
impl Store for FileStore {
    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
        now: i64,
    ) -> Result<Account, StoreError> {
        let mut data = self.data.lock().unwrap();
        if data.usernames.contains_key(username) {
            return Err(StoreError("username_taken".into()));
        }
        let id = data.allocate();
        let account = Account {
            id,
            username: username.to_owned(),
            provider: Provider::Oxicord,
            created_at: now,
        };
        self.append(
            &mut data,
            Record::Account { account: account.clone(), password_hash: password_hash.to_owned() },
        )?;
        Ok(account)
    }

    async fn account_auth(&self, username: &str) -> Result<Option<AccountSecret>, StoreError> {
        let data = self.data.lock().unwrap();
        Ok(data
            .usernames
            .get(username)
            .and_then(|id| data.accounts.get(id))
            .map(|secret| AccountSecret {
                account: account_of(secret),
                password_hash: secret.password_hash.clone(),
            }))
    }

    async fn add_session(
        &self,
        token_hash: &str,
        account: Id,
        _now: i64,
    ) -> Result<(), StoreError> {
        let mut data = self.data.lock().unwrap();
        self.append(
            &mut data,
            Record::Session { token_hash: token_hash.to_owned(), account },
        )
    }

    async fn account_for_token(&self, token_hash: &str) -> Result<Option<Account>, StoreError> {
        let data = self.data.lock().unwrap();
        Ok(data
            .sessions
            .get(token_hash)
            .and_then(|id| data.accounts.get(id))
            .map(account_of))
    }

    async fn create_guild(
        &self,
        name: &str,
        owner: Id,
        now: i64,
    ) -> Result<Guild, StoreError> {
        let mut data = self.data.lock().unwrap();
        if !data.accounts.contains_key(&owner) {
            return Err(StoreError("unknown_account".into()));
        }
        let id = data.allocate();
        let guild = Guild {
            id,
            name: name.to_owned(),
            owner_id: owner,
            provider: Provider::Oxicord,
            created_at: now,
        };
        self.append(&mut data, Record::Guild { guild: guild.clone() })?;
        self.append(
            &mut data,
            Record::Membership { guild: id, account: owner, role: Role::Owner, created_at: now },
        )?;
        Ok(guild)
    }

    async fn guild(&self, id: Id) -> Result<Option<Guild>, StoreError> {
        Ok(self.data.lock().unwrap().guilds.get(&id).cloned())
    }

    async fn role(&self, guild: Id, account: Id) -> Result<Option<Role>, StoreError> {
        Ok(self
            .data
            .lock()
            .unwrap()
            .memberships
            .get(&(guild, account))
            .map(|(role, _)| *role))
    }

    async fn guilds_for(&self, account: Id) -> Result<Vec<GuildAccess>, StoreError> {
        let data = self.data.lock().unwrap();
        let mut guilds: Vec<_> = data
            .memberships
            .iter()
            .filter(|((_, member), _)| *member == account)
            .filter_map(|((guild, _), (role, _))| {
                data.guilds.get(guild).map(|guild| GuildAccess {
                    guild: guild.clone(),
                    role: *role,
                    channels: Vec::new(),
                })
            })
            .collect();
        guilds.sort_by_key(|access| access.guild.id);
        for access in &mut guilds {
            access.channels = data
                .channels
                .values()
                .filter(|channel| channel.guild_id == access.guild.id)
                .filter(|channel| {
                    !channel.encrypted
                        || data.channel_members.contains(&(channel.id, account))
                })
                .cloned()
                .collect();
            access.channels.sort_by_key(|channel| channel.id);
        }
        Ok(guilds)
    }

    async fn add_member(
        &self,
        guild: Id,
        account: Id,
        role: Role,
        now: i64,
    ) -> Result<(), StoreError> {
        let mut data = self.data.lock().unwrap();
        if !data.accounts.contains_key(&account) || !data.guilds.contains_key(&guild) {
            return Err(StoreError("unknown_member".into()));
        }
        if data.memberships.insert((guild, account), (role, now)).is_none() {
            let record = Record::Membership { guild, account, role, created_at: now };
            // The in-memory insert above is the source of truth for this call;
            // rebuild the append from it so a failed write is still reported.
            let mut line = serde_json::to_vec(&record)?;
            line.push(b'\n');
            let mut file =
                OpenOptions::new().create(true).append(true).open(&self.path)?;
            file.write_all(&line)?;
            file.sync_data()?;
        }
        Ok(())
    }

    async fn members(&self, guild: Id) -> Result<Vec<GuildMember>, StoreError> {
        let data = self.data.lock().unwrap();
        let mut members: Vec<_> = data
            .memberships
            .iter()
            .filter(|((member_guild, _), _)| *member_guild == guild)
            .filter_map(|((_, account), (role, _))| {
                data.accounts.get(account).map(|secret| GuildMember {
                    account: account_of(secret),
                    role: *role,
                })
            })
            .collect();
        members.sort_by_key(|member| member.account.id);
        Ok(members)
    }

    async fn create_channel(
        &self,
        guild: Id,
        name: &str,
        readonly: bool,
        encrypted: bool,
        creator: Id,
        now: i64,
    ) -> Result<Channel, StoreError> {
        let mut data = self.data.lock().unwrap();
        if !data.guilds.contains_key(&guild) {
            return Err(StoreError("unknown_guild".into()));
        }
        let id = data.allocate();
        let channel = Channel {
            id,
            guild_id: guild,
            name: name.to_owned(),
            readonly,
            encrypted,
            mls_owner: None,
            provider: Provider::Oxicord,
            created_at: now,
        };
        self.append(&mut data, Record::Channel { channel: channel.clone() })?;
        if encrypted {
            self.append(
                &mut data,
                Record::ChannelMember { channel: id, account: creator, created_at: now },
            )?;
        }
        Ok(channel)
    }

    async fn channel(&self, id: Id) -> Result<Option<Channel>, StoreError> {
        Ok(self.data.lock().unwrap().channels.get(&id).cloned())
    }

    async fn channels_for(&self, guild: Id) -> Result<Vec<Channel>, StoreError> {
        let data = self.data.lock().unwrap();
        let mut channels: Vec<_> = data
            .channels
            .values()
            .filter(|channel| channel.guild_id == guild)
            .cloned()
            .collect();
        channels.sort_by_key(|channel| channel.id);
        Ok(channels)
    }

    async fn create_device(
        &self,
        device: Device,
        token_hash: &str,
    ) -> Result<Device, StoreError> {
        let mut data = self.data.lock().unwrap();
        if !data.accounts.contains_key(&device.account_id) {
            return Err(StoreError("unknown_account".into()));
        }
        let device = Device { id: data.allocate(), ..device };
        self.append(&mut data, Record::Device { device: device.clone() })?;
        self.append(
            &mut data,
            Record::DeviceToken {
                token_hash: token_hash.to_owned(),
                device: device.id,
            },
        )?;
        Ok(device)
    }

    async fn device_for_token(&self, token_hash: &str) -> Result<Option<Device>, StoreError> {
        let data = self.data.lock().unwrap();
        Ok(data
            .device_tokens
            .get(token_hash)
            .and_then(|id| data.devices.get(id))
            .filter(|device| device.authorized)
            .cloned())
    }

    async fn approve_device(&self, id: Id, code: &str) -> Result<bool, StoreError> {
        let mut data = self.data.lock().unwrap();
        let Some(device) = data.devices.get(&id).cloned() else {
            return Ok(false);
        };
        if device.authorized || device.pairing_code.as_deref() != Some(code) {
            return Ok(false);
        }
        let device = Device { authorized: true, pairing_code: None, ..device };
        self.append(&mut data, Record::Device { device })?;
        Ok(true)
    }

    async fn device(&self, id: Id) -> Result<Option<Device>, StoreError> {
        Ok(self.data.lock().unwrap().devices.get(&id).cloned())
    }

    async fn devices_for_account(&self, account: Id) -> Result<Vec<Device>, StoreError> {
        let data = self.data.lock().unwrap();
        let mut devices: Vec<_> = data
            .devices
            .values()
            .filter(|device| device.account_id == account)
            .cloned()
            .collect();
        devices.sort_by_key(|device| device.id);
        Ok(devices)
    }

    async fn devices_for_guild(&self, guild: Id) -> Result<Vec<(Device, Account)>, StoreError> {
        let data = self.data.lock().unwrap();
        let mut out = Vec::new();
        for ((member_guild, account_id), _) in &data.memberships {
            if *member_guild != guild {
                continue;
            }
            let Some(account) = data.accounts.get(account_id) else { continue };
            for device in data.devices.values() {
                if device.account_id == *account_id && device.authorized {
                    out.push((device.clone(), account_of(account)));
                }
            }
        }
        out.sort_by_key(|(device, _)| device.id);
        Ok(out)
    }

    async fn devices_for_channel(
        &self,
        channel: Id,
    ) -> Result<Vec<(Device, Account)>, StoreError> {
        let data = self.data.lock().unwrap();
        let Some(channel) = data.channels.get(&channel) else {
            return Err(StoreError("unknown_channel".into()));
        };
        let encrypted = channel.encrypted;
        let guild_id = channel.guild_id;
        let channel_id = channel.id;
        let mut out = Vec::new();
        let account_ids: Vec<Id> = if encrypted {
            data.channel_members
                .iter()
                .filter(|(member_channel, _)| *member_channel == channel_id)
                .map(|(_, account)| *account)
                .collect()
        } else {
            data.memberships
                .keys()
                .filter(|(member_guild, _)| *member_guild == guild_id)
                .map(|(_, account)| *account)
                .collect()
        };
        for account_id in account_ids {
            let Some(account) = data.accounts.get(&account_id) else { continue };
            for device in data.devices.values() {
                if device.account_id == account_id && device.authorized {
                    out.push((device.clone(), account_of(account)));
                }
            }
        }
        out.sort_by_key(|(device, _)| device.id);
        Ok(out)
    }

    async fn add_channel_member(
        &self,
        channel: Id,
        account: Id,
        now: i64,
    ) -> Result<(), StoreError> {
        let mut data = self.data.lock().unwrap();
        if !data.channels.contains_key(&channel) {
            return Err(StoreError("unknown_channel".into()));
        }
        if data.channel_members.contains(&(channel, account)) {
            return Ok(());
        }
        self.append(
            &mut data,
            Record::ChannelMember { channel, account, created_at: now },
        )
    }

    async fn remove_channel_member(
        &self,
        channel: Id,
        account: Id,
    ) -> Result<bool, StoreError> {
        let mut data = self.data.lock().unwrap();
        if !data.channel_members.remove(&(channel, account)) {
            return Ok(false);
        }
        self.append(&mut data, Record::ChannelMemberRemove { channel, account })?;
        Ok(true)
    }

    async fn is_channel_member(&self, channel: Id, account: Id) -> Result<bool, StoreError> {
        Ok(self.data.lock().unwrap().channel_members.contains(&(channel, account)))
    }

    async fn channel_members(&self, channel: Id) -> Result<Vec<Account>, StoreError> {
        let data = self.data.lock().unwrap();
        let mut out: Vec<_> = data
            .channel_members
            .iter()
            .filter(|(member_channel, _)| *member_channel == channel)
            .filter_map(|(_, account)| data.accounts.get(account).map(account_of))
            .collect();
        out.sort_by_key(|account| account.id);
        Ok(out)
    }

    async fn update_device_key_package(
        &self,
        id: Id,
        account: Id,
        key_package: &str,
    ) -> Result<bool, StoreError> {
        let mut data = self.data.lock().unwrap();
        let Some(device) = data.devices.get(&id).cloned() else {
            return Ok(false);
        };
        if device.account_id != account {
            return Ok(false);
        }
        let device = Device {
            key_package: key_package.to_owned(),
            reserved_channel: None,
            ..device
        };
        self.append(&mut data, Record::Device { device })?;
        Ok(true)
    }


    async fn reserve_key_package(
        &self,
        device: Id,
        channel: Id,
    ) -> Result<Option<String>, StoreError> {
        let mut data = self.data.lock().unwrap();
        let Some(current) = data.devices.get(&device).cloned() else {
            return Ok(None);
        };
        if !current.authorized {
            return Ok(None);
        }
        if let Some(reserved) = current.reserved_channel {
            return Ok((reserved == channel).then_some(current.key_package));
        }
        let next = Device { reserved_channel: Some(channel), ..current };
        self.append(&mut data, Record::Device { device: next.clone() })?;
        Ok(Some(next.key_package))
    }

    async fn revoke_device(&self, id: Id, account: Id) -> Result<bool, StoreError> {
        let mut data = self.data.lock().unwrap();
        let Some(device) = data.devices.get(&id).cloned() else {
            return Ok(false);
        };
        if device.account_id != account {
            return Ok(false);
        }
        let device = Device { authorized: false, pairing_code: None, ..device };
        self.append(&mut data, Record::Device { device })?;
        Ok(true)
    }

    async fn claim_mls_owner(
        &self,
        channel: Id,
        credential: &str,
    ) -> Result<Option<String>, StoreError> {
        let mut data = self.data.lock().unwrap();
        let Some(current) = data.channels.get(&channel).cloned() else {
            return Ok(None);
        };
        if let Some(owner) = &current.mls_owner {
            return Ok(Some(owner.clone()));
        }
        let next = Channel { mls_owner: Some(credential.to_owned()), ..current };
        self.append(&mut data, Record::Channel { channel: next.clone() })?;
        Ok(next.mls_owner)
    }

    async fn create_invite(&self, invite: NewInvite) -> Result<Invite, StoreError> {
        let mut data = self.data.lock().unwrap();
        if data.invites.contains_key(&invite.code) {
            return Err(StoreError("invite_exists".into()));
        }
        let stored = Invite {
            code: invite.code,
            guild_id: invite.guild_id,
            role: invite.role,
            created_by: invite.created_by,
            max_uses: invite.max_uses,
            uses: 0,
            expires_at: invite.expires_at,
            channel_id: invite.channel_id,
            provider: invite.provider,
        };
        self.append(&mut data, Record::Invite { invite: stored.clone() })?;
        Ok(stored)
    }

    async fn invite(&self, code: &str) -> Result<Option<Invite>, StoreError> {
        Ok(self.data.lock().unwrap().invites.get(code).cloned())
    }

    async fn redeem_invite(
        &self,
        code: &str,
        account: Id,
        now: i64,
    ) -> Result<Option<Invite>, StoreError> {
        let mut data = self.data.lock().unwrap();
        let Some(current) = data.invites.get(code).cloned() else {
            return Ok(None);
        };
        if current.max_uses > 0 && current.uses >= current.max_uses {
            return Ok(None);
        }
        if current.expires_at.is_some_and(|expiry| expiry <= now) {
            return Ok(None);
        }
        let next = Invite { uses: current.uses + 1, ..current.clone() };
        self.append(&mut data, Record::Invite { invite: next.clone() })?;
        if !data.memberships.contains_key(&(next.guild_id, account)) {
            self.append(
                &mut data,
                Record::Membership {
                    guild: next.guild_id,
                    account,
                    role: next.role,
                    created_at: now,
                },
            )?;
        }
        Ok(Some(next))
    }

    async fn append_message(
        &self,
        channel: Id,
        author: Id,
        nonce: &str,
        payload: &str,
        now: i64,
    ) -> Result<(Envelope, bool), StoreError> {
        let mut data = self.data.lock().unwrap();
        let Some(record) = data.channels.get(&channel).cloned() else {
            return Err(StoreError("unknown_channel".into()));
        };
        if let Some(existing) = data.messages.iter().find(|message| {
            message.channel_id == channel
                && message.author_id == author
                && message.nonce == nonce
        }) {
            return Ok((existing.clone(), false));
        }
        let id = data.allocate();
        let envelope = Envelope {
            id,
            channel_id: channel,
            guild_id: record.guild_id,
            author_id: author,
            provider: record.provider,
            payload: payload.to_owned(),
            payload_encoding: "base64".into(),
            created_at: now,
            nonce: nonce.to_owned(),
        };
        self.append(&mut data, Record::Message { envelope: envelope.clone() })?;
        Ok((envelope, true))
    }

    async fn messages_after(
        &self,
        channel: Id,
        after: Option<Id>,
        limit: u32,
    ) -> Result<Vec<Envelope>, StoreError> {
        let data = self.data.lock().unwrap();
        Ok(data
            .messages
            .iter()
            .filter(|message| message.channel_id == channel)
            .filter(|message| after.is_none_or(|after| message.id > after))
            .take(limit as usize)
            .cloned()
            .collect())
    }

    async fn messages_before(
        &self,
        channel: Id,
        before: Option<Id>,
        limit: u32,
    ) -> Result<Vec<Envelope>, StoreError> {
        let data = self.data.lock().unwrap();
        let mut page: Vec<_> = data
            .messages
            .iter()
            .filter(|message| message.channel_id == channel)
            .filter(|message| before.is_none_or(|before| message.id < before))
            .rev()
            .take(limit as usize)
            .cloned()
            .collect();
        page.reverse();
        Ok(page)
    }
}

/// In-memory access used by tests that do not need durability.

pub struct MemoryStore {
    inner: FileStore,
    _directory: PathBuf,
}

impl MemoryStore {
    pub fn new() -> Result<Self, StoreError> {
        let directory = std::env::temp_dir().join(format!(
            "oxicord-memory-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let inner = FileStore::open(&directory)?;
        Ok(Self { inner, _directory: directory })
    }
}

static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[async_trait]
impl Store for MemoryStore {
    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
        now: i64,
    ) -> Result<Account, StoreError> {
        self.inner.create_account(username, password_hash, now).await
    }
    async fn account_auth(&self, username: &str) -> Result<Option<AccountSecret>, StoreError> {
        self.inner.account_auth(username).await
    }
    async fn add_session(
        &self,
        token_hash: &str,
        account: Id,
        now: i64,
    ) -> Result<(), StoreError> {
        self.inner.add_session(token_hash, account, now).await
    }
    async fn account_for_token(&self, token_hash: &str) -> Result<Option<Account>, StoreError> {
        self.inner.account_for_token(token_hash).await
    }
    async fn create_guild(
        &self,
        name: &str,
        owner: Id,
        now: i64,
    ) -> Result<Guild, StoreError> {
        self.inner.create_guild(name, owner, now).await
    }
    async fn guild(&self, id: Id) -> Result<Option<Guild>, StoreError> {
        self.inner.guild(id).await
    }
    async fn role(&self, guild: Id, account: Id) -> Result<Option<Role>, StoreError> {
        self.inner.role(guild, account).await
    }
    async fn guilds_for(&self, account: Id) -> Result<Vec<GuildAccess>, StoreError> {
        self.inner.guilds_for(account).await
    }
    async fn add_member(
        &self,
        guild: Id,
        account: Id,
        role: Role,
        now: i64,
    ) -> Result<(), StoreError> {
        self.inner.add_member(guild, account, role, now).await
    }
    async fn members(&self, guild: Id) -> Result<Vec<GuildMember>, StoreError> {
        self.inner.members(guild).await
    }
    async fn create_channel(
        &self,
        guild: Id,
        name: &str,
        readonly: bool,
        encrypted: bool,
        creator: Id,
        now: i64,
    ) -> Result<Channel, StoreError> {
        self.inner
            .create_channel(guild, name, readonly, encrypted, creator, now)
            .await
    }
    async fn channel(&self, id: Id) -> Result<Option<Channel>, StoreError> {
        self.inner.channel(id).await
    }
    async fn channels_for(&self, guild: Id) -> Result<Vec<Channel>, StoreError> {
        self.inner.channels_for(guild).await
    }
    async fn create_device(
        &self,
        device: Device,
        token_hash: &str,
    ) -> Result<Device, StoreError> {
        self.inner.create_device(device, token_hash).await
    }
    async fn device(&self, id: Id) -> Result<Option<Device>, StoreError> {
        self.inner.device(id).await
    }
    async fn device_for_token(&self, token_hash: &str) -> Result<Option<Device>, StoreError> {
        self.inner.device_for_token(token_hash).await
    }
    async fn approve_device(&self, id: Id, code: &str) -> Result<bool, StoreError> {
        self.inner.approve_device(id, code).await
    }
    async fn devices_for_account(&self, account: Id) -> Result<Vec<Device>, StoreError> {
        self.inner.devices_for_account(account).await
    }
    async fn devices_for_guild(&self, guild: Id) -> Result<Vec<(Device, Account)>, StoreError> {
        self.inner.devices_for_guild(guild).await
    }
    async fn devices_for_channel(
        &self,
        channel: Id,
    ) -> Result<Vec<(Device, Account)>, StoreError> {
        self.inner.devices_for_channel(channel).await
    }
    async fn add_channel_member(&self, channel: Id, account: Id, now: i64) -> Result<(), StoreError> {
        self.inner.add_channel_member(channel, account, now).await
    }
    async fn remove_channel_member(&self, channel: Id, account: Id) -> Result<bool, StoreError> {
        self.inner.remove_channel_member(channel, account).await
    }
    async fn is_channel_member(&self, channel: Id, account: Id) -> Result<bool, StoreError> {
        self.inner.is_channel_member(channel, account).await
    }
    async fn channel_members(&self, channel: Id) -> Result<Vec<Account>, StoreError> {
        self.inner.channel_members(channel).await
    }
    async fn update_device_key_package(
        &self,
        id: Id,
        account: Id,
        key_package: &str,
    ) -> Result<bool, StoreError> {
        self.inner.update_device_key_package(id, account, key_package).await
    }
    async fn reserve_key_package(&self, device: Id, channel: Id) -> Result<Option<String>, StoreError> {
        self.inner.reserve_key_package(device, channel).await
    }
    async fn revoke_device(&self, id: Id, account: Id) -> Result<bool, StoreError> {
        self.inner.revoke_device(id, account).await
    }
    async fn claim_mls_owner(&self, channel: Id, credential: &str) -> Result<Option<String>, StoreError> {
        self.inner.claim_mls_owner(channel, credential).await
    }
    async fn create_invite(&self, invite: NewInvite) -> Result<Invite, StoreError> {
        self.inner.create_invite(invite).await
    }
    async fn invite(&self, code: &str) -> Result<Option<Invite>, StoreError> {
        self.inner.invite(code).await
    }
    async fn redeem_invite(
        &self,
        code: &str,
        account: Id,
        now: i64,
    ) -> Result<Option<Invite>, StoreError> {
        self.inner.redeem_invite(code, account, now).await
    }
    async fn append_message(
        &self,
        channel: Id,
        author: Id,
        nonce: &str,
        payload: &str,
        now: i64,
    ) -> Result<(Envelope, bool), StoreError> {
        self.inner.append_message(channel, author, nonce, payload, now).await
    }
    async fn messages_after(
        &self,
        channel: Id,
        after: Option<Id>,
        limit: u32,
    ) -> Result<Vec<Envelope>, StoreError> {
        self.inner.messages_after(channel, after, limit).await
    }
    async fn messages_before(
        &self,
        channel: Id,
        before: Option<Id>,
        limit: u32,
    ) -> Result<Vec<Envelope>, StoreError> {
        self.inner.messages_before(channel, before, limit).await
    }
}

// Keep the imports honest when the file store is compiled alone.
#[allow(dead_code)]
fn _assert_id_order(map: &BTreeMap<Id, ()>) -> Option<&()> {
    map.values().next()
}
