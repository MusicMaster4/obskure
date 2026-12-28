//! A one-way copy of current passwords. No vault key, authenticator, notes or history.
use super::Vault;
use crate::{
    crypto, sealed::Field, store, DeviceSecret, Env, Error, RecoveryGroups, RecoveryKey, Result,
};
use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::path::Path;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const LIMIT: usize = 16 * 1024 * 1024;
const INFO: &[u8] = b"obskure/phone/v1";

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

    /// Showing a new link requires both factors, even on a remembered PC.
    pub fn link_phone(
        &mut self,
        path: &Path,
        password: &str,
        code: &str,
    ) -> Result<(PhoneLink, RecoveryGroups)> {
        self.usable()?;
        self.check_password(password)?;
        self.check_code(code)?;
        let id = crypto::random_array()?;
        let secret = self.phone_secret(&id)?;
        let key = derive(secret.as_ref(), b"auth");
        let auth = DeviceSecret::from_slice(key.as_ref()).map_err(|_| Error::Device)?;
        let mut file = id.to_vec();
        file.extend(
            self.core
                .env
                .device()
                .seal(&auth)
                .map_err(|_| Error::Device)?,
        );
        store::save(path, &file, None, |saved| {
            if saved == file {
                Ok(())
            } else {
                Err(Error::Corrupt)
            }
        })?;
        Ok((PhoneLink { id, auth }, RecoveryKey::display_groups(secret)))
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
        let nonce = crypto::random_array::<12>()?;
        let cipher = Aes256Gcm::new((&*key).into());
        let mut copy = nonce.to_vec();
        copy.extend(
            cipher
                .encrypt((&nonce).into(), data.as_slice())
                .map_err(|_| Error::Corrupt)?,
        );
        Ok(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::tests::{login, Fixture, PW, PW2};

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
        assert!(v.link_phone(&path, "incorrect", &f.next_code()).is_err());
        assert!(!path.exists());
        let (link, groups) = v.link_phone(&path, PW, &f.next_code()).unwrap();
        let loaded = PhoneLink::load(&f.env, &path).unwrap();
        assert!(PhoneLink::load(&f.other_computer(), &path).is_err());
        let data = v.phone_copy(&loaded).unwrap();
        assert_ne!(data, v.phone_copy(&link).unwrap());
        let secret = RecoveryKey::parse(&groups.as_strs().join("")).unwrap();
        let key = derive(secret.bytes(), b"copy");
        let cipher = Aes256Gcm::new((&*key).into());
        let plain = cipher
            .decrypt(data[..12].try_into().unwrap(), &data[12..])
            .unwrap();
        assert_eq!(u32::from_be_bytes(plain[8..12].try_into().unwrap()), 1);
        assert!(plain.ends_with(b"current-example"));
        v.change_master(PW, PW2, &f.next_code()).unwrap();
        assert!(v.phone_copy(&loaded).is_err());
    }
}
