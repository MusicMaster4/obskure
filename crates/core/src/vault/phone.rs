//! A one-way copy of current passwords. No vault key, authenticator, notes or history.
use super::Vault;
use crate::{crypto, sealed::Field, store, DeviceSecret, Env, Error, RecoveryKey, Result};
use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::path::Path;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const LIMIT: usize = 16 * 1024 * 1024;
const INFO: &[u8] = b"obskure/phone/v1";

/// One temporary credential, never persisted. The phone receives its long-term
/// credential only after authenticating the pairing request.
pub struct PhoneInvite {
    auth: Zeroizing<[u8; 32]>,
    wrap: Zeroizing<[u8; 32]>,
    vault: [u8; 16],
    issued: u64,
}

impl PhoneInvite {
    pub fn key(&self) -> &[u8; 32] {
        &self.auth
    }

    pub fn valid_at(&self, now: u64) -> bool {
        (self.issued..self.issued.saturating_add(2 * crate::clock::MINUTE)).contains(&now)
    }
}

fn encrypt(key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>> {
    let nonce = crypto::random_array::<12>()?;
    let cipher = Aes256Gcm::new(key.into());
    let mut out = nonce.to_vec();
    out.extend(
        cipher
            .encrypt((&nonce).into(), data)
            .map_err(|_| Error::Corrupt)?,
    );
    Ok(out)
}

/// This key can request a lock or an encrypted copy. It cannot read that copy.
pub struct PhoneLink {
    pub id: [u8; 16],
    auth: DeviceSecret,
}

fn derive(secret: &[u8], label: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret).expect("HMAC accepts any key");
    mac.update(label);
    Zeroizing::new(mac.finalize().into_bytes().into())
}

impl PhoneLink {
    pub fn load(env: &Env, path: &Path) -> Result<Self> {
        let data = store::read(path)?;
        if !(17..=16 + crate::device::MAX_SEALED_LEN).contains(&data.len()) {
            return Err(Error::Corrupt);
        }
        let id = data[..16].try_into().map_err(|_| Error::Corrupt)?;
        let auth = env
            .device()
            .unseal(&data[16..])
            .map_err(|_| Error::Device)?;
        Ok(Self { id, auth })
    }

    pub fn key(&self) -> &[u8; 32] {
        self.auth.expose()
    }
}

fn field(data: &mut Vec<u8>, text: &str) -> Result<()> {
    if data.len() + 4 + text.len() > LIMIT {
        return Err(Error::Invalid("phone copy size"));
    }
    data.extend((text.len() as u32).to_be_bytes());
    data.extend(text.as_bytes());
    Ok(())
}

impl Vault {
    fn phone_secret(&self, id: &[u8; 16]) -> Result<Zeroizing<[u8; 20]>> {
        let mut secret = Zeroizing::new([0; 20]);
        crypto::hkdf_sha256(self.core.vk.expose(), id, INFO, secret.as_mut())?;
        Ok(secret)
    }

    /// A QR code contains a fresh invitation, never the persistent link credential.
    pub fn invite_phone(
        &mut self,
        password: &str,
        code: &str,
    ) -> Result<(PhoneInvite, Zeroizing<String>)> {
        self.usable()?;
        self.check_password(password)?;
        self.check_code(code)?;
        let token = RecoveryKey::generate()?;
        let invite = PhoneInvite {
            auth: derive(token.bytes(), b"invite-auth"),
            wrap: derive(token.bytes(), b"invite-wrap"),
            vault: self.core.header.vault_id.0,
            issued: self.core.env.now(),
        };
        Ok((invite, token.text()))
    }

    /// Called only for an authenticated claim. Build the copy before changing the link.
    pub fn accept_phone(&self, path: &Path, invite: &PhoneInvite) -> Result<(PhoneLink, Vec<u8>)> {
        self.usable()?;
        if !invite.valid_at(self.core.env.now()) || invite.vault != self.core.header.vault_id.0 {
            return Err(Error::Expired);
        }
        let id = crypto::random_array()?;
        let secret = self.phone_secret(&id)?;
        let key = derive(secret.as_ref(), b"auth");
        let auth = DeviceSecret::from_slice(key.as_ref()).map_err(|_| Error::Device)?;
        let link = PhoneLink { id, auth };
        let mut response = encrypt(&invite.wrap, secret.as_ref())?;
        response.extend(self.phone_copy(&link)?);
        let mut file = id.to_vec();
        file.extend(
            self.core
                .env
                .device()
                .seal(&link.auth)
                .map_err(|_| Error::Device)?,
        );
        store::save(path, &file, None, |saved| {
            if saved == file {
                Ok(())
            } else {
                Err(Error::Corrupt)
            }
        })?;
        Ok((link, response))
    }

    pub fn phone_copy(&self, link: &PhoneLink) -> Result<Vec<u8>> {
        self.usable()?;
        let secret = self.phone_secret(&link.id)?;
        let auth = derive(secret.as_ref(), b"auth");
        if !bool::from(link.key().ct_eq(&*auth)) {
            return Err(Error::Locked);
        }
        let key = derive(secret.as_ref(), b"copy");
        let mut data = Zeroizing::new(Vec::new());
        data.extend(self.core.env.now().to_be_bytes());
        data.extend([0; 4]);
        let mut count = 0u32;
        for item in &self.core.contents.items {
            if item.deleted_at.is_some() {
                continue;
            }
            let Some(sealed) = &item.password else {
                continue;
            };
            let password = self
                .core
                .session
                .open_str(Field::Password, &item.id, sealed)?;
            field(&mut data, &item.title)?;
            field(&mut data, &item.username)?;
            field(&mut data, &item.host())?;
            field(&mut data, &password)?;
            count += 1;
        }
        data[8..12].copy_from_slice(&count.to_be_bytes());
        encrypt(&key, data.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::tests::{login, Fixture, PW, PW2};

    #[test]
    fn unclaimed_codes_expire_without_creating_a_link() {
        let (f, mut v) = Fixture::new();
        let path = f.dir.join("phone.link");
        let (invite, _) = v.invite_phone(PW, &f.next_code()).unwrap();
        f.clock.advance(120_000);
        assert!(matches!(
            v.accept_phone(&path, &invite),
            Err(Error::Expired)
        ));
        assert!(!path.exists());
    }

    #[test]
    fn current_passwords_only_and_new_vault_keys_break_the_link() {
        let (f, mut v) = Fixture::new();
        v.save_item(login("A", "https://example.org", "user", "current-example"))
            .unwrap();
        let old = v
            .save_item(login(
                "B",
                "https://example.org",
                "other",
                "removed-example",
            ))
            .unwrap();
        v.delete_item(&old.id).unwrap();
        let path = f.dir.join("phone.link");
        assert!(v.invite_phone("incorrect", &f.next_code()).is_err());
        assert!(!path.exists());
        let (invite, token) = v.invite_phone(PW, &f.next_code()).unwrap();
        assert!(!path.exists());
        let (link, response) = v.accept_phone(&path, &invite).unwrap();
        let token = RecoveryKey::parse(&token).unwrap();
        let wrap = derive(token.bytes(), b"invite-wrap");
        let secret = Zeroizing::new(
            Aes256Gcm::new((&*wrap).into())
                .decrypt(response[..12].try_into().unwrap(), &response[12..48])
                .unwrap(),
        );
        let key = derive(&secret, b"copy");
        let cipher = Aes256Gcm::new((&*key).into());
        assert!(cipher
            .decrypt(response[48..60].try_into().unwrap(), &response[60..])
            .is_ok());
        let loaded = PhoneLink::load(&f.env, &path).unwrap();
        assert!(PhoneLink::load(&f.other_computer(), &path).is_err());
        let data = v.phone_copy(&loaded).unwrap();
        assert_ne!(data, v.phone_copy(&link).unwrap());
        let plain = cipher
            .decrypt(data[..12].try_into().unwrap(), &data[12..])
            .unwrap();
        assert_eq!(u32::from_be_bytes(plain[8..12].try_into().unwrap()), 1);
        assert!(plain.ends_with(b"current-example"));
        v.change_master(PW, PW2, &f.next_code()).unwrap();
        assert!(v.phone_copy(&loaded).is_err());
    }
}
