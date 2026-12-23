//! Small wrappers around the primitives, so the rest of the code never touches a nonce.
use anyhow::{anyhow, bail, Result};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::{rngs::OsRng, RngCore};
use x25519_dalek::{PublicKey, StaticSecret};

pub type Key = [u8; 32];

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    OsRng.fill_bytes(&mut b);
    b
}

pub fn hash_hex(parts: &[&[u8]]) -> String {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().to_hex().to_string()
}

pub fn derive(context: &str, material: &[u8]) -> Key {
    blake3::derive_key(context, material)
}

pub fn key_from_hex(s: &str) -> Result<Key> {
    hex::decode(s)?.try_into().map_err(|_| anyhow!("expected 32 bytes"))
}

pub fn sign(seed: &Key, ctx: &str, msg: &[u8]) -> Vec<u8> {
    let mut m = ctx.as_bytes().to_vec();
    m.push(0);
    m.extend_from_slice(msg);
    SigningKey::from_bytes(seed).sign(&m).to_bytes().to_vec()
}

pub fn verify(pub_hex: &str, ctx: &str, msg: &[u8], sig: &[u8]) -> Result<()> {
    let vk = VerifyingKey::from_bytes(&key_from_hex(pub_hex)?)?;
    let mut m = ctx.as_bytes().to_vec();
    m.push(0);
    m.extend_from_slice(msg);
    vk.verify(&m, &Signature::from_slice(sig)?).map_err(|_| anyhow!("bad signature"))
}

pub fn sign_public(seed: &Key) -> String {
    hex::encode(SigningKey::from_bytes(seed).verifying_key().to_bytes())
}

pub fn dh_public(secret: &Key) -> Key {
    PublicKey::from(&StaticSecret::from(*secret)).to_bytes()
}

pub fn encrypt(key: &Key, aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let nonce: [u8; 24] = random();
    let ct = XChaCha20Poly1305::new(key.into())
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: pt, aad })
        .expect("encryption of an in-memory buffer cannot fail");
    [nonce.as_slice(), &ct].concat()
}

pub fn decrypt(key: &Key, aad: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 40 {
        bail!("ciphertext too short");
    }
    XChaCha20Poly1305::new(key.into())
        .decrypt(XNonce::from_slice(&data[..24]), Payload { msg: &data[24..], aad })
        .map_err(|_| anyhow!("cannot decrypt"))
}

/// Encrypts to a public key without authenticating the sender (the envelope signature does that).
pub fn seal(to: &Key, aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let eph = StaticSecret::from(random::<32>());
    let epk = PublicKey::from(&eph).to_bytes();
    let shared = eph.diffie_hellman(&PublicKey::from(*to)).to_bytes();
    let key = derive("hamsaye 2026 sealed box v1", &[&shared[..], &epk, to].concat());
    [epk.as_slice(), &encrypt(&key, aad, pt)].concat()
}

pub fn unseal(secret: &Key, aad: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 72 {
        bail!("sealed box too short");
    }
    let epk: Key = data[..32].try_into()?;
    let shared = StaticSecret::from(*secret).diffie_hellman(&PublicKey::from(epk));
    if !shared.was_contributory() {
        bail!("weak public key");
    }
    let me = dh_public(secret);
    let key = derive("hamsaye 2026 sealed box v1", &[&shared.to_bytes()[..], &epk, &me].concat());
    decrypt(&key, aad, &data[32..])
}

/// Human-comparable digits for two people, identical on both sides.
pub fn safety_number(a: &str, b: &str) -> String {
    let (x, y) = if a < b { (a, b) } else { (b, a) };
    let mut out = [0u8; 48];
    blake3::Hasher::new_derive_key("hamsaye 2026 safety number v1")
        .update(x.as_bytes())
        .update(y.as_bytes())
        .finalize_xof()
        .fill(&mut out);
    out.chunks(4)
        .map(|c| format!("{:05}", u32::from_le_bytes(c.try_into().unwrap()) % 100_000))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sealed_roundtrip_and_tamper() {
        let sk = random::<32>();
        let mut c = seal(&dh_public(&sk), b"x", b"hello");
        assert_eq!(unseal(&sk, b"x", &c).unwrap(), b"hello");
        assert!(unseal(&sk, b"y", &c).is_err());
        *c.last_mut().unwrap() ^= 1;
        assert!(unseal(&sk, b"x", &c).is_err());
    }
    #[test]
    fn safety_number_is_symmetric() {
        assert_eq!(safety_number("aa", "bb"), safety_number("bb", "aa"));
        assert_ne!(safety_number("aa", "bb"), safety_number("aa", "bc"));
    }
}
