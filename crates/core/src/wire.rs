//! Everything that crosses the network or is signed. CBOR, so fields can be added later.
use crate::crypto::{self, Key};
use anyhow::{bail, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub const PROTO: u32 = 1;
/// device id -> highest sequence number held, with no gaps below it
pub type VV = BTreeMap<String, u64>;

pub fn to_cbor<T: Serialize>(v: &T) -> Vec<u8> {
    let mut b = Vec::new();
    ciborium::into_writer(v, &mut b).expect("serializing to memory cannot fail");
    b
}
pub fn from_cbor<T: DeserializeOwned>(b: &[u8]) -> Result<T> {
    Ok(ciborium::from_reader(b)?)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DeviceCert {
    pub id: String,
    pub noise: String,
    pub name: String,
    pub platform: String,
    pub added: i64,
}

/// A person: which devices are theirs. Signed with the person's root key.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UserBody {
    pub user: String,
    pub ver: i64,
    pub devices: Vec<DeviceCert>,
    pub revoked: BTreeMap<String, i64>,
    pub gen: u32,
    pub enc_pub: String,
    /// current encryption secret, sealed to each active device
    pub enc_for: BTreeMap<String, serde_bytes::ByteBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Signed {
    #[serde(with = "serde_bytes")]
    pub body: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub sig: Vec<u8>,
}

impl Signed {
    pub fn new<T: Serialize>(seed: &Key, ctx: &str, v: &T) -> Self {
        let body = to_cbor(v);
        let sig = crypto::sign(seed, ctx, &body);
        Signed { body, sig }
    }
    pub fn open_user(&self) -> Result<UserBody> {
        let b: UserBody = from_cbor(&self.body)?;
        crypto::verify(&b.user, "user", &self.body, &self.sig)?;
        if b.devices.len() > 64 {
            bail!("too many devices");
        }
        Ok(b)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub user: String,
    pub dev: String,
    pub ts: i64,
    pub name: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub avatar: String,
    #[serde(default)]
    pub status: String,
}

/// How far one device has received (`vv`) and read (`rv`) a chat.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Mark {
    pub chat: String,
    pub user: String,
    pub dev: String,
    pub ts: i64,
    pub vv: VV,
    pub rv: VV,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RoomAd {
    pub chat: String,
    pub user: String,
    pub dev: String,
    pub ts: i64,
    pub name: String,
    pub about: String,
    pub avatar: String,
    pub kid: String,
    pub key: String,
    pub closed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Head {
    pub chat: String,
    pub user: String,
    pub dev: String,
    pub seq: u64,
    pub prev: String,
    pub ts: i64,
    pub kid: String,
    /// hash of the ciphertext, so the content can be dropped later without breaking the chain
    pub cth: String,
    pub exp: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Env {
    pub h: Head,
    #[serde(with = "serde_bytes")]
    pub sig: Vec<u8>,
    pub ct: Option<serde_bytes::ByteBuf>,
}

impl Env {
    pub fn id(&self) -> String {
        crypto::hash_hex(&[b"env", &to_cbor(&self.h)])
    }
    pub fn aad(chat: &str, dev: &str, seq: u64) -> Vec<u8> {
        format!("{chat}|{dev}|{seq}").into_bytes()
    }
    pub fn check(&self) -> Result<String> {
        let id = self.id();
        crypto::verify(&self.h.dev, "env", id.as_bytes(), &self.sig)?;
        if let Some(ct) = &self.ct {
            if crypto::hash_hex(&[ct]) != self.h.cth {
                bail!("content does not match its hash");
            }
        }
        Ok(id)
    }
    pub fn size(&self) -> usize {
        400 + self.ct.as_ref().map_or(0, |c| c.len())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Frame {
    Hello {
        proto: u32,
        dev: String,
        rec: Signed,
        profile: Option<Signed>,
        port: u16,
        addrs: Vec<String>,
        courier: bool,
        users: HashMap<String, i64>,
        profiles: HashMap<String, i64>,
        presence: String,
    },
    Users(Vec<Signed>),
    Profiles(Vec<Signed>),
    Rooms(Vec<Signed>),
    Peers(Vec<(String, Vec<String>)>),
    /// "this is what I hold for this chat"; the other side answers with what is missing
    Have { chat: String, vv: VV, marks: String, now: bool },
    Envs { chat: String, items: Vec<Env>, more: bool },
    Marks { items: Vec<Signed> },
    Want { chat: String, ids: Vec<String> },
    Carry { chat: String, to: Vec<String>, items: Vec<Env> },
    Carried { chat: String, vv: VV },
    /// from a device restored by phrase: please invite me again to the chats we share
    Rejoin { known: Vec<String> },
    Typing { chat: String, on: bool },
    Presence(String),
    Signal { data: String },
    FileWho { root: String },
    FileHas { root: String, #[serde(with = "serde_bytes")] bits: Vec<u8> },
    Ping,
    Pong,
    // file connections
    FileOpen { root: String, dev: String },
    FileManifest { size: u64, #[serde(with = "serde_bytes")] hashes: Vec<u8> },
    FileGet { idx: u32 },
    FileChunk { idx: u32, #[serde(with = "serde_bytes")] data: Vec<u8> },
    FileNo { why: String },
    // linking
    LinkPake(#[serde(with = "serde_bytes")] Vec<u8>),
    LinkConfirm(#[serde(with = "serde_bytes")] Vec<u8>),
    LinkRequest { cert: DeviceCert, #[serde(with = "serde_bytes")] sig: Vec<u8> },
    LinkGrant { rec: Signed, profile: Option<Signed>, secrets: Vec<(u32, String)>, team: String },
    LinkRefused(String),
}
